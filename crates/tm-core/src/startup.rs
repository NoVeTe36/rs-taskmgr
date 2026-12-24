//! Apps that start with Windows: what is on and off, and which program a command line runs.
//!
//! Windows keeps the entries themselves, and apart from them a small value that says whether the
//! user has turned an entry off.

const QUOTE: u16 = b'"' as u16;
/// No path has so many words. Each reading costs a look at the disk.
const MOST_READINGS: usize = 64;

/// A place where Windows looks for apps to start when a user signs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StartupSource {
    /// The registry, for this user.
    User,
    /// The Startup folder of this user.
    UserFolder,
    /// The registry, for every user of the computer.
    Machine,
    /// The part of the registry that 32-bit programs write to, for every user.
    Machine32,
    /// The Startup folder for every user.
    MachineFolder,
}

impl StartupSource {
    pub const ALL: [Self; 5] = [
        Self::User,
        Self::UserFolder,
        Self::Machine,
        Self::Machine32,
        Self::MachineFolder,
    ];

    /// Whether only an administrator can turn its entries on and off.
    #[must_use]
    pub fn is_for_everyone(self) -> bool {
        matches!(self, Self::Machine | Self::Machine32 | Self::MachineFolder)
    }
}

/// What the user can choose for an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Switch {
    On,
    Off,
}

impl Switch {
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::On => Self::Off,
            Self::Off => Self::On,
        }
    }
}

/// Reads the value that Windows keeps about an entry. `None` if this program does not know its
/// meaning, and so must not change it. An entry without a value is on.
#[must_use]
pub fn read_switch(value: Option<&[u8]>) -> Option<Switch> {
    match value {
        None | Some([2 | 6, ..]) => Some(Switch::On),
        Some([3, ..]) => Some(Switch::Off),
        Some(_) => None,
    }
}

/// The value for an entry, as Windows itself writes it.
///
/// `now` is the time in units of 100 ns since 1601. Windows keeps when an entry was turned off.
#[must_use]
pub fn write_switch(switch: Switch, now: u64) -> [u8; 12] {
    let mut value = [0; 12];
    match switch {
        Switch::On => value[0] = 2,
        Switch::Off => {
            value[0] = 3;
            value[4..].copy_from_slice(&now.to_le_bytes());
        }
    }
    value
}

/// The program that a command line could mean, the likeliest first.
///
/// Without quotes, a path with spaces has several readings: `C:\My App\a.exe -x` may start
/// `C:\My`. Windows takes the first one that is there, and so should the caller.
///
/// In UTF-16, because a name in Windows need not be valid Unicode.
#[must_use]
pub fn programs(command_line: &[u16]) -> Vec<&[u16]> {
    let line = trim(command_line);
    if let [QUOTE, rest @ ..] = line {
        let end = rest.iter().position(|&unit| unit == QUOTE);
        let program = trim(&rest[..end.unwrap_or(rest.len())]);
        return Vec::from_iter((!program.is_empty()).then_some(program));
    }
    let is_end = |&end: &usize| {
        let after = line.get(end).copied();
        !is_space(line[end - 1]) && after.is_none_or(is_space)
    };
    let ends = (1..=line.len()).filter(is_end);
    ends.take(MOST_READINGS).map(|end| &line[..end]).collect()
}

fn is_space(unit: u16) -> bool {
    unit == u16::from(b' ') || unit == u16::from(b'\t')
}

fn trim(mut text: &[u16]) -> &[u16] {
    while let [first, rest @ ..] = text
        && is_space(*first)
    {
        text = rest;
    }
    while let [rest @ .., last] = text
        && is_space(*last)
    {
        text = rest;
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn administrator_is_needed_for_what_everyone_shares() {
        let shared = StartupSource::ALL.map(StartupSource::is_for_everyone);
        assert_eq!(shared, [false, false, true, true, true]);
    }

    #[test]
    fn first_byte_says_on_or_off() {
        let on = Some(Switch::On);
        let off = Some(Switch::Off);
        for (value, expected) in [
            (None, on),
            (Some(&[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][..]), on),
            (Some(&[6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), on),
            (Some(&[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]), off),
            // Too short and too long.
            (Some(&[2]), on),
            (Some(&[3; 100]), off),
            (Some(&[]), None),
        ] {
            assert_eq!(read_switch(value), expected, "{value:?}");
        }
    }

    #[test]
    fn unknown_first_byte_is_not_guessed() {
        let known = [2, 3, 6];
        for first in (0..=u8::MAX).filter(|first| !known.contains(first)) {
            assert_eq!(read_switch(Some(&[first; 12])), None, "{first}");
        }
    }

    #[test]
    fn written_value_is_the_one_of_windows() {
        let now = 0x0807_0605_0403_0201;
        assert_eq!(
            write_switch(Switch::On, now),
            [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            write_switch(Switch::Off, now),
            [3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
        );
        for switch in [Switch::On, Switch::Off] {
            assert_eq!(read_switch(Some(&write_switch(switch, now))), Some(switch));
        }
    }

    fn texts(command_line: &str) -> Vec<String> {
        let wide: Vec<_> = command_line.encode_utf16().collect();
        let found = programs(&wide).into_iter();
        found
            .map(|text| String::from_utf16(text).unwrap())
            .collect()
    }

    #[test]
    fn quotes_leave_no_doubt() {
        for (line, program) in [
            (r#""C:\My App\a.exe""#, r"C:\My App\a.exe"),
            (r#""C:\My App\a.exe" -x "b c""#, r"C:\My App\a.exe"),
            (r#"  "C:\My App\a.exe" -x"#, r"C:\My App\a.exe"),
            // Without the second quote, the rest is all there is.
            (r#""C:\My App\a.exe"#, r"C:\My App\a.exe"),
            (r"C:\a.exe", r"C:\a.exe"),
            ("C:\\a.exe  ", r"C:\a.exe"),
        ] {
            assert_eq!(texts(line), [program], "{line}");
        }
    }

    #[test]
    fn path_with_spaces_has_several_readings() {
        assert_eq!(
            texts(r"C:\Program Files\My App\a.exe --quiet"),
            [
                r"C:\Program",
                r"C:\Program Files\My",
                r"C:\Program Files\My App\a.exe",
                r"C:\Program Files\My App\a.exe --quiet",
            ]
        );
        // One reading for each end of a word, not for each space.
        assert_eq!(texts("a.exe  \t -x"), ["a.exe", "a.exe  \t -x"]);
    }

    #[test]
    fn nothing_runs_nothing() {
        for line in ["", "   ", "\"", "\"\"", "\"  \" a.exe"] {
            assert!(texts(line).is_empty(), "{line:?}");
        }
    }

    #[test]
    fn endless_line_has_few_readings() {
        let line = "a ".repeat(20_000);
        assert!(texts(&line).len() <= 64);
    }

    #[test]
    fn broken_unicode_stays_as_it_is() {
        // Half of a surrogate pair.
        let line = [0xD800, u16::from(b'a'), u16::from(b' '), 0xDC00];
        assert_eq!(programs(&line), [&line[..2], &line[..]]);
    }
}
