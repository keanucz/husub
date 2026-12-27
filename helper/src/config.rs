//! Where husub keeps its things on this computer, and where it finds what it needs.

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow};

use crate::{
    settings::{Address, Settings},
    system::{Account, System},
};

const OLLAMA: &str = "http://127.0.0.1:11434";

#[derive(Clone, Debug)]
pub struct Config {
    pub account: Account,
    /// Everything husub writes goes in here.
    pub folder: PathBuf,
    /// Where yt-dlp, ffmpeg and the others usually are.
    pub usual: Vec<PathBuf>,
    /// Where whoever started husub would look for programs.
    pub path: Vec<PathBuf>,
    /// Where husub has seen programs before.
    pub remembered: Vec<PathBuf>,
    /// Where Ollama can be reached.
    pub ollama: Address,
    /// Where Ollama keeps its models.
    pub ollama_models: PathBuf,
    /// Where the Claude account is that whoever started husub works with, if they said so.
    pub claude: Option<PathBuf>,
}

impl Config {
    /// `variable` looks up an environment variable. The ones that start with HUSUB are there for the tests.
    pub fn load(system: System, variable: impl Fn(&str) -> Option<OsString>) -> Result<Self> {
        let account = Account::find(system, &variable).context("the home folder is not known")?;
        let folder = variable("HUSUB_FOLDER").map_or_else(|| account.data.join("husub"), PathBuf::from);
        let list = |name| variable(name).map(|list| env::split_paths(&list).collect::<Vec<_>>());
        let (usual, path, remembered) = match list("HUSUB_PROGRAMS") {
            Some(only) => (only, Vec::new(), Vec::new()),
            None => (
                account.programs(&variable),
                list("PATH").unwrap_or_default(),
                Settings::load(&settings(&folder)).unwrap_or_default().folders,
            ),
        };
        let ollama = variable("HUSUB_OLLAMA").unwrap_or_else(|| OLLAMA.into()).to_string_lossy().into_owned();
        let ollama = Address::try_from(ollama).map_err(|error| anyhow!("Ollama's place is {error}"))?;
        let ollama_models = variable("OLLAMA_MODELS").map(PathBuf::from);
        let ollama_models = ollama_models.unwrap_or_else(|| account.home.join(".ollama").join("models"));
        let claude = variable("CLAUDE_CONFIG_DIR").filter(|folder| !folder.is_empty()).map(PathBuf::from);
        Ok(Self { account, folder, usual, path, remembered, ollama, ollama_models, claude })
    }

    /// All the folders to look for programs in. What a terminal knows is newer than what husub remembers.
    pub fn everywhere(&self) -> Vec<PathBuf> {
        [self.usual.as_slice(), &self.path, &self.remembered].concat()
    }

    /// Finished subtitles, one file per video.
    pub fn saved(&self) -> PathBuf {
        self.folder.join("cache")
    }

    /// Sound files, while a video is being worked on.
    pub fn sound(&self) -> PathBuf {
        self.folder.join("audio")
    }

    /// Folders for the programs that translate to run in.
    pub fn translators(&self) -> PathBuf {
        self.folder.join("translators")
    }

    /// What the user has chosen.
    pub fn settings(&self) -> PathBuf {
        settings(&self.folder)
    }

    /// What can turn speech into text.
    pub fn models(&self) -> PathBuf {
        self.folder.join("models")
    }

    pub fn log(&self) -> PathBuf {
        self.folder.join("helper.log")
    }
}

fn settings(folder: &Path) -> PathBuf {
    folder.join("settings.json")
}

#[cfg(test)]
impl Config {
    /// What husub would know if this were somebody's home folder. Nothing in it touches the real one.
    pub fn at(home: &Path) -> Self {
        let registry = format!(r"Software\husub-test\{}", home.file_name().unwrap().display());
        let config = Self::load(System::HERE, |name| match name {
            "HOME" | "USERPROFILE" => Some(home.into()),
            "HUSUB_REGISTRY" => Some(registry.clone().into()),
            _ => None,
        });
        config.unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &[(&str, &str)] = &[("HOME", "/me"), ("USERPROFILE", "/me")];

    fn load(system: System, variables: &[(&str, OsString)]) -> Result<Config> {
        let home = HOME.iter().map(|&(name, value)| (name, value.into()));
        let all: Vec<(&str, OsString)> = home.chain(variables.iter().cloned()).collect();
        Config::load(system, |name| all.iter().find(|(other, _)| *other == name).map(|(_, value)| value.clone()))
    }

    #[test]
    fn everything_is_kept_in_one_folder() {
        for (system, folder) in [
            (System::Mac, "/me/Library/Application Support/husub"),
            (System::Linux, "/me/.local/share/husub"),
            (System::Windows, "/me/AppData/Local/husub"),
        ] {
            let config = load(system, &[]).unwrap();
            assert_eq!(config.folder, Path::new(folder));
            assert_eq!(config.saved(), Path::new(folder).join("cache"));
            assert_eq!(config.ollama_models, Path::new("/me/.ollama/models"));
            assert_eq!(config.ollama.as_str(), "http://127.0.0.1:11434/v1");
        }
        assert!(Config::load(System::HERE, |_| None).is_err());
    }

    #[test]
    fn looks_where_programs_usually_are_then_where_the_terminal_would_and_then_where_it_has_seen_them() {
        let folder = tempfile::tempdir().unwrap();
        let seen = Settings { folders: vec!["/me/seen".into()], ..Settings::default() };
        Settings::change(&folder.path().join("settings.json"), |_| Ok(seen)).unwrap();
        let path = env::join_paths(["/usr/bin", "/me/tools"]).unwrap();
        let config = load(System::Linux, &[("PATH", path), ("HUSUB_FOLDER", folder.path().into())]).unwrap();
        assert_eq!(config.usual[0], Path::new("/me/.local/bin"));
        let others: Vec<_> = config.everywhere().into_iter().skip(config.usual.len()).collect();
        assert_eq!(others, [Path::new("/usr/bin"), Path::new("/me/tools"), Path::new("/me/seen")]);
    }

    #[test]
    fn hears_which_claude_account_a_terminal_works_with() {
        for (value, expected) in [("/me/.claude-work", Some(Path::new("/me/.claude-work"))), ("", None)] {
            let config = load(System::HERE, &[("CLAUDE_CONFIG_DIR", value.into())]).unwrap();
            assert_eq!(config.claude.as_deref(), expected);
        }
        assert_eq!(load(System::HERE, &[]).unwrap().claude, None);
    }

    #[test]
    fn tests_can_move_everything_elsewhere() {
        let elsewhere = [
            ("HUSUB_OLLAMA", "127.0.0.1:1".into()),
            ("HUSUB_FOLDER", "/tmp/x".into()),
            ("HUSUB_PROGRAMS", env::join_paths(["/tmp/tools", "/bin"]).unwrap()),
            ("PATH", "/usr/bin".into()),
        ];
        let config = load(System::HERE, &elsewhere).unwrap();
        assert_eq!(config.sound(), Path::new("/tmp/x/audio"));
        assert_eq!(config.everywhere(), [Path::new("/tmp/tools"), Path::new("/bin")]);
        assert_eq!(config.ollama.as_str(), "http://127.0.0.1:1/v1");
    }
}
