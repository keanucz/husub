//! Getting husub ready for the browsers to start it, and taking all of that away again.

mod browsers;
mod download;

use std::{
    env::{self, consts::EXE_SUFFIX},
    fs,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::{self, Command},
};

use anyhow::{Context, Result, bail, ensure};
use download::Download;

use crate::{
    command_line::typed,
    config::Config,
    log::say,
    programs::Programs,
    speech::{self, Model},
    system::under,
};

/// OpenAI's Whisper large-v3-turbo.
const WHISPER: Download = Download {
    address: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/\
        ggml-large-v3-turbo-q8_0.bin",
    size: 874_188_075,
    fingerprint: "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1",
};
/// Moondream's Parakeet Ultra, which they made out of NVIDIA's Parakeet.
const PARAKEET: Download = Download {
    address: "https://huggingface.co/handy-computer/parakeet-ultra-gguf/resolve/\
        a1539be1b849ea7463b88343e5277b373d0c4ea9/parakeet-ultra-Q8_0.gguf",
    size: 740_363_168,
    fingerprint: "007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59",
};
/// Everything of ours, apart from the subtitles that were made.
const OURS: [&str; 9] = [
    "bin",
    "models",
    "hosts",
    "extension",
    "translators",
    "helper.log",
    "settings.json",
    "settings.json.new",
    "settings.lock",
];
/// The first version of husub works in these as well.
const SHARED: [&str; 2] = ["audio", "claude-work"];

pub fn install(config: &Config, programs: &Programs) -> Result<()> {
    let models = speech::needed()?;
    let program = env::current_exe().context("husub cannot find its own file")?;
    let husub = place(&program, &config.folder.join("bin"))?;
    browsers::tell(config, &husub)?;
    say(format_args!("The browsers know where husub is now: {}", husub.display()));
    for &model in models {
        bring(model, &config.models(), programs).context("The speech model could not be downloaded")?;
    }
    // A browser does not know where a terminal looks for programs, so it has to work without that.
    let checked = Command::new(&husub).arg("check").env_remove("PATH").status();
    let is_ready = checked.context("husub cannot be started")?.success();
    let again = typed(config.account.system, &husub, "check");
    ensure!(is_ready, "It is installed, though. Once that is mended, this is enough: {again}");
    say(concat!("Everything is ready. The extension for your browser is at ", env!("CARGO_PKG_REPOSITORY")));
    Ok(())
}

fn bring(model: Model, folder: &Path, programs: &Programs) -> Result<()> {
    let (download, name) = match model {
        Model::Whisper => (WHISPER, "Whisper"),
        Model::Parakeet => (PARAKEET, "Parakeet"),
    };
    let is_terminal = io::stdout().is_terminal();
    let mut shown = None;
    let progress = |arrived: u64| {
        let percent = arrived * 100 / download.size;
        if shown.is_none() || is_terminal && shown != Some(percent) {
            let (size, mut terminal) = (download.size / 1_000_000, io::stdout());
            write!(terminal, "\rDownloading the speech model {name}: {percent}% of {size} MB").ok();
            terminal.flush().ok();
        }
        shown = Some(percent);
    };
    let done = download.fetch(&folder.join(model.file()), programs, progress);
    if shown.is_some() {
        say("");
    }
    done
}

/// Puts a copy of the program into the folder, and says where it is.
fn place(program: &Path, folder: &Path) -> Result<PathBuf> {
    let husub = folder.join(format!("husub{EXE_SUFFIX}"));
    if same_file::is_same_file(program, &husub).unwrap_or(false) {
        return Ok(husub);
    }
    copy(program, folder, &husub).with_context(|| format!("could not copy husub to {}", husub.display()))?;
    Ok(husub)
}

fn copy(program: &Path, folder: &Path, husub: &Path) -> io::Result<()> {
    let (new, old) = (folder.join("husub.new"), folder.join("husub.old"));
    fs::create_dir_all(folder)?;
    // Not `fs::copy`: macOS and Windows mark what somebody has downloaded, and that would copy the mark as well. The
    // browser could not start husub then.
    fs::write(&new, fs::read(program)?)?;
    #[cfg(unix)]
    fs::set_permissions(&new, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    if cfg!(windows) {
        // A program that is running cannot be replaced there, but it can be moved out of the way.
        fs::rename(husub, &old).ok();
    }
    fs::rename(new, husub)?;
    // If this one is still running, it goes the next time.
    fs::remove_file(old).ok();
    Ok(())
}

/// Takes away everything but the subtitles that were made.
pub fn remove(config: &Config) -> Result<()> {
    browsers::forget(config)?;
    if cfg!(windows) {
        // The second one is usually the same as the first, but always on the same drive as husub.
        clear(&config.folder.join("bin"), &[env::temp_dir(), config.account.data.join("Temp")]);
    }
    let is_older_one_here = under(&config.account.home, "Library/LaunchAgents/local.husub.plist").exists();
    let shared = SHARED.iter().filter(|_| !is_older_one_here);
    let left: Vec<_> = OURS.iter().chain(shared).filter_map(|name| delete(&config.folder.join(name)).err()).collect();
    if !left.is_empty() {
        let left: Vec<_> = left.iter().map(|error| format!("{error:#}")).collect();
        bail!("Some of husub is still there:\n{}", left.join("\n"));
    }
    say("husub is gone. Remove the extension in the browser itself.");
    // An empty folder goes too.
    if fs::remove_dir(&config.folder).is_err() && config.saved().exists() {
        say(format_args!("The subtitles it made are still in {}", config.saved().display()));
    }
    Ok(())
}

/// Windows does not delete a program that is running, and this is probably one of them. It only lets us move them away,
/// to the first of these places that is on the same drive.
fn clear(folder: &Path, places: &[PathBuf]) {
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = format!("{}-{}", process::id(), file.file_name().display());
        let mut ways = places.iter().map(|place| place.join(&name));
        if let Some(away) = ways.find(|away| fs::rename(file.path(), away).is_ok()) {
            fs::remove_file(away).ok();
        }
    }
}

fn delete(path: &Path) -> Result<()> {
    let is_folder = path.symlink_metadata().is_ok_and(|about| about.is_dir());
    match if is_folder { fs::remove_dir_all(path) } else { fs::remove_file(path) } {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done.with_context(|| format!("could not delete {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::{browsers::tests::Person, *};

    fn write(file: &Path, text: &str) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    #[test]
    fn a_copy_of_the_program_goes_into_the_folder() {
        let home = tempfile::tempdir().unwrap();
        let (program, folder) = (home.path().join("downloads/husub-1.1"), home.path().join("new/bin"));
        for version in ["one", "two"] {
            write(&program, version);
            let husub = place(&program, &folder).unwrap();
            assert_eq!(husub, folder.join(format!("husub{EXE_SUFFIX}")));
            assert_eq!(fs::read_to_string(&husub).unwrap(), version);
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "nothing else is left behind");
            #[cfg(unix)]
            assert_eq!(std::os::unix::fs::MetadataExt::mode(&husub.metadata().unwrap()) & 0o777, 0o755);
        }
    }

    /// macOS asks people before it starts something that they have downloaded, and a browser cannot answer.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_copy_does_not_count_as_downloaded() {
        const MARK: &str = "com.apple.quarantine";
        let home = tempfile::tempdir().unwrap();
        let program = home.path().join("husub");
        write(&program, "one");
        let xattr = |words: &[&str], file: &Path| Command::new("xattr").args(words).arg(file).output().unwrap().status;
        assert!(xattr(&["-w", MARK, "0081;0;Firefox;"], &program).success());
        let husub = place(&program, &home.path().join("bin")).unwrap();
        assert!(xattr(&["-p", MARK], &program).success() && !xattr(&["-p", MARK], &husub).success());
    }

    #[test]
    fn a_program_that_is_in_its_place_stays_there() {
        let home = tempfile::tempdir().unwrap();
        let program = home.path().join(format!("husub{EXE_SUFFIX}"));
        write(&program, "one");
        assert_eq!(place(&program, home.path()).unwrap(), program);
        assert_eq!(fs::read_to_string(program).unwrap(), "one");
    }

    /// Windows does not let anybody write to a program that is running, or delete it.
    #[cfg(windows)]
    #[test]
    fn can_replace_a_program_that_is_running() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("bin");
        let husub = place(Path::new(r"C:\Windows\System32\PING.EXE"), &folder).unwrap();
        let mut running = std::process::Command::new(&husub).args(["-n", "30", "127.0.0.1"]).spawn().unwrap();
        let program = home.path().join("new.exe");
        write(&program, "two");
        place(&program, &folder).unwrap();
        assert_eq!(fs::read_to_string(&husub).unwrap(), "two");
        running.kill().and_then(|()| running.wait()).unwrap();
        place(&program, &folder).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "the old one goes as soon as it can");
    }

    /// Some people have their temp folder on another drive, and a program that is running cannot go there.
    #[test]
    fn moves_the_program_to_the_first_place_that_takes_it() {
        let home = tempfile::tempdir().unwrap();
        let [bin, other] = ["bin", "other"].map(|name| home.path().join(name));
        write(&bin.join("husub.exe"), "one");
        fs::create_dir(&other).unwrap();
        clear(&bin, &[home.path().join("not there"), other.clone()]);
        assert_eq!([&bin, &other].map(|folder| fs::read_dir(folder).unwrap().count()), [0, 0]);
    }

    /// And that is what `husub remove` is while it works.
    #[cfg(windows)]
    #[test]
    fn can_take_away_a_program_that_is_running() {
        let person = Person::new();
        let folder = person.config.folder.join("bin");
        let husub = place(Path::new(r"C:\Windows\System32\PING.EXE"), &folder).unwrap();
        let mut running = std::process::Command::new(&husub).args(["-n", "30", "127.0.0.1"]).spawn().unwrap();
        remove(&person.config).unwrap();
        assert!(!folder.exists());
        running.kill().and_then(|()| running.wait()).unwrap();
    }

    const FILES: [&str; 11] = [
        "bin/husub",
        "models/speech.bin",
        "hosts/firefox.json",
        "extension/chrome/manifest.json",
        "translators/codex/x",
        "audio/x.m4a",
        "claude-work/x",
        "helper.log",
        "settings.json",
        "settings.json.new",
        "settings.lock",
    ];

    /// What is left of husub in somebody's home folder after it was removed.
    fn left(config: &Config) -> Vec<&'static str> {
        let others = ["cache/abcDEF12_-x.json", "something else"];
        FILES.iter().chain(&others).for_each(|name| write(&under(&config.folder, name), ""));
        remove(config).unwrap();
        assert!(others.iter().all(|name| under(&config.folder, name).exists()));
        FILES.into_iter().filter(|name| under(&config.folder, name).exists()).collect()
    }

    #[test]
    fn takes_everything_away_but_the_subtitles() {
        let Person { config, .. } = &Person::new();
        assert!(left(config).is_empty());
        fs::remove_dir_all(config.saved()).unwrap();
        fs::remove_file(config.folder.join("something else")).unwrap();
        // Nothing is wrong if there is nothing left to take away.
        remove(config).unwrap();
        assert!(!config.folder.exists(), "an empty folder is no use to anybody");
    }

    #[test]
    fn leaves_what_the_older_version_still_needs() {
        let person = Person::new();
        write(&person.home.path().join("Library/LaunchAgents/local.husub.plist"), "");
        assert_eq!(left(&person.config), ["audio/x.m4a", "claude-work/x"]);
    }

    #[test]
    fn the_browsers_forget_it_too() {
        let person = Person::new();
        browsers::tell(&person.config, Path::new("/somewhere/husub")).unwrap();
        assert!(!person.found().is_empty());
        remove(&person.config).unwrap();
        assert!(person.found().is_empty());
    }
}
