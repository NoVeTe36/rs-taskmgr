//! Turns one startup entry on or off, for every user of the computer.
//!
//! `--startup <on or off> <source>:<name>` is all that such a run takes. It can only do what
//! [`StartupStore::set`] does, and only to the entries of every user.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};

use tm_collector::{StartupError, StartupKey, StartupStore};
use tm_core::{StartupSource, Switch};

pub const STARTUP: &str = "--startup";

const SWITCHES: [(&str, Switch); 2] = [("on", Switch::On), ("off", Switch::Off)];

/// Without those of one user: they need no administrator, who may be another user.
const SOURCES: [(&str, StartupSource); 3] = [
    ("machine", StartupSource::Machine),
    ("machine-32", StartupSource::Machine32),
    ("machine-folder", StartupSource::MachineFolder),
];

/// In characters, as long as the name of a file can be. Windows limits the command line.
const LONGEST_NAME: usize = 260;

/// The exit code is all that the elevated run can say.
const ERRORS: [(u8, StartupError); 5] = [
    (10, StartupError::NeedsAdministrator),
    (11, StartupError::Already),
    (12, StartupError::Gone),
    (13, StartupError::Unknown),
    (14, StartupError::NotKept),
];
const OTHER_ERROR: u8 = 15;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub key: StartupKey,
    pub switch: Switch,
}

impl Request {
    /// `None` for an entry of one user, and for a name that is too long.
    pub fn to_arguments(&self) -> Option<Vec<String>> {
        let (switch, _) = SWITCHES.iter().find(|(_, known)| *known == self.switch)?;
        let (source, _) = SOURCES
            .iter()
            .find(|(_, known)| *known == self.key.source)?;
        let name: Vec<_> = self.key.name.encode_wide().collect();
        if name.len() > LONGEST_NAME {
            return None;
        }
        // Four digits for each unit of UTF-16: no quotes, no spaces, and no name is left out.
        let name: String = name.iter().map(|unit| format!("{unit:04x}")).collect();
        Some(vec![
            STARTUP.into(),
            (*switch).into(),
            format!("{source}:{name}"),
        ])
    }

    /// `None` unless every argument is as [`to_arguments`](Self::to_arguments) writes it.
    pub fn from_arguments(arguments: &[String]) -> Option<Self> {
        let [_, switch, entry] = arguments else {
            return None;
        };
        let (_, switch) = SWITCHES.iter().find(|(known, _)| known == switch)?;
        let (source, name) = entry.split_once(':')?;
        let (_, source) = SOURCES.iter().find(|(known, _)| *known == source)?;
        let (units, _) = name.as_bytes().as_chunks::<4>();
        let units = units.iter().map(|digits| {
            let digits = str::from_utf8(digits).ok()?;
            u16::from_str_radix(digits, 16).ok()
        });
        let request = Self {
            key: StartupKey {
                source: *source,
                name: OsString::from_wide(&units.collect::<Option<Vec<_>>>()?).into(),
            },
            switch: *switch,
        };
        // Finds everything else that is not quite right, such as `+123` and digits that are left.
        (request.to_arguments()? == arguments).then_some(request)
    }

    /// Does it, and says in the exit code what came of it.
    pub fn perform(&self, store: &dyn StartupStore) -> u8 {
        let Err(error) = store.set(&self.key, self.switch) else {
            return super::ALL_DONE;
        };
        let known = ERRORS.iter().find(|(_, known)| *known == error);
        known.map_or(OTHER_ERROR, |(code, _)| *code)
    }
}

/// What the exit code of the elevated run means.
pub fn result(code: u32) -> Result<(), StartupError> {
    if code == u32::from(super::ALL_DONE) {
        return Ok(());
    }
    let known = ERRORS.iter().find(|(known, _)| u32::from(*known) == code);
    Err(match known {
        Some((_, error)) => error.clone(),
        None => StartupError::Windows {
            call: "GetExitCodeProcess",
            code: code.cast_signed(),
        },
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

    use std::sync::Mutex;

    use tm_collector::StartupList;

    use super::*;

    fn request(source: StartupSource, name: &[u16], switch: Switch) -> Request {
        Request {
            key: StartupKey {
                source,
                name: OsString::from_wide(name).into(),
            },
            switch,
        }
    }

    #[test]
    fn arguments_round_trip() {
        let names: [Vec<u16>; 5] = [
            "Ứng dụng \"của\" tôi\\ --startup off"
                .encode_utf16()
                .collect(),
            Vec::new(),
            // No valid Unicode, and a zero.
            vec![0xD800, 0, 0xFFFF],
            vec![u16::from(b'a'); LONGEST_NAME],
            "%PATH%;^&|".encode_utf16().collect(),
        ];
        for name in names {
            for (_, source) in SOURCES {
                for (_, switch) in SWITCHES {
                    let request = request(source, &name, switch);
                    let arguments = request.to_arguments().unwrap();
                    let is_plain = |text: &String| {
                        let mut bytes = text.bytes();
                        bytes.all(|byte| byte.is_ascii_alphanumeric() || b"-:".contains(&byte))
                    };
                    assert!(arguments.iter().all(is_plain), "{arguments:?}");
                    assert_eq!(Request::from_arguments(&arguments), Some(request));
                }
            }
        }
    }

    #[test]
    fn entry_of_one_user_needs_no_administrator() {
        for source in [StartupSource::User, StartupSource::UserFolder] {
            let request = request(source, &[65], Switch::On);
            assert_eq!(request.to_arguments(), None);
        }
        let long = request(StartupSource::Machine, &[65; LONGEST_NAME + 1], Switch::On);
        assert_eq!(long.to_arguments(), None);
    }

    #[test]
    fn strange_arguments_do_nothing() {
        let read = |text: &str| {
            let arguments: Vec<String> = text.split(' ').map(Into::into).collect();
            Request::from_arguments(&arguments)
        };
        assert!(read("--startup on machine:0041").is_some());
        for strange in [
            "--startup",
            "--startup on",
            "--startup on machine",
            "--startup maybe machine:0041",
            "--startup ON machine:0041",
            "--startup on user:0041",
            "--startup on user-folder:0041",
            "--startup on machine:41",
            "--startup on machine:004",
            "--startup on machine:00410",
            "--startup on machine:+041",
            "--startup on machine:00AB",
            "--startup on machine:00zz",
            "--startup on machine:0041:0041",
            "--startup on machine:ệệ",
            "--startup on machine:0041 machine:0042",
            "--startup on machine:0041 --act",
        ] {
            assert_eq!(read(strange), None, "{strange}");
        }
        let long = "0041".repeat(LONGEST_NAME + 1);
        assert_eq!(read(&format!("--startup on machine:{long}")), None);
    }

    struct Fake {
        result: Result<(), StartupError>,
        calls: Mutex<Vec<(StartupKey, Switch)>>,
    }

    impl StartupStore for Fake {
        fn read(&self) -> StartupList {
            unreachable!("the run only sets")
        }

        fn set(&self, key: &StartupKey, switch: Switch) -> Result<(), StartupError> {
            self.calls.lock().unwrap().push((key.clone(), switch));
            self.result.clone()
        }
    }

    #[test]
    fn exit_code_tells_what_came_of_it() {
        let known = ERRORS.map(|(_, error)| Err(error));
        for expected in known.into_iter().chain([Ok(())]) {
            let fake = Fake {
                result: expected.clone(),
                calls: Mutex::default(),
            };
            let request = request(StartupSource::Machine, &[65], Switch::Off);
            let code = request.perform(&fake);
            assert_eq!(result(code.into()), expected);
            assert_ne!(code, crate::elevated::STRANGE_ARGUMENTS);
            let calls = fake.calls.into_inner().unwrap();
            assert_eq!(calls, [(request.key, Switch::Off)], "once");
        }
        // Another error, strange arguments, and a run that was ended from outside.
        for code in [15, 2, 0xC000_013A] {
            assert!(matches!(result(code), Err(StartupError::Windows { .. })));
        }
    }
}
