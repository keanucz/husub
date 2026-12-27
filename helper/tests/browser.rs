//! Starts the finished program the way a browser does.

mod pretend;

use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use pretend::{is_running, wait_until};

const WATCH: &str = r#"{"type":"watch","video":"abcDEF12_-x","position":0}"#;
const BROWSER: [&str; 2] = ["/somewhere/local.husub.json", "husub@local"];

/// A download that does not end by itself, and writes down which process it is.
fn endless() -> String {
    format!("{} > \"$here/process\"; sleep 60", pretend::who("$$"))
}

fn command(home: &Path, words: &[&str], yt_dlp: &str) -> Command {
    let tools = home.join("tools");
    pretend::program(&tools, "yt-dlp", yt_dlp);
    let mut command = Command::new(env!("CARGO_BIN_EXE_husub"));
    command.args(words).env("HUSUB_FOLDER", home);
    command.env("HUSUB_PROGRAMS", env::join_paths(pretend::path(&tools)).unwrap());
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    command
}

fn start(home: &Path, yt_dlp: &str) -> Child {
    command(home, &BROWSER, yt_dlp).spawn().unwrap()
}

/// Waits until the endless download runs, and says which process it is.
fn download(home: &Path) -> String {
    let note = home.join("tools/process");
    wait_until("the download runs", || fs::read_to_string(&note).is_ok_and(|text| text.ends_with('\n')));
    let process = fs::read_to_string(&note).unwrap();
    assert!(is_running(&process));
    process
}

fn hear_the_end(helper: &mut Child) -> serde_json::Value {
    loop {
        let update = hear(helper);
        if update["status"] != "downloading" {
            return update;
        }
    }
}

fn say(helper: &mut Child, message: &str) {
    let input = helper.stdin.as_mut().unwrap();
    input.write_all(&(message.len() as u32).to_ne_bytes()).unwrap();
    input.write_all(message.as_bytes()).unwrap();
}

/// The next message. Fails if none comes, instead of waiting for ever.
fn hear(helper: &mut Child) -> serde_json::Value {
    let mut output = helper.stdout.take().unwrap();
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        let mut length = [0; 4];
        output.read_exact(&mut length).unwrap();
        let mut body = vec![0; u32::from_ne_bytes(length) as usize];
        output.read_exact(&mut body).unwrap();
        tell.send((body, output)).unwrap();
    });
    let (body, output) = told.recv_timeout(Duration::from_secs(10)).expect("husub says nothing");
    helper.stdout = Some(output);
    serde_json::from_slice(&body).unwrap()
}

/// Where everything goes that the helper prints, such as the words of the speech library. Only Linux tells.
#[cfg(target_os = "linux")]
fn prints_to(helper: &Child) -> std::path::PathBuf {
    fs::read_link(format!("/proc/{}/fd/1", helper.id())).unwrap()
}

#[test]
fn ends_at_once_with_everything_it_started_when_the_browser_hangs_up() {
    let home = tempfile::tempdir().unwrap();
    let mut helper = start(home.path(), &endless());
    say(&mut helper, WATCH);
    assert_eq!(hear(&mut helper)["status"], "downloading");
    let download = download(home.path());

    drop(helper.stdin.take());
    let start = Instant::now();
    assert!(helper.wait().unwrap().success());
    assert!(start.elapsed() < Duration::from_secs(1), "took {:?}", start.elapsed());
    wait_until("the download has ended", || !is_running(&download));
}

#[cfg(unix)]
#[test]
fn ends_everything_it_started_when_it_is_told_to_stop() {
    for (signal, words) in [("TERM", &BROWSER), ("INT", &["sub", "abcDEF12_-x"])] {
        let home = tempfile::tempdir().unwrap();
        let mut helper = command(home.path(), words, &endless()).stderr(Stdio::null()).spawn().unwrap();
        if words == &BROWSER {
            say(&mut helper, WATCH);
        }
        let download = download(home.path());
        // `wait` would close it, and that is another way to end the helper.
        let _input = helper.stdin.take();
        Command::new("/bin/kill").args(["-s", signal, &helper.id().to_string()]).status().unwrap();
        assert!(!helper.wait().unwrap().success(), "{signal}");
        wait_until("the download has ended", || !is_running(&download));
    }
}

/// This is how Windows ends programs, and how browsers do it if a program does not end by itself.
#[cfg(windows)]
#[test]
fn everything_it_started_ends_when_it_is_killed() {
    let home = tempfile::tempdir().unwrap();
    let mut helper = start(home.path(), &endless());
    say(&mut helper, WATCH);
    let download = download(home.path());
    helper.kill().unwrap();
    wait_until("the download has ended", || !is_running(&download));
}

#[test]
fn a_second_browser_does_not_work_on_the_same_video() {
    let home = tempfile::tempdir().unwrap();
    let mut first = start(home.path(), &endless());
    say(&mut first, WATCH);
    download(home.path());
    let mut second = start(home.path(), &endless());
    say(&mut second, WATCH);
    let update = hear_the_end(&mut second);
    let problem = "Something else on this computer is already making these subtitles.";
    assert_eq!((&update["status"], &update["message"]), (&"failed".into(), &problem.into()));

    drop(first.stdin.take());
    first.wait().unwrap();
    fs::remove_file(home.path().join("tools/process")).unwrap();
    say(&mut second, WATCH);
    download(home.path());
    drop(second.stdin.take());
    second.wait().unwrap();
}

#[test]
fn carries_on_when_it_cannot_write_to_the_log() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("helper.log")).unwrap();
    let (nobody, errors) = io::pipe().unwrap();
    drop(nobody);
    let mut helper = command(home.path(), &BROWSER, "exit 1").stderr(errors).spawn().unwrap();
    say(&mut helper, WATCH);
    assert_eq!(hear_the_end(&mut helper)["status"], "failed");
    #[cfg(target_os = "linux")]
    assert_eq!(prints_to(&helper), Path::new("/dev/null"), "a stray word would garble what the browser reads");
    drop(helper.stdin.take());
    assert!(helper.wait().unwrap().success());
}

#[test]
fn tells_the_browser_what_went_wrong_and_writes_the_rest_to_the_log() {
    let home = tempfile::tempdir().unwrap();
    let mut helper = start(home.path(), "echo 'ERROR: [youtube] abcDEF12_-x: Video unavailable' >&2; exit 1");
    say(&mut helper, WATCH);
    let update = hear_the_end(&mut helper);
    assert_eq!(
        (&update["status"], &update["message"]),
        (&"failed".into(), &"Could not get the sound: Video unavailable".into())
    );
    #[cfg(target_os = "linux")]
    assert_eq!(prints_to(&helper), home.path().join("helper.log"));
    drop(helper.stdin.take());
    helper.wait().unwrap();
    let log = fs::read_to_string(home.path().join("helper.log")).unwrap();
    assert!(log.contains("abcDEF12_-x: Could not get the sound: Video unavailable"), "{log}");
}
