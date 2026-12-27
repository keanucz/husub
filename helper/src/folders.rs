//! A terminal knows more folders with programs than a browser does, because people add theirs in their shell's settings.
//! husub remembers the ones it needs, or it would work in a terminal and then not in the browser.

use std::{
    iter,
    path::{Path, PathBuf},
};

use anyhow::Result;

use crate::{config::Config, programs::Programs, settings::Settings};

/// Nobody has programs in more places than this, but some terminals have a new one every time.
const MOST_FOLDERS: usize = 20;
/// Everything that husub could need. Some of the others are scripts for node.
const NEEDED: [&str; 9] = ["yt-dlp", "ffmpeg", "deno", "node", "curl", "claude", "codex", "agy", "ollama"];

/// Saves in which folders those programs are that only this terminal knows about. They stay in the order in which it
/// looks, so that a browser finds the same ones.
pub fn remember(config: &Config, programs: &Programs) -> Result<()> {
    let found: Vec<_> = NEEDED.iter().filter_map(|name| Some(programs.find(name)?.parent()?.to_owned())).collect();
    let is_news = |folder: &&PathBuf| found.contains(folder) && !config.usual.contains(folder);
    let new: Vec<_> = config.path.iter().filter(is_news).flat_map(|folder| with_target(folder)).collect();
    let add = |older: &[PathBuf]| {
        let older = older.iter().filter(|folder| folder.is_dir()).cloned();
        let all = new.iter().cloned().chain(older);
        let each_once = all.fold(Vec::new(), |mut folders, folder| {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
            folders
        });
        each_once.into_iter().take(MOST_FOLDERS).collect::<Vec<_>>()
    };
    let file = config.settings();
    // Whoever needs the settings complains if they make no sense.
    let is_done = Settings::load(&file).map_or(true, |now| new.is_empty() || add(&now.folders) == now.folders);
    if is_done {
        return Ok(());
    }
    Settings::change(&file, |now| {
        let now = now?;
        Ok(Settings { folders: add(&now.folders), ..now })
    })
}

/// The folder, and where it leads if it is a link. Some programs that change between versions of node make a new link
/// for every terminal and delete it later. Others keep the link and change where it leads.
fn with_target(folder: &Path) -> impl Iterator<Item = PathBuf> {
    // Windows has another way of writing these, which many programs there do not understand.
    let target = if cfg!(unix) { folder.canonicalize().ok() } else { None };
    iter::once(folder.to_owned()).chain(target)
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, fs, path::PathBuf};

    use super::*;
    use crate::{pretend, system::System};

    struct Terminal {
        home: PathBuf,
        _folder: tempfile::TempDir,
    }

    impl Terminal {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            // On macOS there is a link on the way to it.
            let home = if cfg!(unix) { folder.path().canonicalize().unwrap() } else { folder.path().into() };
            Self { home, _folder: folder }
        }

        fn folder(&self, name: &str) -> PathBuf {
            self.home.join(name)
        }

        /// What husub knows if it is started by somebody with these folders on their $PATH, on a computer without any
        /// programs.
        fn config(&self, path: &[&str]) -> Config {
            let path = std::env::join_paths(path.iter().map(|name| self.folder(name))).unwrap();
            let home: OsString = self.home.clone().into();
            let config = Config::load(System::HERE, |name| match name {
                "HOME" | "USERPROFILE" => Some(home.clone()),
                "HUSUB_FOLDER" => Some(self.folder("husub").into()),
                "PATH" => Some(path.clone()),
                _ => None,
            })
            .unwrap();
            let usual = config.usual.iter().filter(|folder| folder.starts_with(&self.home)).cloned().collect();
            Config { usual, ..config }
        }

        fn remember(&self, path: &[&str]) {
            let config = self.config(path);
            remember(&config, &Programs::new(config.everywhere())).unwrap();
        }

        fn remembered(&self) -> Vec<PathBuf> {
            Settings::load(&self.config(&[]).settings()).unwrap().folders
        }
    }

    #[test]
    fn a_browser_finds_what_a_terminal_has_found() {
        let terminal = Terminal::new();
        pretend::program(&terminal.folder("tools"), "agy", "");
        pretend::program(&terminal.folder("others"), "something-else", "");
        let find = || Programs::new(terminal.config(&[]).everywhere()).find("agy");
        assert_eq!(find(), None);
        terminal.remember(&["others", "tools"]);
        assert!(find().unwrap().starts_with(terminal.folder("tools")));
        assert_eq!(terminal.remembered(), [terminal.folder("tools")], "only what it needs");
    }

    #[test]
    fn a_browser_finds_the_same_ones_as_the_terminal() {
        let terminal = Terminal::new();
        for folder in ["old", "new"] {
            pretend::program(&terminal.folder(folder), "agy", "");
            pretend::program(&terminal.folder(folder), "node", "");
        }
        pretend::program(&terminal.folder("another"), "codex", "");
        let folders = |names: &[&str]| names.iter().map(|name| terminal.folder(name)).collect::<Vec<_>>();
        terminal.remember(&["old", "another"]);
        assert_eq!(terminal.remembered(), folders(&["old", "another"]));
        // It has changed its mind about which ones to use.
        terminal.remember(&["new", "another", "old"]);
        assert_eq!(terminal.remembered(), folders(&["new", "another", "old"]));
        // Another terminal does not know all of them.
        terminal.remember(&["another"]);
        assert_eq!(terminal.remembered(), folders(&["another", "new", "old"]));
    }

    /// Some programs that change between versions of node make a new link for every terminal, and delete it later.
    #[cfg(unix)]
    #[test]
    fn remembers_where_a_link_leads_as_well() {
        let terminal = Terminal::new();
        pretend::program(&terminal.folder("versions/26"), "agy", "");
        let link = terminal.folder("terminal-1");
        std::os::unix::fs::symlink(terminal.folder("versions/26"), &link).unwrap();
        terminal.remember(&["terminal-1"]);
        assert_eq!(terminal.remembered(), [link.clone(), terminal.folder("versions/26")]);
        fs::remove_file(link).unwrap();
        assert!(Programs::new(terminal.config(&[]).everywhere()).find("agy").is_some());
    }

    #[test]
    fn does_not_remember_more_and_more() {
        let terminal = Terminal::new();
        let names: Vec<_> = (0..MOST_FOLDERS + 5).map(|number| format!("version {number}")).collect();
        for name in &names {
            pretend::program(&terminal.folder(name), "agy", "");
            terminal.remember(&[name]);
        }
        let newest: Vec<_> = names.iter().rev().take(MOST_FOLDERS).map(|name| terminal.folder(name)).collect();
        assert_eq!(terminal.remembered(), newest);
    }

    #[test]
    fn writes_nothing_if_nothing_is_new() {
        let terminal = Terminal::new();
        pretend::program(&terminal.folder("tools"), "agy", "");
        terminal.remember(&["tools"]);
        let settings = terminal.config(&[]).settings();
        let same = fs::read_to_string(&settings).unwrap() + "\n";
        fs::write(&settings, &same).unwrap();
        terminal.remember(&["tools"]);
        assert_eq!(fs::read_to_string(settings).unwrap(), same);
    }

    #[test]
    fn nothing_is_saved_when_everything_is_where_it_usually_is() {
        let terminal = Terminal::new();
        pretend::program(&terminal.folder(".local/bin"), "agy", "");
        pretend::program(&terminal.folder("tools"), "agy", "");
        terminal.remember(&["tools", ".local/bin"]);
        assert!(!terminal.config(&[]).settings().exists());
    }

    #[test]
    fn forgets_folders_that_are_gone_when_there_is_a_new_one() {
        let terminal = Terminal::new();
        for version in ["v1", "v2"] {
            pretend::program(&terminal.folder(version), "agy", "");
            terminal.remember(&[version]);
            assert_eq!(terminal.remembered(), [terminal.folder(version)]);
            fs::remove_dir_all(terminal.folder(version)).unwrap();
        }
    }

    #[test]
    fn leaves_settings_that_make_no_sense_alone() {
        let terminal = Terminal::new();
        pretend::program(&terminal.folder("tools"), "agy", "");
        let settings = terminal.config(&[]).settings();
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        fs::write(&settings, "{half").unwrap();
        terminal.remember(&["tools"]);
        assert_eq!(fs::read_to_string(settings).unwrap(), "{half");
    }
}
