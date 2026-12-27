//! Stand-ins for what husub needs from the outside: programs, and servers with a language model. The tests in `src` use
//! them too.
#![allow(dead_code, reason = "no test needs all of it")]

use std::{
    fs, io,
    io::{BufRead, BufReader, Read, Write},
    iter,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

/// Where every computer keeps its ordinary programs, curl for instance.
#[cfg(unix)]
const SYSTEM: &[&str] = &["/usr/bin", "/bin"];
#[cfg(windows)]
const SYSTEM: &[&str] = &[r"C:\Windows\System32"];
/// Windows has no shell for our scripts of its own. This one comes with Git.
#[cfg(windows)]
const SHELL: &str = r"C:\Program Files\Git\bin\sh.exe";

/// A piece of shell script that says which process "$$" or "$!" is, by the number that the rest of the computer uses.
pub fn who(process: &str) -> String {
    if cfg!(windows) { format!("cat /proc/{process}/winpid") } else { format!("echo {process}") }
}

/// A path the way a shell script can write it, on Windows too.
pub fn plain(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Where `sh` is.
pub fn shells() -> Vec<PathBuf> {
    if cfg!(windows) { vec![r"C:\Program Files\Git\bin".into()] } else { ordinary() }
}

fn ordinary() -> Vec<PathBuf> {
    SYSTEM.iter().map(PathBuf::from).collect()
}

/// Puts a stand-in for a program into a folder: a shell script that knows the folder as $here.
pub fn program(folder: &Path, name: &str, script: &str) {
    fs::create_dir_all(folder).unwrap();
    let source = folder.join(format!("{name}.sh"));
    fs::write(&source, format!("#!/bin/sh\nhere='{}'\n{script}\n", plain(folder))).unwrap();
    #[cfg(unix)]
    {
        // Not written by this program itself: Linux refuses to start a file as long as somebody has it open for
        // writing, and another test that starts a program at this moment would have it open too.
        let done = Command::new("install").args(["-m", "755"]).arg(&source).arg(folder.join(name)).status();
        assert!(done.unwrap().success());
        fs::remove_file(source).unwrap();
    }
    #[cfg(windows)]
    fs::write(folder.join(format!("{name}.cmd")), format!("@\"{SHELL}\" \"%~dp0{name}.sh\" %*\r\n")).unwrap();
}

/// Claude Code, as far as accounts go. Who is signed in is in a file in the folder of the account.
const CLAUDE: &str = r#"account="${CLAUDE_CONFIG_DIR:-$here}"
echo "${CLAUDE_CONFIG_DIR:-usual}: $1" >> "$here/asked"
[ "$1 $2" = "auth status" ] || { echo '["Good evening!"]'; exit; }
cat "$account/who.json"
! grep -q '"loggedIn": false' "$account/who.json""#;
/// What it says about an account that nobody is signed in to.
pub const NOBODY: &str = r#"{"loggedIn": false, "authMethod": "none", "loginExpiresAt": null}"#;

/// What it says about an account.
pub fn who_is(email: &str, organization: &str) -> String {
    let id = organization.to_lowercase();
    format!(r#"{{"loggedIn": true, "email": "{email}", "orgId": "{id}", "orgName": "{organization}", "x": 1}}"#)
}

/// Puts a stand-in for Claude Code into a folder. `who` is what it says about its usual account.
pub fn claude(folder: &Path, who: &str) {
    program(folder, "claude", CLAUDE);
    fs::write(folder.join("who.json"), who).unwrap();
}

/// Makes the folder of another Claude account.
pub fn account(folder: &Path, who: &str) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join(".claude.json"), "{}").unwrap();
    fs::write(folder.join("who.json"), who).unwrap();
}

/// Where to look for programs: the stand-ins in this folder, and then what every computer has.
pub fn path(folder: &Path) -> Vec<PathBuf> {
    iter::once(folder.to_owned()).chain(ordinary()).collect()
}

/// What a stand-in wrote into a file, or "" if it has not.
pub fn read(folder: &Path, name: &str) -> String {
    fs::read_to_string(folder.join(name)).unwrap_or_default()
}

pub fn is_running(process: &str) -> bool {
    let process = process.trim();
    if cfg!(windows) {
        let list = Command::new("tasklist").args(["/NH", "/FI", &format!("PID eq {process}")]).output().unwrap();
        return String::from_utf8_lossy(&list.stdout).contains(process);
    }
    Command::new("sh").args(["-c", &format!("kill -0 {process}")]).output().unwrap().status.success()
}

#[track_caller]
pub fn wait_until(what: &str, is_true: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_true() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long until {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// A server that answers whatever the test wants, and remembers what it was asked.
pub struct Server {
    pub address: String,
    asked: Arc<Mutex<Vec<Asked>>>,
}

#[derive(Clone, Debug)]
pub struct Asked {
    /// For instance "POST /v1/chat/completions".
    pub what: String,
    /// In small letters, one per line.
    pub headers: String,
    pub body: String,
}

impl Server {
    /// `answer` gives the status and the body for each request. With the status 0 it hangs up instead.
    pub fn start(answer: impl Fn(&Asked) -> (u16, String) + Send + 'static) -> Self {
        Self::on(TcpListener::bind("127.0.0.1:0").unwrap(), answer)
    }

    pub fn on(listener: TcpListener, answer: impl Fn(&Asked) -> (u16, String) + Send + 'static) -> Self {
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::<Mutex<Vec<Asked>>>::default();
        let notes = asked.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                serve(stream.unwrap(), &answer, &notes).ok();
            }
        });
        Self { address, asked }
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
}

fn serve(stream: TcpStream, answer: impl Fn(&Asked) -> (u16, String), notes: &Mutex<Vec<Asked>>) -> io::Result<()> {
    let mut input = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    if input.read_line(&mut first)? == 0 {
        // Somebody only wanted to see whether we are here.
        return Ok(());
    }
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") && input.read_line(&mut headers)? > 0 {}
    let headers = headers.to_lowercase();
    let length = headers.lines().find_map(|line| line.strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    let what = first.trim_end().trim_end_matches(" HTTP/1.1").to_owned();
    let asked = Asked { what, headers, body: String::from_utf8(body).unwrap() };
    notes.lock().unwrap().push(asked.clone());
    let (status, body) = answer(&asked);
    if status == 0 {
        return Ok(());
    }
    // Whoever only asks for the end of something wants to be told that this is what they get.
    let from =
        asked.headers.lines().find_map(|line| line.strip_prefix("range: bytes=")?.trim_end_matches('-').parse().ok());
    let range = from.filter(|_| status == 206).map_or_else(String::new, |from: usize| {
        let end = from + body.len();
        format!("Content-Range: bytes {from}-{}/{end}\r\n", end - 1)
    });
    let length = body.len();
    let head = format!("HTTP/1.1 {status} x\r\nContent-Length: {length}\r\n{range}Connection: close\r\n\r\n");
    (&stream).write_all(format!("{head}{body}").as_bytes())
}
