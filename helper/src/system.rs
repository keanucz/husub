//! What is different between macOS, Linux and Windows: where a program keeps its things, and where others are.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

const MAC: &[&str] = &[
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
    "/Applications/Ollama.app/Contents/Resources",
];
const LINUX: &[&str] = &["/home/linuxbrew/.linuxbrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/snap/bin"];

/// All of them are known everywhere, so that the tests can try each one on any computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Mac,
    /// And everything that is like it.
    Linux,
    Windows,
}

/// One person's account on this computer.
#[derive(Clone, Debug)]
pub struct Account {
    pub system: System,
    pub home: PathBuf,
    /// Where programs keep what they have made, in a folder each.
    pub data: PathBuf,
    /// Where they keep their settings.
    pub settings: PathBuf,
    /// Where every browser has something of its own. On Windows this is a place in the registry and not a folder.
    pub browsers: PathBuf,
}

impl System {
    pub const HERE: Self = if cfg!(target_os = "macos") {
        Self::Mac
    } else if cfg!(windows) {
        Self::Windows
    } else {
        Self::Linux
    };
}

impl Account {
    /// `variable` looks up an environment variable. None if there is no home folder.
    pub fn find(system: System, variable: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        let folder = |name| variable(name).map(PathBuf::from);
        // The rules for the ones that start with XDG say that anything but a whole path does not count.
        let whole = |name| folder(name).filter(|path| path.has_root());
        let home = folder(if system == System::Windows { "USERPROFILE" } else { "HOME" })?;
        let support = under(&home, "Library/Application Support");
        let (data, settings) = match system {
            System::Mac => (support.clone(), support),
            System::Linux => (
                whole("XDG_DATA_HOME").unwrap_or_else(|| under(&home, ".local/share")),
                whole("XDG_CONFIG_HOME").unwrap_or_else(|| under(&home, ".config")),
            ),
            System::Windows => (
                folder("LOCALAPPDATA").unwrap_or_else(|| under(&home, "AppData/Local")),
                folder("APPDATA").unwrap_or_else(|| under(&home, "AppData/Roaming")),
            ),
        };
        let browsers = match system {
            System::Windows => folder("HUSUB_REGISTRY").unwrap_or_else(|| "Software".into()),
            _ => settings.clone(),
        };
        Some(Self { system, home, data, settings, browsers })
    }

    /// The folders where the programs that husub needs usually are. Browsers know hardly any of them.
    pub fn programs(&self, variable: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
        let home = |path| under(&self.home, path);
        let others = match self.system {
            System::Mac => MAC.iter().map(PathBuf::from).collect(),
            System::Linux => LINUX.iter().map(PathBuf::from).collect(),
            System::Windows => {
                // Only places where nobody else can put anything. Chocolatey's is on everybody's PATH if it is there.
                let own = [
                    under(&self.settings, "npm"),
                    under(&self.data, "Microsoft/WinGet/Links"),
                    home("scoop/shims"),
                    under(&self.data, "Programs/OpenAI/Codex/bin"),
                    under(&self.data, "agy/bin"),
                    under(&self.data, "Programs/Ollama"),
                ];
                let windows = variable("SystemRoot").map(|folder| under(Path::new(&folder), "System32"));
                own.into_iter().chain(windows).collect::<Vec<_>>()
            }
        };
        [home(".local/bin"), home(".deno/bin")].into_iter().chain(others).collect()
    }
}

/// Makes a folder that nobody else who uses this computer can look into. On Windows, everything in people's own folders
/// is like that.
pub fn private_folder(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    #[cfg(unix)]
    fs::set_permissions(folder, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}

/// A path inside a folder, written the way this computer does it.
pub fn under(folder: &Path, path: &str) -> PathBuf {
    path.split('/').fold(folder.to_owned(), |folder, name| folder.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows understands paths that are written like these too.
    fn account(system: System, list: &[(&str, &str)]) -> Account {
        Account::find(system, variables(list)).unwrap()
    }

    fn variables(list: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name| list.iter().find(|(other, _)| *other == name).map(|(_, value)| value.into())
    }

    #[test]
    fn knows_where_things_are_kept() {
        let mac = account(System::Mac, &[("HOME", "/Users/me"), ("XDG_DATA_HOME", "/data")]);
        assert_eq!(mac.data, Path::new("/Users/me/Library/Application Support"));
        assert_eq!((mac.home, mac.settings), ("/Users/me".into(), mac.data));

        let linux = account(System::Linux, &[("HOME", "/home/me")]);
        assert_eq!(linux.data, Path::new("/home/me/.local/share"));
        assert_eq!(linux.settings, Path::new("/home/me/.config"));

        let windows = account(System::Windows, &[("USERPROFILE", "/c/me"), ("HOME", "/git")]);
        assert_eq!(windows.data, Path::new("/c/me/AppData/Local"));
        assert_eq!(windows.settings, Path::new("/c/me/AppData/Roaming"));
        assert!(Account::find(System::HERE, |_| None).is_none());
    }

    #[test]
    fn people_can_have_moved_things() {
        let moved = [("HOME", "/home/me"), ("XDG_DATA_HOME", "/data"), ("XDG_CONFIG_HOME", "/config")];
        let linux = account(System::Linux, &moved);
        assert_eq!((linux.data, linux.settings), ("/data".into(), "/config".into()));
        // The rules for these two say that anything but a whole path does not count.
        let wrong = [("HOME", "/home/me"), ("XDG_DATA_HOME", "data"), ("XDG_CONFIG_HOME", "")];
        let linux = account(System::Linux, &wrong);
        assert_eq!(linux.data, Path::new("/home/me/.local/share"));
        assert_eq!(linux.settings, Path::new("/home/me/.config"));

        let moved = [("USERPROFILE", "/c/me"), ("LOCALAPPDATA", "/d/local"), ("APPDATA", "/d/roaming")];
        let windows = account(System::Windows, &moved);
        assert_eq!((windows.data, windows.settings), ("/d/local".into(), "/d/roaming".into()));
    }

    #[test]
    fn knows_where_programs_usually_are() {
        let home = [("HOME", "/me"), ("USERPROFILE", "/me"), ("SystemRoot", "/windows"), ("ProgramData", "/all")];
        let folders = |system| account(system, &home).programs(variables(&home));
        for (system, expected) in [
            (System::Mac, &["/me/.local/bin", "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"][..]),
            (System::Mac, &["/me/.deno/bin", "/Applications/Ollama.app/Contents/Resources"]),
            (System::Linux, &["/me/.local/bin", "/me/.deno/bin", "/usr/local/bin", "/usr/bin", "/bin", "/snap/bin"]),
            (System::Linux, &["/home/linuxbrew/.linuxbrew/bin"]),
            (System::Windows, &["/me/.local/bin", "/me/AppData/Roaming/npm", "/me/AppData/Local/Programs/Ollama"]),
            (System::Windows, &["/me/AppData/Local/Microsoft/WinGet/Links", "/me/scoop/shims", "/me/.deno/bin"]),
            (System::Windows, &["/windows/System32"]),
        ] {
            let folders = folders(system);
            let missing: Vec<_> = expected.iter().filter(|&folder| !folders.contains(&folder.into())).collect();
            assert!(missing.is_empty(), "{system:?}: {missing:?} not in {folders:?}");
        }
        // Anybody who uses the computer can make new folders in this one, and put their own curl there.
        assert!(!folders(System::Windows).iter().any(|folder| folder.starts_with("/all")));
        // What people install for themselves is newer than what came with the computer.
        assert_eq!(folders(System::Linux)[0], Path::new("/me/.local/bin"));
    }
}
