//! The apps that start when the user signs in.
//!
//! Only [`WindowsStartup::set`] writes, and only below `StartupApproved`, where Windows keeps
//! which entries the user has turned off.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tm_collector::{
    StartupEntry, StartupError, StartupFile, StartupKey, StartupList, StartupStore,
};
use tm_core::{StartupSource, Switch, programs, read_switch, write_switch};
use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, GetDriveTypeW};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::{REG_BINARY, REG_EXPAND_SZ, REG_SZ};
use windows::Win32::System::WindowsProgramming::{DRIVE_NO_ROOT_DIR, DRIVE_REMOTE};
use windows::Win32::UI::Shell::{
    FOLDERID_CommonStartup, FOLDERID_Startup, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
};
use windows::core::{Error, GUID, HSTRING};

use crate::explorer::Com;
use crate::registry::{Hive, Key, Value};
use crate::shortcut;

const VERSION: &str = r"Software\Microsoft\Windows\CurrentVersion";
const VERSION_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion";
/// From 1601, where Windows starts to count, to 1970.
const TO_UNIX: Duration = Duration::from_secs(11_644_473_600);

/// Reads and switches the entries of this computer.
#[derive(Debug)]
pub struct WindowsStartup {
    user: Place,
    machine: Place,
    /// Where 32-bit programs find `Run`. The state of those entries is with the others.
    version_32: String,
}

/// What belongs to one user, or to all of them.
#[derive(Debug)]
struct Place {
    hive: Hive,
    version: String,
    folder: Folder,
}

#[derive(Debug)]
enum Folder {
    Known(GUID),
    #[cfg(test)]
    At(PathBuf),
}

impl Default for WindowsStartup {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsStartup {
    #[must_use]
    pub fn new() -> Self {
        let place = |hive, folder| Place {
            hive,
            version: VERSION.into(),
            folder: Folder::Known(folder),
        };
        Self {
            user: place(Hive::User, FOLDERID_Startup),
            machine: place(Hive::Machine, FOLDERID_CommonStartup),
            version_32: VERSION_32.into(),
        }
    }
}

impl StartupStore for WindowsStartup {
    fn read(&self) -> StartupList {
        let mut list = StartupList::default();
        for source in StartupSource::ALL {
            match self.read_source(source) {
                Ok(entries) => list.entries.extend(entries),
                Err(error) => list.unread.push((source, error)),
            }
        }
        list
    }

    fn set(&self, key: &StartupKey, switch: Switch) -> Result<(), StartupError> {
        if !self.is_there(key)? {
            return Err(StartupError::Gone);
        }
        let (hive, path) = self.approved(key.source);
        match Approved::open(hive, &path).switch(&key.name) {
            None => return Err(StartupError::Unknown),
            Some(now) if now == switch => return Err(StartupError::Already),
            Some(_) => {}
        }
        let value = write_switch(switch, now());
        let name = HSTRING::from(&*key.name);
        Key::create(hive, &path)
            .and_then(|approved| approved.set(&name, REG_BINARY, &value))
            .map_err(|error| failed("RegSetValueExW", &error))?;
        let kept = Key::open(hive, &path)
            .and_then(|approved| approved.map_or(Ok(None), |approved| approved.value(&name)))
            .map_err(|error| failed("RegQueryValueExW", &error))?;
        if kept.is_some_and(|kept| kept.kind == REG_BINARY && kept.data == value) {
            Ok(())
        } else {
            Err(StartupError::NotKept)
        }
    }
}

impl WindowsStartup {
    /// Who shares this source.
    fn place(&self, source: StartupSource) -> &Place {
        if source.is_for_everyone() {
            &self.machine
        } else {
            &self.user
        }
    }

    /// Where the entries of a source are.
    fn origin(&self, source: StartupSource) -> Origin<'_> {
        let place = self.place(source);
        let version = match source {
            StartupSource::UserFolder | StartupSource::MachineFolder => {
                return Origin::Folder(&place.folder);
            }
            StartupSource::Machine32 => &self.version_32,
            StartupSource::User | StartupSource::Machine => &place.version,
        };
        Origin::Registry(place.hive, format!(r"{version}\Run"))
    }

    /// The key in which Windows keeps what is on and off for a source.
    fn approved(&self, source: StartupSource) -> (Hive, String) {
        let place = self.place(source);
        let list = match source {
            StartupSource::User | StartupSource::Machine => "Run",
            StartupSource::Machine32 => "Run32",
            StartupSource::UserFolder | StartupSource::MachineFolder => "StartupFolder",
        };
        let version = &place.version;
        let path = format!(r"{version}\Explorer\StartupApproved\{list}");
        (place.hive, path)
    }

    fn read_source(&self, source: StartupSource) -> Result<Vec<StartupEntry>, StartupError> {
        let files = match self.origin(source) {
            Origin::Registry(hive, path) => commands(hive, &path)?,
            Origin::Folder(folder) => files(&folder.path()?)?,
        };
        let (hive, path) = self.approved(source);
        let approved = Approved::open(hive, &path);
        let entries = files.into_iter().map(|(name, file)| StartupEntry {
            switch: approved.switch(&name),
            key: StartupKey {
                source,
                name: name.into(),
            },
            file,
        });
        Ok(entries.collect())
    }

    fn is_there(&self, key: &StartupKey) -> Result<bool, StartupError> {
        match self.origin(key.source) {
            Origin::Registry(hive, path) => {
                let value = Key::open(hive, &path)
                    .and_then(|run| {
                        run.map_or(Ok(None), |run| run.value(&HSTRING::from(&*key.name)))
                    })
                    .map_err(|error| failed("RegQueryValueExW", &error))?;
                Ok(value.is_some_and(|value| is_text(&value)))
            }
            Origin::Folder(folder) => {
                // Anything else would be a way to another folder.
                let is_name = Path::new(&key.name).file_name() == Some(&*key.name);
                Ok(is_name && is_file(&folder.path()?.join(&*key.name)))
            }
        }
    }
}

enum Origin<'a> {
    /// A `Run` key.
    Registry(Hive, String),
    Folder(&'a Folder),
}

impl Folder {
    fn path(&self) -> Result<PathBuf, StartupError> {
        let id = match self {
            Self::Known(id) => id,
            #[cfg(test)]
            Self::At(path) => return Ok(path.clone()),
        };
        // SAFETY: `id` is live. The text that comes back is ours to free.
        let path = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None) }
            .map_err(|error| failed("SHGetKnownFolderPath", &error))?;
        // SAFETY: the call succeeded, so `path` ends with a zero. It is freed only after this.
        let copy = OsString::from_wide(unsafe { path.as_wide() });
        // SAFETY: made for this program by the call above, and nobody uses it any more.
        unsafe { CoTaskMemFree(Some(path.as_ptr().cast())) };
        Ok(copy.into())
    }
}

/// What the user has turned on and off in one source.
struct Approved(Result<Option<Key>, Error>);

impl Approved {
    fn open(hive: Hive, path: &str) -> Self {
        Self(Key::open(hive, path))
    }

    /// `None` if that cannot be told.
    fn switch(&self, name: &OsStr) -> Option<Switch> {
        // Windows' own functions cannot name such a value, and would take it for another one.
        if name.encode_wide().any(|unit| unit == 0) {
            return None;
        }
        let Some(key) = self.0.as_ref().ok()? else {
            return read_switch(None);
        };
        match key.value(&HSTRING::from(name)).ok()? {
            None => read_switch(None),
            Some(value) if value.kind == REG_BINARY => read_switch(Some(&value.data)),
            Some(_) => None,
        }
    }
}

/// The values of a `Run` key, and what they start.
fn commands(hive: Hive, path: &str) -> Result<Vec<(OsString, StartupFile)>, StartupError> {
    let values = Key::open(hive, path)
        .and_then(|run| run.map_or(Ok(Vec::new()), |run| run.values()))
        .map_err(|error| failed("RegEnumValueW", &error))?;
    let commands = values.into_iter().filter(|(_, value)| is_text(value));
    let files = commands.filter_map(|(name, value)| {
        let mut command_line = value.text();
        if value.kind == REG_EXPAND_SZ {
            command_line = expand(&command_line);
        }
        Some((name, find(&command_line)?))
    });
    Ok(files.collect())
}

fn is_text(value: &Value) -> bool {
    value.kind == REG_SZ || value.kind == REG_EXPAND_SZ
}

/// The files of a Startup folder, and what they start.
fn files(folder: &Path) -> Result<Vec<(OsString, StartupFile)>, StartupError> {
    let failed_to_read = |error: io::Error| StartupError::Windows {
        call: "FindFirstFileW",
        code: error.raw_os_error().unwrap_or_default(),
    };
    let _com = Com::start().map_err(|error| failed("CoInitializeEx", &error))?;
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(failed_to_read)?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(failed_to_read)?;
        let (name, path) = (entry.file_name(), entry.path());
        // Explorer keeps the look of a folder in this one.
        if name.eq_ignore_ascii_case("desktop.ini") || !is_file(&path) {
            continue;
        }
        let is_shortcut = path
            .extension()
            .is_some_and(|end| end.eq_ignore_ascii_case("lnk"));
        let target = is_shortcut.then(|| shortcut::target(&path).ok()).flatten();
        let file = match target.filter(|target| !target.is_empty()) {
            Some(target) => {
                let target: Vec<_> = target.encode_wide().collect();
                look_at(OsString::from_wide(&expand(&target)).into())
            }
            // Points to something that is no file, such as an app from Microsoft Store.
            None => StartupFile::Found(path.into_os_string().into()),
        };
        files.push((name, file));
    }
    Ok(files)
}

/// Puts the values of variables such as `%SystemRoot%` in their places.
fn expand(text: &[u16]) -> Vec<u16> {
    let source = HSTRING::from_wide(text);
    let mut expanded = vec![0; text.len() + 1024];
    loop {
        // SAFETY: `source` ends with a zero, and `expanded` is writable as a whole.
        let length = unsafe { ExpandEnvironmentStringsW(&source, Some(&mut expanded)) } as usize;
        if length == 0 {
            return text.into();
        }
        // With the zero at the end.
        if length <= expanded.len() {
            expanded.truncate(length - 1);
            return expanded;
        }
        expanded.resize(length, 0);
    }
}

/// The program that a command line starts. `None` if it starts nothing.
fn find(command_line: &[u16]) -> Option<StartupFile> {
    let readings: Vec<PathBuf> = programs(command_line)
        .into_iter()
        .map(|program| OsString::from_wide(program).into())
        .collect();
    // To name a program that cannot be looked for: words after a space rarely look like a file.
    let likely = readings.iter().find(|path| path.extension().is_some());
    let likely = likely.or(readings.first())?.as_os_str();
    if is_remote(readings.first()?) {
        return Some(StartupFile::Remote(likely.into()));
    }
    let found = readings.iter().find_map(|path| look_for(path));
    Some(match found {
        Some(path) => StartupFile::Found(path.into_os_string().into()),
        None => StartupFile::Missing(likely.into()),
    })
}

/// Looks for a program where Windows does, but only on this computer.
fn look_for(program: &Path) -> Option<PathBuf> {
    let mut places = Vec::new();
    if program.is_absolute() {
        places.push(program.to_owned());
    } else if program.file_name() == Some(program.as_os_str()) {
        let windows: PathBuf = std::env::var_os("SystemRoot").unwrap_or_default().into();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let folders = [windows.join("System32"), windows]
            .into_iter()
            .chain(std::env::split_paths(&path));
        let folders = folders.filter(|folder| folder.is_absolute() && !is_remote(folder));
        places.extend(folders.map(|folder| folder.join(program)));
    }
    if program.extension().is_none() {
        for place in &mut places {
            place.as_mut_os_string().push(".exe");
        }
    }
    places.into_iter().find(|place| is_file(place))
}

/// Whether a file is there, by its whole path.
fn look_at(path: PathBuf) -> StartupFile {
    let look = if !path.is_absolute() || is_remote(&path) {
        StartupFile::Remote
    } else if is_file(&path) {
        StartupFile::Found
    } else {
        StartupFile::Missing
    };
    look(path.into_os_string().into())
}

/// Does not follow links: those of apps from Microsoft Store cannot be followed.
fn is_file(path: &Path) -> bool {
    // A link to a folder is not a folder to Rust, but Windows marks it as one.
    fs::symlink_metadata(path)
        .is_ok_and(|file| file.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 == 0)
}

/// Whether looking at the path would ask another computer, or something that is no disk.
fn is_remote(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            let root = HSTRING::from(format!(r"{}:\", char::from(letter)));
            // SAFETY: `root` ends with a zero and lives until after the call.
            let kind = unsafe { GetDriveTypeW(&root) };
            // A drive that is not there may be one of another computer that is away.
            kind == DRIVE_REMOTE || kind == DRIVE_NO_ROOT_DIR
        }
        _ => true,
    }
}

/// In units of 100 ns since 1601.
fn now() -> u64 {
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
    let since_1601 = since_1970.unwrap_or_default() + TO_UNIX;
    u64::try_from(since_1601.as_nanos() / 100).unwrap_or(u64::MAX)
}

fn failed(call: &'static str, error: &Error) -> StartupError {
    if error.code() == ERROR_ACCESS_DENIED.to_hresult() {
        return StartupError::NeedsAdministrator;
    }
    StartupError::Windows {
        call,
        code: error.code().0,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is a failed test")]

    use std::sync::atomic::{AtomicU32, Ordering};

    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RegDeleteTreeW};

    use super::*;
    use crate::shortcut::tests::make as make_shortcut;

    /// A registry and folders of its own, never the ones that Windows uses.
    struct World {
        root: String,
        folder: PathBuf,
        store: WindowsStartup,
    }

    impl World {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("rs-taskmgr-test-{}-{number}", std::process::id());
            let root = format!(r"Software\{name}");
            let folder = std::env::temp_dir().join(name);
            for owner in ["user", "machine"] {
                fs::create_dir_all(folder.join(owner)).unwrap();
            }
            // The temporary folder may have a short name, such as RUNNER~1. Shortcuts keep the long one.
            let long = fs::canonicalize(&folder).unwrap().into_os_string();
            let long = long.into_string().unwrap();
            let folder = PathBuf::from(long.strip_prefix(r"\\?\").unwrap());
            let place = |owner: &str| Place {
                hive: Hive::User,
                version: format!(r"{root}\{owner}"),
                folder: Folder::At(folder.join(owner)),
            };
            let store = WindowsStartup {
                user: place("user"),
                machine: place("machine"),
                version_32: format!(r"{root}\machine32"),
            };
            Self {
                root,
                folder,
                store,
            }
        }

        fn key(&self, path: &str) -> Key {
            Key::create(Hive::User, &format!(r"{}\{path}", self.root)).unwrap()
        }

        fn run(&self, owner: &str, name: &str, command_line: &str) {
            let mut wide: Vec<u16> = command_line.encode_utf16().collect();
            wide.push(0);
            let bytes: Vec<u8> = wide.into_iter().flat_map(u16::to_le_bytes).collect();
            let key = self.key(&format!(r"{owner}\Run"));
            key.set(&name.into(), REG_EXPAND_SZ, &bytes).unwrap();
        }

        fn approve(&self, owner: &str, list: &str, name: &str, value: &[u8]) {
            let key = self.key(&format!(r"{owner}\Explorer\StartupApproved\{list}"));
            key.set(&name.into(), REG_BINARY, value).unwrap();
        }

        fn approved(&self, owner: &str, list: &str, name: &str) -> Option<Vec<u8>> {
            let path = format!(r"{}\{owner}\Explorer\StartupApproved\{list}", self.root);
            let value = Key::open(Hive::User, &path).unwrap()?.value(&name.into());
            Some(value.unwrap()?.data)
        }

        fn file(&self, name: &str) -> String {
            let path = self.folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "").unwrap();
            path.into_os_string().into_string().unwrap()
        }

        fn entries(&self) -> Vec<StartupEntry> {
            let list = self.store.read();
            assert_eq!(list.unread, []);
            list.entries
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            let root = HSTRING::from(self.root.as_str());
            // SAFETY: the hive is always open, and `root` ends with a zero.
            let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &root) };
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    fn key(source: StartupSource, name: &str) -> StartupKey {
        StartupKey {
            source,
            name: OsStr::new(name).into(),
        }
    }

    fn found(path: &str) -> StartupFile {
        StartupFile::Found(OsStr::new(path).into())
    }

    #[test]
    fn empty_computer_has_no_entries() {
        assert_eq!(World::new().entries(), []);
    }

    #[test]
    fn missing_folder_is_an_empty_one() {
        let world = World::new();
        fs::remove_dir_all(&world.folder).unwrap();
        assert_eq!(world.entries(), []);
    }

    #[test]
    fn reads_all_five_sources() {
        let world = World::new();
        let app = world.file(r"My App\a.exe");
        world.run("user", "Mine", &format!("\"{app}\" --quiet"));
        world.run("machine", "Shared", &app);
        world.run("machine32", "Old", &app);
        let mine = world.file(r"user\mine.exe");
        let shared = world.file(r"machine\shared.exe");
        // What Explorer keeps in every folder with a name of its own.
        world.file(r"user\Desktop.ini");
        fs::create_dir(world.folder.join(r"user\folder")).unwrap();

        world.approve("user", "Run", "mine", &[3; 12]);
        world.approve("machine", "Run32", "Old", &[3; 12]);
        world.approve("machine", "Run", "Shared", &[9; 12]);
        world.approve("user", "StartupFolder", "mine.exe", &[2; 12]);
        world.approve("machine", "StartupFolder", "shared.exe", &[3; 12]);
        let entry = |source, name, switch, file: &str| StartupEntry {
            key: key(source, name),
            switch,
            file: found(file),
        };
        assert_eq!(
            world.entries(),
            [
                entry(StartupSource::User, "Mine", Some(Switch::Off), &app),
                entry(
                    StartupSource::UserFolder,
                    "mine.exe",
                    Some(Switch::On),
                    &mine
                ),
                entry(StartupSource::Machine, "Shared", None, &app),
                entry(StartupSource::Machine32, "Old", Some(Switch::Off), &app),
                entry(
                    StartupSource::MachineFolder,
                    "shared.exe",
                    Some(Switch::Off),
                    &shared
                ),
            ]
        );
    }

    #[test]
    fn finds_the_program_as_windows_does() {
        let world = World::new();
        let spaced = world.file(r"My App\a.exe");
        let bare = spaced.strip_suffix(".exe").unwrap();
        let system = std::env::var("SystemRoot").unwrap();
        let gone = world
            .folder
            .join("gone.exe")
            .into_os_string()
            .into_string()
            .unwrap();
        for (command_line, file) in [
            (spaced.clone(), found(&spaced)),
            (format!("{spaced} -x"), found(&spaced)),
            (format!("{bare} -x"), found(&spaced)),
            (
                r"%SystemRoot%\System32\cmd.exe /c".into(),
                found(&format!(r"{system}\System32\cmd.exe")),
            ),
            (
                "cmd /c".into(),
                found(&format!(r"{system}\System32\cmd.exe")),
            ),
            (
                format!("{gone} -x"),
                StartupFile::Missing(OsStr::new(&gone).into()),
            ),
            (
                r"\\nowhere.invalid\My Share\a.exe -x".into(),
                StartupFile::Remote(OsStr::new(r"\\nowhere.invalid\My Share\a.exe").into()),
            ),
        ] {
            world.run("user", "App", &command_line);
            let entries = world.entries();
            assert_eq!(entries[0].file, file, "{command_line}");
        }
    }

    #[test]
    fn value_that_runs_nothing_is_no_entry() {
        let world = World::new();
        world.run("user", "empty", "  ");
        world
            .key(r"user\Run")
            .set(&"number".into(), REG_DWORD, &[1; 4])
            .unwrap();
        assert_eq!(world.entries(), []);
    }

    #[test]
    fn long_command_line_is_read_whole() {
        let world = World::new();
        let app = world.file("a.exe");
        let name = "n".repeat(300);
        world.run("user", &name, &format!("\"{app}\" {}", "x".repeat(20_000)));
        let entries = world.entries();
        assert_eq!(entries[0].key, key(StartupSource::User, &name));
        assert_eq!(entries[0].file, found(&app));
    }

    #[test]
    fn name_that_is_no_unicode_can_be_switched() {
        let world = World::new();
        let name = OsString::from_wide(&[0xD800, u16::from(b'x')]);
        let app = world.file("a.exe");
        let bytes: Vec<u8> = app.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let run = world.key(r"user\Run");
        run.set(&HSTRING::from(&*name), REG_SZ, &bytes).unwrap();
        let entries = world.entries();
        assert_eq!(*entries[0].key.name, *name);
        world.store.set(&entries[0].key, Switch::Off).unwrap();
        assert_eq!(world.entries()[0].switch, Some(Switch::Off));
    }

    #[test]
    fn shortcut_shows_its_target() {
        let world = World::new();
        let app = world.file(r"My App\a.exe");
        let com = Com::start().unwrap();
        make_shortcut(&world.folder.join(r"user\App.lnk"), &app);
        make_shortcut(
            &world.folder.join(r"user\Broken.lnk"),
            &format!("{app}.gone"),
        );
        drop(com);
        // Not a shortcut in spite of its name.
        let fake = world.file(r"user\Fake.lnk");
        let mut entries = world.entries();
        entries.sort_by(|a, b| a.key.name.cmp(&b.key.name));
        let files: Vec<_> = entries.into_iter().map(|entry| entry.file).collect();
        let gone = StartupFile::Missing(OsStr::new(&format!("{app}.gone")).into());
        assert_eq!(files, [found(&app), gone, found(&fake)]);
    }

    /// Every value of the test's registry and every file, except below `StartupApproved`.
    fn all_but_approved(world: &World) -> Vec<(OsString, Value)> {
        let mut all = Vec::new();
        for owner in ["user", "machine", "machine32"] {
            all.extend(world.key_to_read(&format!(r"{owner}\Run")));
        }
        all
    }

    impl World {
        fn key_to_read(&self, path: &str) -> Vec<(OsString, Value)> {
            let key = Key::open(Hive::User, &format!(r"{}\{path}", self.root)).unwrap();
            key.map(|key| key.values().unwrap()).unwrap_or_default()
        }
    }

    #[test]
    fn switches_off_and_on_again() {
        let world = World::new();
        let app = world.file("a.exe");
        world.run("user", "A", &app);
        world.run("machine", "A", &app);
        world.run("machine32", "A", &app);
        world.file(r"user\b.exe");
        world.file(r"machine\b.exe");
        let before = all_but_approved(&world);
        for (source, name, owner, list) in [
            (StartupSource::User, "A", "user", "Run"),
            (StartupSource::UserFolder, "b.exe", "user", "StartupFolder"),
            (StartupSource::Machine, "A", "machine", "Run"),
            (StartupSource::Machine32, "A", "machine", "Run32"),
            (
                StartupSource::MachineFolder,
                "b.exe",
                "machine",
                "StartupFolder",
            ),
        ] {
            let key = key(source, name);
            let switch = || {
                let entries = world.entries();
                assert_eq!(entries.len(), 5);
                entries
                    .into_iter()
                    .find(|entry| entry.key == key)
                    .unwrap()
                    .switch
            };
            assert_eq!(world.store.set(&key, Switch::Off), Ok(()), "{source:?}");
            assert_eq!(switch(), Some(Switch::Off));
            let value = world.approved(owner, list, name).unwrap();
            assert_eq!(value[..4], [3, 0, 0, 0]);
            let turned_off = u64::from_le_bytes(value[4..].try_into().unwrap());
            // Within a minute of now.
            assert!(now().abs_diff(turned_off) < 600_000_000);

            assert_eq!(world.store.set(&key, Switch::On), Ok(()), "{source:?}");
            assert_eq!(switch(), Some(Switch::On));
            let value = world.approved(owner, list, name).unwrap();
            assert_eq!(value, [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        }
        assert_eq!(all_but_approved(&world), before);
    }

    #[test]
    fn does_not_write_over_somebody_else() {
        let world = World::new();
        let app = world.file("a.exe");
        world.run("user", "A", &app);
        let a = key(StartupSource::User, "A");
        // On without a value, so there is nothing to write.
        assert_eq!(world.store.set(&a, Switch::On), Err(StartupError::Already));
        assert_eq!(world.approved("user", "Run", "A"), None);

        let theirs = [3, 0, 0, 0, 9, 9, 9, 9, 9, 9, 9, 9];
        world.approve("user", "Run", "A", &theirs);
        assert_eq!(world.store.set(&a, Switch::Off), Err(StartupError::Already));
        assert_eq!(world.approved("user", "Run", "A").unwrap(), theirs);
    }

    #[test]
    fn unknown_state_stays() {
        let world = World::new();
        let app = world.file("a.exe");
        world.run("user", "A", &app);
        world.approve("user", "Run", "A", &[7; 12]);
        // Starts right, but is a text.
        world.run("user", "B", &app);
        let approved = world.key(r"user\Explorer\StartupApproved\Run");
        let text = [3, 3, 3, 3, 0, 0];
        approved.set(&"B".into(), REG_SZ, &text).unwrap();
        for name in ["A", "B"] {
            for switch in [Switch::On, Switch::Off] {
                let result = world.store.set(&key(StartupSource::User, name), switch);
                assert_eq!(result, Err(StartupError::Unknown), "{name}");
            }
        }
        assert_eq!(world.approved("user", "Run", "A").unwrap(), [7; 12]);
        assert_eq!(world.approved("user", "Run", "B").unwrap(), text);
    }

    #[test]
    fn entry_that_is_gone_gets_no_value() {
        let world = World::new();
        world.file(r"user\folder\b.exe");
        world.file("outside.exe");
        for (source, name) in [
            (StartupSource::User, "A"),
            (StartupSource::UserFolder, "a.exe"),
            // Names of files only, not ways to them.
            (StartupSource::UserFolder, r"folder\b.exe"),
            (StartupSource::UserFolder, r"..\outside.exe"),
            (StartupSource::UserFolder, ".."),
            (StartupSource::UserFolder, ""),
            (StartupSource::UserFolder, "folder"),
        ] {
            let result = world.store.set(&key(source, name), Switch::Off);
            assert_eq!(result, Err(StartupError::Gone), "{name}");
        }
        assert_eq!(world.key_to_read(r"user\Explorer\StartupApproved\Run"), []);
        assert_eq!(
            world.key_to_read(r"user\Explorer\StartupApproved\StartupFolder"),
            []
        );
    }

    /// Reads and writes nothing. These places decide what a switch changes.
    #[test]
    fn real_places_are_those_of_windows() {
        let store = WindowsStartup::new();
        let run = |hive, path: &str| (Some((hive, path.to_owned())), None);
        let folder = |id| (None, Some(id));
        for (source, origin, hive, list) in [
            (
                StartupSource::User,
                run(Hive::User, r"Software\Microsoft\Windows\CurrentVersion\Run"),
                Hive::User,
                "Run",
            ),
            (
                StartupSource::UserFolder,
                folder(GUID::from_u128(0xb97d20bb_f46a_4c97_ba10_5e3608430854)),
                Hive::User,
                "StartupFolder",
            ),
            (
                StartupSource::Machine,
                run(
                    Hive::Machine,
                    r"Software\Microsoft\Windows\CurrentVersion\Run",
                ),
                Hive::Machine,
                "Run",
            ),
            (
                StartupSource::Machine32,
                run(
                    Hive::Machine,
                    r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
                ),
                Hive::Machine,
                "Run32",
            ),
            (
                StartupSource::MachineFolder,
                folder(GUID::from_u128(0x82a5ea35_d9cd_47c5_9629_e15d2f714e6e)),
                Hive::Machine,
                "StartupFolder",
            ),
        ] {
            let found = match store.origin(source) {
                Origin::Registry(hive, path) => (Some((hive, path)), None),
                Origin::Folder(Folder::Known(id)) => (None, Some(*id)),
                Origin::Folder(Folder::At(_)) => (None, None),
            };
            assert_eq!(found, origin, "{source:?}");
            let approved = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\";
            let approved = (hive, format!("{approved}{list}"));
            assert_eq!(store.approved(source), approved, "{source:?}");
        }
    }

    #[test]
    fn target_that_may_be_far_away_is_not_looked_at() {
        for target in [
            r"\??\UNC\nowhere.invalid\a\b.exe",
            r"a.exe",
            r"\\nowhere.invalid\a\b.exe",
        ] {
            let look = look_at(PathBuf::from(target));
            assert!(matches!(look, StartupFile::Remote(_)), "{target}");
        }
    }

    /// Reads the real places, and changes nothing. What is there differs from computer to computer.
    #[test]
    fn real_computer_can_be_read() {
        assert_eq!(WindowsStartup::new().read().unread, []);
    }
}
