//! Starts the finished program the way a person does in a terminal.

mod pretend;

use std::{
    env,
    env::consts::EXE_SUFFIX,
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

const HUSUB: &str = env!("CARGO_BIN_EXE_husub");
const CODEX: &str = "[ $1 = features ] || echo '[\"Good evening!\"]'";

/// husub with only the stand-ins in `home`, and an Ollama that is not running.
fn command(home: &Path, words: &[&str]) -> Command {
    command_of(Path::new(HUSUB), home, words)
}

/// The same with another copy of husub.
fn command_of(husub: &Path, home: &Path, words: &[&str]) -> Command {
    let mut command = Command::new(husub);
    // The browsers of whoever runs the tests hear nothing of this.
    command
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env("HUSUB_REGISTRY", registry(home));
    let programs = env::join_paths(pretend::path(&home.join("tools"))).unwrap();
    command.args(words).env("HUSUB_FOLDER", home).env("HUSUB_PROGRAMS", programs);
    command.env("HUSUB_OLLAMA", "http://127.0.0.1:1").env("OLLAMA_MODELS", home.join("models"));
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

fn registry(home: &Path) -> String {
    format!(r"Software\husub-test\{}", home.file_name().unwrap().display())
}

fn husub(home: &Path, words: &[&str], input: &str) -> Output {
    let mut husub = command(home, words).spawn().unwrap();
    husub.stdin.take().unwrap().write_all(input.as_bytes()).ok();
    husub.wait_with_output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap().replace("\r\n", "\n")
}

#[test]
fn shows_who_can_translate_and_how_to_choose() {
    let home = tempfile::tempdir().unwrap();
    pretend::program(&home.path().join("tools"), "codex", CODEX);
    let done = husub(home.path(), &["translator"], "");
    let said = text(&done.stdout);
    let list = "* claude (not installed)\n2 codex\n  antigravity (not installed)\n  ollama (not installed)\n";
    assert!(done.status.success() && said.starts_with(list), "{said}");
    assert!(said.contains("husub translator codex"), "{said}");
}

#[test]
fn a_new_translator_is_tried_out_at_once() {
    let home = tempfile::tempdir().unwrap();
    pretend::program(&home.path().join("tools"), "codex", CODEX);
    let done = husub(home.path(), &["translator", "codex"], "");
    let said = text(&done.stdout);
    let news = "translation: ready (\"Jó estét kívánok!\" is \"Good evening!\", says codex)\n";
    assert!(done.status.success() && said == news, "{said}");
    assert!(text(&husub(home.path(), &["translator"], "").stdout).contains("* codex\n"));
}

#[test]
fn says_who_takes_over_unless_nobody_should() {
    let home = tempfile::tempdir().unwrap();
    for name in ["claude", "codex"] {
        pretend::program(&home.path().join("tools"), name, CODEX);
    }
    let list = |words: &[&str]| {
        assert!(husub(home.path(), words, "").status.success(), "{words:?}");
        text(&husub(home.path(), &["translator"], "").stdout)
    };
    let said = list(&["translator", "codex"]);
    assert!(said.starts_with("2 claude\n* codex\n") && said.contains("takes over"), "{said}");
    let said = list(&["translator", "codex", "--only"]);
    assert!(said.starts_with("  claude\n* codex\n"), "{said}");
    let said = list(&["translator", "claude"]);
    assert!(said.starts_with("* claude\n2 codex\n"), "{said}");
}

#[test]
fn a_claude_account_can_be_chosen_by_its_address() {
    let home = tempfile::tempdir().unwrap();
    let tools = home.path().join("tools");
    pretend::claude(&tools, &pretend::who_is("me@example.org", "Mine"));
    pretend::account(&home.path().join(".claude-work"), &pretend::who_is("me@work.example", "Work"));
    pretend::account(&home.path().join("elsewhere"), &pretend::who_is("me@other.example", "Other"));
    let list = || {
        let mut husub = command(home.path(), &["translator"]);
        text(&husub.env("CLAUDE_CONFIG_DIR", home.path().join("elsewhere")).output().unwrap().stdout)
    };
    // husub does not wait long for a name, and some computers take their time when a program is new to them.
    let accounts = "* claude me@example.org\n  claude me@work.example\n  claude me@other.example\n";
    pretend::wait_until("everybody has a name", || list().starts_with(accounts));
    let said = list();
    assert!(said.contains("\nTo add a Claude account: ") && said.contains("claude auth login"), "{said}");

    let done = husub(home.path(), &["translator", "claude", "me@work.example"], "");
    let said = text(&done.stdout);
    assert!(said.ends_with("is \"Good evening!\", says claude ~/.claude-work)\n"), "{done:?}");
    assert!(pretend::read(&tools, "asked").trim_end().ends_with(".claude-work: -p"), "that one is tried out");
    assert!(list().starts_with("  claude me@example.org\n* claude me@work.example\n"), "{}", list());

    let done = husub(home.path(), &["translator", "claude", "you@work.example"], "");
    let expected = "Claude Code is not signed in to you@work.example here, only to: me@example.org, me@work.example\n";
    assert_eq!(text(&done.stderr), expected);
}

#[test]
fn says_what_is_wrong_with_a_new_translator() {
    let home = tempfile::tempdir().unwrap();
    pretend::program(&home.path().join("tools"), "claude", "echo 'Not logged in. Please run /login'; exit 1");
    let done = husub(home.path(), &["translator", "claude"], "");
    assert!(!done.status.success());
    assert_eq!(text(&done.stderr), "Claude says: Not logged in. Please run /login\n");
}

/// A server that only lets people in who have the key "secret".
fn locked_server() -> pretend::Server {
    pretend::Server::start(|asked| match (asked.headers.contains("bearer secret\r\n"), &asked.what) {
        (false, _) => (401, "{}".into()),
        (true, what) if what.contains("models") => (200, r#"{"data": [{"id": "qwen3:32b"}]}"#.into()),
        (true, _) => (200, r#"{"choices": [{"message": {"content": "{\"lines\": [\"Good evening!\"]}"}}]}"#.into()),
    })
}

#[test]
fn a_server_can_have_a_key() {
    let home = tempfile::tempdir().unwrap();
    let server = locked_server();
    let refused = husub(home.path(), &["translator", &server.address], "");
    assert_eq!(text(&refused.stderr), "This server wants a key. Add --key to the end to type one in.\n");
    let done = husub(home.path(), &["translator", &server.address, "--key"], " secret \n");
    let expected = format!("\"Good evening!\", says {}/v1 qwen3:32b)", server.address);
    assert!(text(&done.stdout).contains(&expected), "{done:?}");
    assert!(text(&husub(home.path(), &["translator"], "").stdout).contains("/v1 qwen3:32b\n"));
}

/// Terminals show everything that somebody types unless they are told not to. `script` starts a program in a new one.
#[cfg(unix)]
#[test]
fn a_key_does_not_show_up_while_it_is_typed() {
    use std::{ffi::OsStr, io::Read, thread, time::Duration};
    let home = tempfile::tempdir().unwrap();
    let server = locked_server();
    let husub = command(home.path(), &["translator", &server.address, "--key"]);
    let words = format!("{HUSUB} translator {} --key", server.address);
    let mut script = Command::new("script");
    if cfg!(target_os = "macos") {
        script.args(["-q", "/dev/null"]).args(words.split(' '));
    } else {
        script.args(["-qec", &words, "/dev/null"]);
    }
    let settings: Vec<(&OsStr, &OsStr)> = husub.get_envs().filter_map(|(name, value)| Some((name, value?))).collect();
    let mut terminal = script.envs(settings).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut keyboard, mut screen) = (terminal.stdin.take().unwrap(), terminal.stdout.take().unwrap());
    let mut shown = Vec::new();
    while !text(&shown).contains("press Enter") {
        let mut some = [0; 100];
        let length = screen.read(&mut some).unwrap();
        assert!(length > 0, "it never asked: {}", text(&shown));
        shown.extend(&some[..length]);
    }
    // It asks first, and then tells the terminal.
    thread::sleep(Duration::from_millis(500));
    keyboard.write_all(b"secret\n").unwrap();
    screen.read_to_end(&mut shown).unwrap();
    terminal.wait().unwrap();
    let shown = text(&shown);
    assert!(shown.contains("\"Good evening!\"") && !shown.contains("secret"), "{shown}");
}

#[test]
fn checks_everything_and_says_what_is_missing() {
    let home = tempfile::tempdir().unwrap();
    for name in ["yt-dlp", "ffmpeg"] {
        pretend::program(&home.path().join("tools"), name, "");
    }
    pretend::program(&home.path().join("tools"), "claude", "echo '[\"Good evening!\"]'");
    let done = husub(home.path(), &["check"], "");
    let said = text(&done.stdout);
    assert!(!done.status.success());
    assert!(said.contains("yt-dlp: ready\nffmpeg: ready\ndeno is not installed\n"), "{said}");
    assert!(said.contains("deno is not installed\nspeech model: trying it out"), "{said}");
    assert!(said.contains("The speech model could not be loaded.") && said.contains("\"Good evening!\""), "{said}");
    let advice = said.rsplit_once("\n\n").unwrap().1;
    assert!(advice.to_lowercase().contains("deno") && !advice.contains("ffmpeg"), "{said}");
    assert!(!said.contains(" translator"), "{said}");
}

#[test]
fn notices_what_is_here_but_does_not_work() {
    let home = tempfile::tempdir().unwrap();
    let tools = home.path().join("tools");
    pretend::program(&tools, "yt-dlp", "echo 'python3: No such file or directory' >&2; exit 127");
    pretend::program(&tools, "claude", "echo 'Not logged in. Please run /login'; exit 1");
    let said = text(&husub(home.path(), &["check"], "").stdout);
    assert!(said.contains("yt-dlp does not work: python3: No such file or directory\n"), "{said}");
    let advice = format!("\n\nTo see who else can translate: {HUSUB} translator\n");
    assert!(said.contains("Claude says: Not logged in.") && said.contains(&advice), "{said}");
}

#[test]
fn installs_itself_and_goes_away_again() {
    let home = tempfile::tempdir().unwrap();
    // Not even the real speech model is needed to see most of it.
    let curl = "echo 'curl: (6) Could not resolve host: huggingface.co' >&2; exit 6";
    pretend::program(&home.path().join("tools"), "curl", curl);
    let done = husub(home.path(), &["install"], "");
    assert!(!done.status.success());
    let problem = "The speech model could not be downloaded: Could not resolve host: huggingface.co.";
    assert_eq!(text(&done.stderr), format!("{problem} The same command goes on where it stopped.\n"));
    let installed = home.path().join("bin").join(format!("husub{EXE_SUFFIX}"));
    assert!(text(&done.stdout).contains(&installed.display().to_string()));
    let file = firefox(home.path()).expect("Firefox knows about it");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&file).unwrap()["path"], serde_json::json!(installed));

    // The way people do it: the husub that takes everything away is one of the things that go.
    let done = command_of(&installed, home.path(), &["remove"]).output().unwrap();
    assert!(done.status.success(), "{}", text(&done.stderr));
    assert!(!home.path().join("bin").exists() && !home.path().join("settings.json").exists());
    assert_eq!(firefox(home.path()), None);
}

/// What Firefox finds if it looks for husub.
#[cfg(unix)]
fn firefox(home: &Path) -> Option<String> {
    let mac = "Library/Application Support/Mozilla/NativeMessagingHosts";
    let folder = if cfg!(target_os = "macos") { mac } else { ".mozilla/native-messaging-hosts" };
    fs::read_to_string(home.join(folder).join("local.husub.json")).ok()
}

#[cfg(windows)]
fn firefox(home: &Path) -> Option<String> {
    let key = format!(r"{}\Mozilla\NativeMessagingHosts\local.husub", registry(home));
    let file = windows_registry::CURRENT_USER.open(key).ok()?.get_string("").unwrap();
    Some(fs::read_to_string(file).unwrap())
}

#[test]
fn ollama_never_outlives_it() {
    // The second one does not listen when it is asked to end.
    for script in ["sleep 60", "trap '' TERM; while true; do sleep 1; done"] {
        let home = tempfile::tempdir().unwrap();
        let tools = home.path().join("tools");
        pretend::program(&tools, "ollama", &format!("{} > \"$here/process\"; {script}", pretend::who("$$")));
        let mut husub = command(home.path(), &["translator", "ollama", "gemma4"]).spawn().unwrap();
        pretend::wait_until("Ollama starts", || pretend::read(&tools, "process").ends_with('\n'));
        let ollama = pretend::read(&tools, "process");
        assert!(pretend::is_running(&ollama));
        // This gives it no chance to tidy up.
        husub.kill().and_then(|()| husub.wait()).unwrap();
        pretend::wait_until("Ollama has ended", || !pretend::is_running(&ollama));
    }
}

/// It shows which videos somebody has watched, and on many a Linux others can look into people's folders.
#[cfg(unix)]
#[test]
fn nobody_else_can_look_into_its_folder() {
    use std::os::unix::fs::MetadataExt;
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("share/husub");
    command(home.path(), &["translator"]).env("HUSUB_FOLDER", &folder).output().unwrap();
    assert_eq!(folder.metadata().unwrap().mode() & 0o777, 0o700);
}

#[test]
fn does_not_mind_when_nobody_reads_to_the_end() {
    let home = tempfile::tempdir().unwrap();
    for words in [&["translator"][..], &["check"], &["remove"]] {
        let mut husub = command(home.path(), words).spawn().unwrap();
        drop(husub.stdout.take());
        let said = text(&husub.wait_with_output().unwrap().stderr);
        assert!(!said.contains("panicked"), "{words:?}: {said}");
    }
}

#[test]
fn explains_itself_when_it_is_not_understood() {
    let home = tempfile::tempdir().unwrap();
    let done = husub(home.path(), &["translator", "cluade"], "");
    assert!(!done.status.success() && text(&done.stderr).contains("husub sub <link or id>"));
}

/// Names of files can be anything there, and so can the words that a program is started with.
#[cfg(unix)]
#[test]
fn does_not_mind_words_that_are_no_text() {
    let home = tempfile::tempdir().unwrap();
    let word = std::os::unix::ffi::OsStrExt::from_bytes(b"\xff");
    let done = command(home.path(), &["check"]).arg::<&std::ffi::OsStr>(word).output().unwrap();
    assert!(text(&done.stderr).contains("husub sub <link or id>"), "{}", text(&done.stderr));
}
