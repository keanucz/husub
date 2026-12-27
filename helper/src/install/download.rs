//! Getting a big file from the internet, in as many goes as it takes.

use std::{
    fs::{self, File},
    io::{self, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::ChildStdout,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::{
    programs::{Finished, Programs},
    web,
};

/// Enough for the slowest line. curl gives up long before that if nothing arrives any more.
const LONGEST: Duration = Duration::from_secs(24 * 60 * 60);
/// After how many seconds without anything new it does so.
const PATIENCE: &str = "60";
/// How curl's complaint starts if a server, or something on the way to it, only gives out whole files.
const ONLY_WHOLE: &str = "curl: (33";

/// A file on the internet that never changes.
pub struct Download<'a> {
    pub address: &'a str,
    /// In bytes.
    pub size: u64,
    /// Its SHA-256 in small letters. No other file has the same one.
    pub fingerprint: &'a str,
}

impl Download<'_> {
    /// Puts it into `file`, unless it is there already. `progress` hears how many bytes have arrived.
    pub fn fetch(&self, file: &Path, programs: &Programs, progress: impl FnMut(u64) + Send) -> Result<()> {
        if self.is(file) {
            return Ok(());
        }
        let mut part = file.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        self.bring(&part, programs, progress)?;
        if !self.is(&part) {
            fs::remove_file(&part).ok();
            bail!("it came, but not in one piece. Try the same command again.");
        }
        fs::rename(&part, file).with_context(|| format!("could not save {}", file.display()))
    }

    /// Whether this is the whole file, and not something else.
    fn is(&self, file: &Path) -> bool {
        file.metadata().is_ok_and(|about| about.len() == self.size)
            && fingerprint(file).is_ok_and(|found| found == self.fingerprint)
    }

    /// Adds what is still missing to the part that is there from the last time.
    fn bring(&self, part: &Path, programs: &Programs, progress: impl FnMut(u64) + Send) -> Result<()> {
        let problem = || format!("could not save {}", part.display());
        fs::create_dir_all(part.parent().unwrap_or(part)).with_context(problem)?;
        // Windows would not let us empty a file that is only open for adding to it.
        let file = File::options().write(true).create(true).truncate(false).open(part);
        let mut file = file.with_context(problem)?;
        let arrived = file.seek(SeekFrom::End(0)).with_context(problem)?;
        if arrived >= self.size {
            return Ok(());
        }
        let mut target = Counted { file, arrived, progress };
        let mut done = self.rest(&mut target, programs).with_context(problem)?;
        if !done.ok && web::reason(&done.errors).0 == ONLY_WHOLE {
            target.start_again().with_context(problem)?;
            done = self.rest(&mut target, programs).with_context(problem)?;
        }
        if !done.ok {
            bail!("{}. The same command goes on where it stopped.", web::reason(&done.errors).1);
        }
        Ok(())
    }

    /// Asks for everything that `target` does not have yet.
    fn rest(&self, target: &mut Counted<impl FnMut(u64) + Send>, programs: &Programs) -> Result<Finished<u64>> {
        let mut curl = programs.command("curl")?;
        curl.args(["-q", "--silent", "--show-error", "--fail", "--location", "--connect-timeout", PATIENCE]);
        curl.args(["--speed-limit", "1", "--speed-time", PATIENCE]);
        curl.args(["--continue-at", &target.arrived.to_string(), self.address]);
        programs.run(curl, "", LONGEST, |mut output: ChildStdout| io::copy(&mut output, target))
    }
}

/// A file that says how long it has become.
struct Counted<P> {
    file: File,
    arrived: u64,
    progress: P,
}

impl<P> Counted<P> {
    fn start_again(&mut self) -> io::Result<()> {
        self.arrived = 0;
        self.file.rewind()?;
        self.file.set_len(0)
    }
}

impl<P: FnMut(u64)> Write for Counted<P> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let length = self.file.write(bytes)?;
        self.arrived += length as u64;
        (self.progress)(self.arrived);
        Ok(length)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn fingerprint(file: &Path) -> io::Result<String> {
    struct Hash(Sha256);
    impl Write for Hash {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.update(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut hash = Hash(Sha256::new());
    io::copy(&mut File::open(file)?, &mut hash)?;
    Ok(hash.0.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::pretend::{self, Server};

    const TEXT: &str = "All happy families are alike";
    const FINGERPRINT: &str = "2a21d2b8678c37639667dce5ef22dbc8676830b99b8123e437d006301bbd2c15";

    /// The file as the internet has it, and the folder that it should end up in.
    struct Desk {
        folder: tempfile::TempDir,
        server: Server,
    }

    impl Desk {
        fn new(answer: impl Fn(&pretend::Asked) -> (u16, String) + Send + 'static) -> Self {
            Self { folder: tempfile::tempdir().unwrap(), server: Server::start(answer) }
        }

        /// Gives what is in the file afterwards, or what went wrong, and what `progress` heard last.
        fn fetch(&self) -> (Result<String, String>, u64) {
            let programs = Programs::new(pretend::path(&self.folder.path().join("tools")));
            let address = format!("{}/model", self.server.address);
            let download = Download { address: &address, size: TEXT.len() as u64, fingerprint: FINGERPRINT };
            let mut last = 0;
            let done = download.fetch(&self.folder.path().join("models/file.bin"), &programs, |bytes| last = bytes);
            (done.map(|()| self.read("file.bin")).map_err(|error| format!("{error:#}")), last)
        }

        fn write(&self, name: &str, text: &str) {
            fs::create_dir_all(self.folder.path().join("models")).unwrap();
            fs::write(self.folder.path().join("models").join(name), text).unwrap();
        }

        fn read(&self, name: &str) -> String {
            pretend::read(&self.folder.path().join("models"), name)
        }

        fn files(&self) -> usize {
            fs::read_dir(self.folder.path().join("models")).unwrap().count()
        }
    }

    #[test]
    fn brings_the_file_and_says_how_far_it_is() {
        let desk = Desk::new(|_| (200, TEXT.into()));
        assert_eq!(desk.fetch(), (Ok(TEXT.into()), TEXT.len() as u64));
        assert_eq!(desk.files(), 1, "nothing else is left behind");
        assert_eq!(desk.server.asked()[0].what, "GET /model");
    }

    #[test]
    fn a_file_that_is_there_already_is_not_fetched_again() {
        let desk = Desk::new(|_| (500, String::new()));
        desk.write("file.bin", TEXT);
        assert_eq!(desk.fetch(), (Ok(TEXT.into()), 0));
        assert!(desk.server.asked().is_empty());
    }

    #[test]
    fn a_file_that_got_damaged_is_replaced() {
        let desk = Desk::new(|_| (200, TEXT.into()));
        desk.write("file.bin", &TEXT.replace("happy", "hoppy"));
        assert_eq!(desk.fetch().0, Ok(TEXT.into()));
    }

    #[test]
    fn goes_on_where_it_stopped_the_last_time() {
        let desk = Desk::new(|asked| match asked.headers.contains("range: bytes=10-\r\n") {
            true => (206, TEXT[10..].into()),
            false => (200, TEXT.into()),
        });
        desk.write("file.bin.part", &TEXT[..10]);
        assert_eq!(desk.fetch(), (Ok(TEXT.into()), TEXT.len() as u64));
        assert!(desk.server.asked()[0].headers.contains("range: bytes=10-"));
        assert_eq!(desk.files(), 1);
    }

    #[test]
    fn starts_again_if_the_server_only_gives_out_whole_files() {
        let desk = Desk::new(|_| (200, TEXT.into()));
        desk.write("file.bin.part", &TEXT[..10]);
        assert_eq!(desk.fetch(), (Ok(TEXT.into()), TEXT.len() as u64));
        let has_range: Vec<_> = desk.server.asked().iter().map(|asked| asked.headers.contains("range: ")).collect();
        assert_eq!(has_range, [true, false]);
        assert_eq!(desk.files(), 1);
    }

    #[test]
    fn only_has_to_look_at_it_if_all_of_it_had_arrived() {
        let desk = Desk::new(|_| (416, String::new()));
        desk.write("file.bin.part", TEXT);
        assert_eq!(desk.fetch().0, Ok(TEXT.into()));
        assert!(desk.server.asked().is_empty());
    }

    #[test]
    fn keeps_what_has_arrived_when_the_connection_breaks() {
        let desk = Desk::new(|_| (200, TEXT.into()));
        let curl = "printf 'All happy'; echo 'curl: (18) end of response with 19 bytes missing' >&2; exit 18";
        pretend::program(&desk.folder.path().join("tools"), "curl", curl);
        let (done, last) = desk.fetch();
        let problem = done.unwrap_err();
        assert!(problem.contains("end of response with 19 bytes missing"), "{problem}");
        assert!(problem.contains("goes on where it stopped"), "{problem}");
        assert_eq!((desk.read("file.bin.part").as_str(), last), ("All happy", 9));
    }

    #[test]
    fn keeps_nothing_from_before_if_it_had_to_start_again() {
        let desk = Desk::new(|_| (500, String::new()));
        desk.write("file.bin.part", "Something else");
        let curl = "case \"$*\" in *'--continue-at 0'*) printf 'All happy'; echo 'curl: (18) broke' >&2; exit 18;; esac
            echo 'curl: (33) no ranges' >&2; exit 33";
        pretend::program(&desk.folder.path().join("tools"), "curl", curl);
        assert!(desk.fetch().0.unwrap_err().contains("goes on where it stopped"));
        assert_eq!(desk.read("file.bin.part"), "All happy");
    }

    #[test]
    fn something_else_in_its_place_is_thrown_away() {
        for wrong in [TEXT.replace("happy", "hoppy"), TEXT.repeat(3), "sorry".into()] {
            let desk = Desk::new(move |_| (200, wrong.clone()));
            let problem = desk.fetch().0.unwrap_err();
            assert!(problem.contains("not in one piece"), "{problem}");
            assert_eq!(desk.files(), 0);
        }
    }

    #[test]
    fn says_what_the_server_thought_of_it() {
        let desk = Desk::new(|_| (404, "no such file".into()));
        let problem = desk.fetch().0.unwrap_err();
        assert!(problem.contains("404"), "{problem}");
        assert_eq!(desk.read("file.bin.part"), "", "the page with the complaint is no part of the file");
    }
}
