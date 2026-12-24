//! One action with administrator rights, in a run of its own that ends right after it.
//!
//! `--act <what> --process <pid>:<created> …` is all that such a run takes, or what is said in
//! [`startup`]: no paths, no programs. It shows no window, and tells what came of it only by its exit code.

mod startup;

use std::process::ExitCode;

use tm_collector::{
    Closing, ControlError, ElevateError, Priority, ProcessControl, StartupError, StartupKey,
    StartupStore,
};
use tm_core::{ProcessKey, Switch, is_system};
use tm_ui::{Answer, Elevation, MOST_ELEVATED, Verb};
use tm_win::run_elevated;

const ACT: &str = "--act";
const PROCESS: &str = "--process";

const VERBS: [(&str, Verb); 10] = [
    ("close", Verb::Close),
    ("end", Verb::End),
    ("end-tree", Verb::EndTree),
    ("suspend", Verb::Suspend),
    ("resume", Verb::Resume),
    ("priority-low", Verb::Prioritise(Priority::Low)),
    (
        "priority-below-normal",
        Verb::Prioritise(Priority::BelowNormal),
    ),
    ("priority-normal", Verb::Prioritise(Priority::Normal)),
    (
        "priority-above-normal",
        Verb::Prioritise(Priority::AboveNormal),
    ),
    ("priority-high", Verb::Prioritise(Priority::High)),
];

/// What the elevated run found out.
const ALL_DONE: u8 = 0;
const SOME_LEFT: u8 = 1;
const STRANGE_ARGUMENTS: u8 = 2;
const NO_WINDOW: u8 = 3;

/// What Windows says about a name that is too long.
const TOO_LONG: i32 = 0x8007_00CE_u32.cast_signed();

#[derive(Clone, Debug, PartialEq, Eq)]
struct Request {
    verb: Verb,
    keys: Vec<ProcessKey>,
}

impl Request {
    /// `None` if there is no word for the action.
    fn to_arguments(&self) -> Option<Vec<String>> {
        let (word, _) = VERBS.iter().find(|(_, verb)| *verb == self.verb)?;
        let mut arguments = vec![ACT.into(), (*word).into()];
        for key in &self.keys {
            arguments.extend([PROCESS.into(), format!("{}:{}", key.pid, key.created)]);
        }
        Some(arguments)
    }

    /// `None` unless every argument is as [`to_arguments`](Self::to_arguments) writes it.
    fn from_arguments(arguments: &[String]) -> Option<Self> {
        let [act, word, processes @ ..] = arguments else {
            return None;
        };
        let (_, verb) = VERBS.iter().find(|(known, _)| known == word)?;
        let (pairs, rest) = processes.as_chunks();
        let keys: Vec<_> = pairs.iter().map(parse_process).collect::<Option<_>>()?;
        let is_whole = act == ACT && rest.is_empty();
        let is_sized = (1..=MOST_ELEVATED).contains(&keys.len());
        let is_one_tree = *verb != Verb::EndTree || keys.len() == 1;
        (is_whole && is_sized && is_one_tree).then_some(Self { verb: *verb, keys })
    }

    /// Does it to every process. Each is checked again: its id may have gone to another
    /// process while Windows was asking the user.
    fn perform(&self, control: &dyn ProcessControl, spared: &[u32]) -> Answer {
        let act = |key: ProcessKey| {
            if spared.contains(&key.pid) {
                return Answer::SomeLeft;
            }
            let result = match self.verb {
                Verb::Close => control.close(key).map(|answer| match answer {
                    Closing::Asked => Answer::Done,
                    Closing::NoWindow => Answer::NoWindow,
                }),
                Verb::End => control.terminate(key).map(|()| Answer::Done),
                Verb::EndTree => match control.terminate_tree(key, spared).pop() {
                    Some(left) => Err(left.error),
                    None => Ok(Answer::Done),
                },
                Verb::Suspend => control.suspend(key).map(|()| Answer::Done),
                Verb::Resume => control.resume(key).map(|()| Answer::Done),
                Verb::Prioritise(priority) => {
                    control.set_priority(key, priority).map(|()| Answer::Done)
                }
                Verb::Locate => Ok(Answer::SomeLeft),
            };
            match result {
                Err(ControlError::Gone) if matches!(self.verb, Verb::Close | Verb::End) => {
                    Answer::Done
                }
                Err(_) => Answer::SomeLeft,
                Ok(answer) => answer,
            }
        };
        // Every process gets its turn, whatever came of the ones before.
        let results: Vec<_> = self.keys.iter().map(|&key| act(key)).collect();
        // As in the window, one that was asked is enough to wait for the others.
        [Answer::SomeLeft, Answer::Done, Answer::NoWindow]
            .into_iter()
            .find(|answer| results.contains(answer))
            .unwrap_or(Answer::SomeLeft)
    }
}

fn parse_process([name, value]: &[String; 2]) -> Option<ProcessKey> {
    let (pid, created) = value.split_once(':')?;
    let key = ProcessKey {
        pid: pid.parse().ok()?,
        created: created.parse().ok()?,
    };
    // Written back, it has to be the same: `+5` and `005` are numbers too.
    let is_plain = format!("{}:{}", key.pid, key.created) == *value;
    (name == PROCESS && is_plain && !is_system(key)).then_some(key)
}

/// Does what the arguments say, if this is such a run. `None` for a normal start.
pub fn run(control: &dyn ProcessControl, store: &dyn StartupStore) -> Option<ExitCode> {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let first = arguments.first()?;
    let is_startup = first == startup::STARTUP;
    if first != ACT && !is_startup {
        return None;
    }
    let own: Vec<_> = [Some(std::process::id()), tm_win::parent_id()]
        .into_iter()
        .flatten()
        .collect();
    let texts = arguments.into_iter().map(|argument| argument.into_string());
    let texts: Option<Vec<_>> = texts.map(Result::ok).collect();
    if is_startup {
        let request = texts.and_then(|texts| startup::Request::from_arguments(&texts));
        let code = request.map_or(STRANGE_ARGUMENTS, |request| request.perform(store));
        return Some(code.into());
    }
    let request = texts.and_then(|texts| Request::from_arguments(&texts));
    Some(ExitCode::from(match request {
        None => STRANGE_ARGUMENTS,
        Some(request) => {
            // Without it, services refuse. The answer then says so.
            let _ = tm_win::reach_system_processes();
            match request.perform(control, &own) {
                Answer::Done => ALL_DONE,
                Answer::NoWindow => NO_WINDOW,
                Answer::SomeLeft | Answer::Broken => SOME_LEFT,
            }
        }
    }))
}

/// Starts this program again as an administrator.
pub struct Relaunch;

impl Elevation for Relaunch {
    fn act(&self, verb: Verb, keys: &[ProcessKey]) -> Result<Answer, ElevateError> {
        let request = Request {
            verb,
            keys: keys.into(),
        };
        let Some(arguments) = request.to_arguments() else {
            return Ok(Answer::Broken);
        };
        let code = run_elevated(&arguments)?.wait()?;
        Ok(match u8::try_from(code) {
            Ok(ALL_DONE) => Answer::Done,
            Ok(SOME_LEFT) => Answer::SomeLeft,
            Ok(NO_WINDOW) => Answer::NoWindow,
            _ => Answer::Broken,
        })
    }

    fn switch_startup(
        &self,
        key: &StartupKey,
        switch: Switch,
    ) -> Result<Result<(), StartupError>, ElevateError> {
        let request = startup::Request {
            key: key.clone(),
            switch,
        };
        let Some(arguments) = request.to_arguments() else {
            return Err(ElevateError::Windows {
                call: "ShellExecuteExW",
                code: TOO_LONG,
            });
        };
        Ok(startup::result(run_elevated(&arguments)?.wait()?))
    }

    fn restart(&self) -> Result<(), ElevateError> {
        run_elevated(&[]).map(drop)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

    use std::sync::Mutex;

    use tm_collector::Left;

    use super::*;

    fn key(pid: u32) -> ProcessKey {
        ProcessKey {
            pid,
            created: u64::MAX,
        }
    }

    fn arguments(text: &str) -> Vec<String> {
        text.split(' ').map(Into::into).collect()
    }

    #[test]
    fn arguments_round_trip() {
        for (_, verb) in VERBS {
            let keys = match verb {
                Verb::EndTree => vec![key(8)],
                _ => (5..5 + MOST_ELEVATED as u32).map(key).collect(),
            };
            let request = Request { verb, keys };
            let arguments = request.to_arguments().unwrap();
            let is_plain = |text: &String| !text.contains([' ', '"', '\\']);
            assert!(arguments.iter().all(is_plain), "{arguments:?}");
            assert_eq!(Request::from_arguments(&arguments), Some(request));
        }
    }

    #[test]
    fn strange_arguments_do_nothing() {
        let good = "--act end --process 8:9";
        assert!(Request::from_arguments(&arguments(good)).is_some());
        for strange in [
            "",
            "--act",
            "--act end",
            "--act end --process",
            "--act explode --process 8:9",
            "--act end --process 8",
            "--act end --process 8:",
            "--act end --process 8:9:1",
            "--act end --process -8:9",
            "--act end --process +8:9",
            "--act end --process 08:9",
            "--act end --process 4294967296:9",
            "--act end --process 8:18446744073709551616",
            // The idle process and the kernel.
            "--act end --process 0:0",
            "--act end --process 4:9",
            "--act end --file 8:9",
            "--act end --process 8:9 --force",
            "--act end-tree --process 8:9 --process 12:9",
            "end --act --process 8:9",
        ] {
            assert_eq!(
                Request::from_arguments(&arguments(strange)),
                None,
                "{strange}"
            );
        }
        let many = " --process 8:9".repeat(MOST_ELEVATED + 1);
        assert_eq!(
            Request::from_arguments(&arguments(&format!("--act end{many}"))),
            None
        );
    }

    /// Ends whatever it is told to, except process 12.
    #[derive(Default)]
    struct Fake(Mutex<Vec<u32>>);

    impl ProcessControl for Fake {
        fn close(&self, key: ProcessKey) -> Result<Closing, ControlError> {
            match key.pid {
                12 => Err(ControlError::Protected),
                20 => Ok(Closing::Asked),
                _ => Ok(Closing::NoWindow),
            }
        }
        fn terminate(&self, key: ProcessKey) -> Result<(), ControlError> {
            self.0.lock().unwrap().push(key.pid);
            match key.pid {
                12 => Err(ControlError::Protected),
                16 => Err(ControlError::Gone),
                _ => Ok(()),
            }
        }
        fn terminate_tree(&self, _: ProcessKey, _: &[u32]) -> Vec<Left> {
            Vec::new()
        }
        fn is_running(&self, _: ProcessKey) -> bool {
            true
        }
        fn can_suspend(&self) -> bool {
            true
        }
        fn suspend(&self, _: ProcessKey) -> Result<(), ControlError> {
            Err(ControlError::Gone)
        }
        fn resume(&self, _: ProcessKey) -> Result<(), ControlError> {
            Ok(())
        }
        fn priority(&self, _: ProcessKey) -> Result<Option<Priority>, ControlError> {
            Ok(None)
        }
        fn set_priority(&self, _: ProcessKey, _: Priority) -> Result<(), ControlError> {
            Ok(())
        }
    }

    #[test]
    fn one_refusal_does_not_stop_the_others() {
        let request = |verb, pids: &[u32]| Request {
            verb,
            keys: pids.iter().map(|&pid| key(pid)).collect(),
        };
        let fake = Fake::default();
        let perform = |verb, pids: &[u32]| request(verb, pids).perform(&fake, &[]);
        assert_eq!(perform(Verb::End, &[12, 16, 8]), Answer::SomeLeft);
        assert_eq!(*fake.0.lock().unwrap(), [12, 16, 8]);
        assert_eq!(perform(Verb::End, &[16, 8]), Answer::Done);
        assert_eq!(perform(Verb::Suspend, &[8]), Answer::SomeLeft);
        assert_eq!(perform(Verb::Close, &[8, 24]), Answer::NoWindow);
        assert_eq!(perform(Verb::Close, &[8, 20]), Answer::Done);
        assert_eq!(perform(Verb::Close, &[8, 20, 12]), Answer::SomeLeft);
    }

    #[test]
    fn spared_process_is_not_touched() {
        let fake = Fake::default();
        let request = Request {
            verb: Verb::End,
            keys: vec![key(8)],
        };
        assert_eq!(request.perform(&fake, &[8]), Answer::SomeLeft);
        assert!(fake.0.lock().unwrap().is_empty());
    }
}
