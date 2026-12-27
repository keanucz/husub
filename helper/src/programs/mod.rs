//! Running the other programs husub needs: yt-dlp, ffmpeg, curl and whatever translates. They never run for longer than
//! allowed, and never for longer than husub itself.

#[cfg(unix)]
#[path = "unix.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

use std::{
    env,
    error::Error,
    ffi::OsString,
    fmt,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, ExitStatus, Stdio},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use system::Group;

/// How often to look whether a program has ended.
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// How long a program gets to clean up when it is told to stop.
const GRACE: Duration = Duration::from_secs(2);
/// The same when husub itself is ending. Browsers do not wait for husub much longer than this either.
const SHORT_GRACE: Duration = Duration::from_millis(300);
/// What programs may know about the user, besides what `system` adds: the way out to the internet, and where some of
/// them keep their things if that is not the usual place.
const PASSED_ON: &[&str] = &[
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "CODEX_HOME",
    "OLLAMA_MODELS",
];

pub struct Programs {
    /// The folders to look in, in this order.
    folders: Vec<PathBuf>,
    /// The same ones, for the programs themselves.
    path: OsString,
    running: Mutex<Running>,
}

#[derive(Default)]
struct Running {
    /// Every program gets a group of its own, so that whatever it starts can be ended with it.
    groups: Vec<Arc<Group>>,
    closing: bool,
}

pub struct Finished<T> {
    pub ok: bool,
    pub output: T,
    /// What the program wrote to its error output.
    pub errors: String,
}

/// Somebody was not finished in the time they had.
#[derive(Debug)]
pub struct TookTooLong(pub String);

impl fmt::Display for TookTooLong {
    fn fmt(&self, text: &mut fmt::Formatter) -> fmt::Result {
        write!(text, "{} took too long", self.0)
    }
}

impl Error for TookTooLong {}

/// A program that works for us in the background. It ends when this is dropped.
pub struct Service {
    programs: Arc<Programs>,
    child: Child,
    group: Arc<Group>,
}

impl Programs {
    pub fn new(folders: Vec<PathBuf>) -> Self {
        // Anything but a whole path would depend on the folder that husub happens to be started in.
        let is_fine = |folder: &PathBuf| folder.is_absolute() && env::join_paths([folder]).is_ok();
        let folders: Vec<_> = folders.into_iter().filter(is_fine).collect();
        let path = env::join_paths(&folders).unwrap_or_default();
        Self { folders, path, running: Mutex::default() }
    }

    /// Where a program is, or None if it is not installed.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        self.folders.iter().find_map(|folder| system::find(folder, name))
    }

    /// A command to fill in and give to `run`. It sees none of the browser's own settings.
    pub fn command(&self, name: &str) -> Result<Command> {
        let file = self.find(name).with_context(|| format!("{name} is not installed"))?;
        let mut command = Command::new(&file);
        // Some programs take settings from the folder they run in. The one that husub was started in can be full of
        // somebody else's files, such as downloads.
        command.current_dir(file.parent().unwrap_or(&file));
        command.env_clear().env("PATH", &self.path).envs(system::LANGUAGE.iter().copied());
        let names = PASSED_ON.iter().chain(system::PASSED_ON);
        command.envs(names.filter_map(|&name| Some((name, env::var_os(name)?))));
        Ok(command)
    }

    /// Runs a command to its end. `read` takes in what it prints, while it is still running.
    pub fn run<T: Send>(
        &self,
        mut command: Command,
        input: &str,
        limit: Duration,
        read: impl FnOnce(ChildStdout) -> io::Result<T> + Send,
    ) -> Result<Finished<T>> {
        let name = name_of(&command);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let (mut child, group) = self.start(command).with_context(|| format!("could not start {name}"))?;
        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (Some(mut stdin), Some(stdout), Some(mut stderr)) = pipes else { bail!("could not talk to {name}") };
        thread::scope(|scope| {
            // All three at once, or a full pipe could make both sides wait for each other for ever.
            scope.spawn(move || stdin.write_all(input.as_bytes()).ok());
            let output = scope.spawn(move || read(stdout));
            let errors = scope.spawn(move || {
                let mut bytes = Vec::new();
                stderr.read_to_end(&mut bytes).map(|_| String::from_utf8_lossy(&bytes).into_owned())
            });
            let status = self.wait(&mut child, &group, limit);
            // Nobody may act on a program that was cut off because husub is ending. It could cost a good sound file.
            while self.running().closing {
                thread::park();
            }
            let status = status?.ok_or_else(|| TookTooLong(name.clone()))?;
            Ok(Finished {
                ok: status.success(),
                output: output.join().map_err(|_| anyhow!("could not read what {name} said"))??,
                errors: errors.join().map_err(|_| anyhow!("could not read what {name} complained about"))??,
            })
        })
    }

    /// Starts a program that keeps running until the answer is dropped. Nobody reads what it says.
    pub fn keep(self: &Arc<Self>, command: Command) -> Result<Service> {
        let name = name_of(&command);
        let mut command = system::watched(command);
        command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        let (child, group) = self.start(command).with_context(|| format!("could not start {name}"))?;
        Ok(Service { programs: self.clone(), child, group })
    }

    fn start(&self, mut command: Command) -> Result<(Child, Arc<Group>)> {
        let mut running = self.running();
        if running.closing {
            bail!("husub is closing");
        }
        let (child, group) = Group::start(&mut command)?;
        let group = Arc::new(group);
        running.groups.push(group.clone());
        Ok((child, group))
    }

    /// How the program ended, or None when it had to be stopped because the time was up.
    fn wait(&self, child: &mut Child, group: &Arc<Group>, limit: Duration) -> Result<Option<ExitStatus>> {
        let mut end = Instant::now() + limit;
        let mut steps = [Group::ask_to_end, Group::end].into_iter();
        let mut in_time = true;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= end
                && let Some(step) = steps.next()
            {
                in_time = false;
                step(group);
                end += GRACE;
            }
            thread::sleep(LOOK_EVERY);
        };
        // Anything it left behind would keep our end of the pipes open.
        group.end();
        self.forget(group);
        Ok(in_time.then_some(status))
    }

    fn forget(&self, group: &Arc<Group>) {
        self.running().groups.retain(|other| !Arc::ptr_eq(other, group));
    }

    fn running(&self) -> MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends everything that is still running and lets nothing new start. Whoever waits for one of those programs never
    /// gets an answer, so this is only for when husub itself is about to end.
    pub fn stop_all(&self) {
        self.running().closing = true;
        self.running().groups.iter().for_each(|group| group.ask_to_end());
        let end = Instant::now() + SHORT_GRACE;
        while Instant::now() < end && !self.running().groups.is_empty() {
            thread::sleep(LOOK_EVERY / 5);
        }
        self.running().groups.iter().for_each(|group| group.end());
    }

    /// Ends husub at once, together with everything it started. This skips the usual tidying up, which is not safe while
    /// the speech model may still be busy on another thread.
    pub fn leave(&self, code: i32) -> ! {
        self.stop_all();
        system::leave(code)
    }

    /// Makes Ctrl+C, and other ways of being told to stop, end everything that husub started too.
    pub fn leave_when_told(self: &Arc<Self>) -> Result<()> {
        let programs = self.clone();
        system::when_told_to_stop(move |code| programs.leave(code))
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.group.ask_to_end();
        let end = Instant::now() + GRACE;
        // Asking the program itself first lets go of it, so that it does not count as running any more.
        while self.child.try_wait().is_ok_and(|status| status.is_none()) || !self.group.is_over() {
            if Instant::now() >= end {
                self.group.end();
                break;
            }
            thread::sleep(LOOK_EVERY / 5);
        }
        self.programs.forget(&self.group);
    }
}

fn name_of(command: &Command) -> String {
    Path::new(command.get_program()).file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use std::{fs, io::read_to_string, sync::mpsc};

    use super::*;
    use crate::pretend::{self, is_running, wait_until, who};

    const LONG: Duration = Duration::from_secs(20);
    const FOR_EVER: &str = "while true; do sleep 1; done";

    fn programs() -> Arc<Programs> {
        Arc::new(Programs::new(pretend::shells()))
    }

    fn shell(programs: &Programs, script: &str) -> Command {
        let mut command = programs.command("sh").unwrap();
        command.args(["-c", script]);
        command
    }

    /// What a script has written into a file by now, but only whole lines.
    fn note(folder: &tempfile::TempDir, name: &str) -> String {
        wait_until("the script has written it down", || pretend::read(folder.path(), name).ends_with('\n'));
        pretend::read(folder.path(), name)
    }

    fn here(folder: &tempfile::TempDir) -> String {
        pretend::plain(folder.path())
    }

    #[test]
    fn hands_over_the_input_and_gives_back_everything_the_program_says() {
        let programs = programs();
        let script = "cat; echo first >&2; echo last >&2; exit 3";
        let done = programs.run(shell(&programs, script), "szia", LONG, read_to_string).unwrap();
        assert_eq!((done.ok, done.output.as_str(), done.errors.as_str()), (false, "szia", "first\nlast\n"));
        assert!(programs.run(shell(&programs, "true"), "", LONG, read_to_string).unwrap().ok);
    }

    #[test]
    fn a_program_that_ignores_a_long_input_does_not_block() {
        let programs = programs();
        let done = programs.run(shell(&programs, "echo done"), &"x".repeat(1 << 20), LONG, read_to_string).unwrap();
        assert_eq!(done.output, "done\n");
    }

    #[test]
    fn a_program_that_takes_too_long_is_ended_with_everything_it_started() {
        let folder = tempfile::tempdir().unwrap();
        let programs = programs();
        let script = format!("sleep 60 & {} > '{}/child'; wait", who("$!"), here(&folder));
        let start = Instant::now();
        let limit = Duration::from_secs(1);
        let error = programs.run(shell(&programs, &script), "", limit, read_to_string).err();
        assert_eq!(error.unwrap().to_string(), "sh took too long");
        assert!(start.elapsed() < Duration::from_secs(6));
        let child = note(&folder, "child");
        wait_until("the program's own program has ended", || !is_running(&child));
    }

    #[test]
    fn something_left_running_in_the_background_does_not_hold_us_up() {
        let programs = programs();
        let start = Instant::now();
        let script = format!("sleep 60 & {}", who("$!"));
        let done = programs.run(shell(&programs, &script), "", LONG, read_to_string).unwrap();
        assert!(done.ok && start.elapsed() < Duration::from_secs(5));
        wait_until("it has ended", || !is_running(&done.output));
    }

    #[test]
    fn closing_husub_ends_what_is_running_and_starts_nothing_new() {
        for trap in ["", "trap '' TERM; "] {
            let folder = tempfile::tempdir().unwrap();
            let programs = programs();
            let script = format!("{trap}{} > '{}/process'; {FOR_EVER}", who("$$"), here(&folder));
            let command = shell(&programs, &script);
            let (tell, told) = mpsc::channel();
            let others = programs.clone();
            thread::spawn(move || tell.send(others.run(command, "", LONG, read_to_string).is_ok()));
            let process = note(&folder, "process");
            let start = Instant::now();
            programs.stop_all();
            assert!(start.elapsed() < Duration::from_secs(1), "{trap}");
            wait_until("it has ended", || !is_running(&process));
            let answer = told.recv_timeout(Duration::from_millis(200));
            assert!(answer.is_err(), "nobody acts on a program that was cut off by closing");
            assert!(programs.run(shell(&programs, "true"), "", LONG, read_to_string).is_err());
        }
    }

    #[test]
    fn a_service_ends_with_everything_it_started_when_it_is_let_go() {
        let folder = tempfile::tempdir().unwrap();
        let programs = programs();
        let script = format!(
            "sleep 60 & {} > '{folder}/child'; {} > '{folder}/service'; wait",
            who("$!"),
            who("$$"),
            folder = here(&folder)
        );
        let service = programs.keep(shell(&programs, &script)).unwrap();
        let processes = [note(&folder, "service"), note(&folder, "child")];
        assert!(processes.iter().all(|process| is_running(process)));
        assert!(programs.run(shell(&programs, "true"), "", LONG, read_to_string).unwrap().ok, "others can run too");

        let start = Instant::now();
        drop(service);
        assert!(processes.iter().all(|process| !is_running(process)), "nothing is left when it is gone");
        assert!(start.elapsed() < GRACE, "it did not have to be forced");
        assert!(programs.running().groups.is_empty());
    }

    #[test]
    fn a_service_that_does_not_want_to_end_is_ended_anyway() {
        let folder = tempfile::tempdir().unwrap();
        let programs = programs();
        let script = format!("trap '' TERM; {} > '{}/service'; {FOR_EVER}", who("$$"), here(&folder));
        let service = programs.keep(shell(&programs, &script)).unwrap();
        let process = note(&folder, "service");
        drop(service);
        wait_until("it has ended", || !is_running(&process));
    }

    #[cfg(unix)]
    #[test]
    fn a_service_ends_even_if_husub_is_killed() {
        for trap in ["", "trap '' TERM; "] {
            let folder = tempfile::tempdir().unwrap();
            let programs = programs();
            let script = format!("{trap}{} > '{}/service'; {FOR_EVER}", who("$$"), here(&folder));
            let mut service = programs.keep(shell(&programs, &script)).unwrap();
            let process = note(&folder, "service");
            // All that the service notices then is that nobody holds the other side of its input any more.
            service.child.stdin = None;
            wait_until("it has ended", || !is_running(&process));
        }
    }

    #[test]
    fn closing_husub_ends_a_service_too() {
        let folder = tempfile::tempdir().unwrap();
        let programs = programs();
        let script = format!("{} > '{}/service'; sleep 60", who("$$"), here(&folder));
        let _service = programs.keep(shell(&programs, &script)).unwrap();
        let process = note(&folder, "service");
        programs.stop_all();
        wait_until("it has ended", || !is_running(&process));
    }

    #[test]
    fn looks_in_its_own_folders_only_and_says_what_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        let programs = Programs::new(vec![folder.path().into()]);
        fs::write(folder.path().join("yt-dlp"), "not a program").unwrap();
        assert_eq!(programs.command("yt-dlp").unwrap_err().to_string(), "yt-dlp is not installed");
        pretend::program(folder.path(), "yt-dlp", "");
        let found = programs.command("yt-dlp").unwrap();
        assert!(Path::new(found.get_program()).starts_with(folder.path()));
        assert_eq!(programs.command("sh").unwrap_err().to_string(), "sh is not installed");
        assert_eq!((programs.find("yt-dlp").is_some(), programs.find("sh")), (true, None));
        fs::create_dir(folder.path().join("ffmpeg")).unwrap();
        assert_eq!(programs.find("ffmpeg"), None, "a folder is not a program");
    }

    #[test]
    fn folders_that_are_of_no_use_do_not_get_in_the_way() {
        let folder = tempfile::tempdir().unwrap();
        pretend::program(folder.path(), "yt-dlp", "");
        // The first three depend on where husub happens to be started, and the last one cannot be on anybody's PATH.
        let impossible = if cfg!(windows) { "C:\\one\"two" } else { "/one:two" };
        let folders = ["", ".", "tests", impossible].map(PathBuf::from);
        let programs = Programs::new(folders.into_iter().chain([folder.path().to_owned()]).collect());
        let command = programs.command("yt-dlp").unwrap();
        let path = command.get_envs().find(|(name, _)| *name == "PATH").and_then(|(_, path)| path);
        assert_eq!(path, Some(folder.path().as_os_str()));
    }

    #[test]
    fn programs_see_nothing_of_the_folder_that_husub_was_started_in() {
        // yt-dlp takes settings from the folder it runs in, and those could be a stranger's.
        for is_service in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            pretend::program(folder.path(), "yt-dlp", "echo here > mark");
            let programs = Arc::new(Programs::new(pretend::path(folder.path())));
            let command = programs.command("yt-dlp").unwrap();
            if is_service {
                let _service = programs.keep(command).unwrap();
                assert_eq!(note(&folder, "mark"), "here\n");
            } else {
                assert!(programs.run(command, "", LONG, read_to_string).unwrap().ok);
                assert_eq!(pretend::read(folder.path(), "mark"), "here\n");
            }
        }
    }

    #[test]
    fn programs_see_a_plain_environment() {
        let folder = tempfile::tempdir().unwrap();
        let programs = programs();
        let command = |file| shell(&programs, &format!("env > '{}/{file}'", here(&folder)));
        assert!(programs.run(command("program"), "", LONG, read_to_string).unwrap().ok);
        let _service = programs.keep(command("service")).unwrap();
        for file in ["program", "service"] {
            let seen = note(&folder, file);
            let names: Vec<_> = seen.lines().filter_map(|line| line.split_once('=')).map(|(name, _)| name).collect();
            assert!(names.contains(&"PATH"), "{file}: {names:?}");
            assert!(cfg!(windows) || names.contains(&"HOME") && names.contains(&"LANG"), "{file}: {names:?}");
            assert!(!names.iter().any(|name| name.starts_with("CARGO")), "{file}: {names:?}");
        }
    }
}
