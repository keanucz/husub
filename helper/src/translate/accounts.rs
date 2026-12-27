//! The user's Claude accounts. Claude Code keeps each one in a folder of its own, and CLAUDE_CONFIG_DIR says which one
//! counts: https://code.claude.com/docs/en/authentication#log-in-with-multiple-accounts

use std::{
    fs, iter,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

use super::{Commands, claude};
use crate::{settings::AccountFolder, system::System};

/// How long Claude Code may take to say who is signed in, while the popup waits. The tests start so many stand-ins at
/// once that some of them need longer.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 3 });
/// Claude Code has this file in the folder of every account but the usual one. Where it is missing, it would make one.
const MARK: &str = ".claude.json";
/// Nobody has more, but there can be copies of a folder.
const MOST: usize = 8;
const LOGIN: &str = "claude auth login";
const SIGNED_OUT: &str = "not signed in";
pub const NOT_INSTALLED: &str = "not installed";

/// One of the user's Claude accounts.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Account {
    pub folder: AccountFolder,
    /// For the popup: its e-mail address, or where it is if nobody knows that, or "" for the usual one.
    pub name: String,
    /// What to type for it in a terminal, or "" if there is nothing to tell it apart.
    #[serde(skip)]
    pub word: String,
    /// Its address, or "".
    #[serde(skip)]
    pub email: String,
    /// Where it is, for people.
    #[serde(skip)]
    pub place: String,
    /// Why it cannot translate, in a few words, or "" if nothing is known against it.
    pub problem: &'static str,
}

/// All of them, and how to get one more.
#[derive(Debug, Default, PartialEq)]
pub struct Accounts {
    pub all: Vec<Account>,
    /// What to type in a terminal to sign in to another one, or "" without Claude Code.
    pub sign_in: String,
}

/// What Claude Code says about the account in a folder.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Status {
    logged_in: Option<bool>,
    email: Option<String>,
    org_id: Option<String>,
    org_name: Option<String>,
}

struct Found {
    folder: PathBuf,
    status: Status,
}

/// Who is signed in to Claude on this computer. `chosen` is the account that counts now, and `here` the one that whoever
/// started husub works with, if they said so.
pub fn accounts(commands: &Commands, system: System, chosen: &Path, here: Option<&Path>) -> Accounts {
    if commands.programs.find("claude").is_none() {
        return Accounts::default();
    }
    let folders = folders(&commands.home, chosen, here);
    // All at once, because the popup waits for the slowest.
    let found: Vec<_> = thread::scope(|all| {
        let asked: Vec<_> = folders.iter().map(|folder| all.spawn(|| ask(commands, folder))).collect();
        let answers = asked.into_iter().map(|one| one.join().unwrap_or_default());
        iter::zip(folders.iter().cloned(), answers).map(|(folder, status)| Found { folder, status }).collect()
    });
    let sign_in = sign_in(system, &commands.home, chosen, &found);
    Accounts { all: named(system, &worth_showing(found, chosen), &commands.home), sign_in }
}

/// Where an account could be: the usual one, whatever has a name like one, and the ones that we were told about.
fn folders(home: &Path, chosen: &Path, here: Option<&Path>) -> Vec<PathBuf> {
    let like = |parent: &Path, start: &str| {
        let files = fs::read_dir(parent).into_iter().flatten().flatten();
        let names = files.filter(|file| file.file_name().to_string_lossy().starts_with(start));
        let mut folders: Vec<_> = names.map(|file| file.path()).collect();
        folders.sort();
        folders
    };
    let here = here.filter(|folder| folder.is_absolute()).map(Path::to_owned);
    let others = like(home, ".claude").into_iter().chain(like(&home.join(".config"), "claude")).chain(here);
    // A name that is no text could not be told to the browser.
    let others = others.filter(|folder| folder.to_str().is_some() && folder.join(MARK).is_file()).take(MOST);
    let mut all = vec![PathBuf::new()];
    for folder in others.chain([chosen.to_owned()]) {
        if !all.contains(&folder) {
            all.push(folder);
        }
    }
    all
}

fn ask(commands: &Commands, folder: &Path) -> Status {
    let Ok(mut command) = claude::command(commands, folder) else {
        return Status { logged_in: Some(false), ..Status::default() };
    };
    command.args(["auth", "status"]);
    // If it does not say, it may still be able to translate.
    let done = commands.run(command, "", PATIENCE);
    done.ok().and_then(|done| serde_json::from_str(&done.output).ok()).unwrap_or_default()
}

/// Without the ones that nobody is signed in to, and without copies. Only the one that was chosen always counts.
fn worth_showing(found: Vec<Found>, chosen: &Path) -> Vec<Found> {
    let mut kept: Vec<Found> = Vec::new();
    for one in found {
        let is_chosen = one.folder == chosen;
        match kept.iter_mut().find(|other| other.is_same(&one)) {
            Some(twin) if is_chosen => *twin = one,
            None if is_chosen || !one.is_signed_out() => kept.push(one),
            _ => {}
        }
    }
    kept
}

fn named(system: System, found: &[Found], home: &Path) -> Vec<Account> {
    let name = |one: &Found| {
        let is_usual = one.folder == Path::new("");
        let place = if is_usual { "~/.claude".to_owned() } else { short(&one.folder, home) };
        let email = one.status.email.clone().filter(|_| !one.is_signed_out()).unwrap_or_default();
        let organization = &one.status.org_name;
        let namesakes: Vec<_> = found.iter().filter(|other| other.status.email == one.status.email).collect();
        let is_shared = namesakes.len() > 1;
        let has_twin = namesakes.iter().filter(|other| other.status.org_name == *organization).count() > 1;
        let (name, word) = match (email.as_str(), organization) {
            ("", _) if is_usual => (String::new(), String::new()),
            ("", _) => (place.clone(), place.clone()),
            _ if !is_shared => (email.clone(), email.clone()),
            (_, Some(organization)) if !has_twin => (format!("{email}, {organization}"), place.clone()),
            _ => (format!("{email}, {place}"), place.clone()),
        };
        let folder = AccountFolder::try_from(one.folder.clone()).unwrap_or_default();
        let problem = if one.is_signed_out() { SIGNED_OUT } else { "" };
        Account { folder, name, word: in_one_piece(system, &word), email, place, problem }
    };
    found.iter().map(name).collect()
}

/// A folder the way people write it.
pub fn short(folder: &Path, home: &Path) -> String {
    match folder.strip_prefix(home) {
        Ok(rest) => rest.iter().fold("~".to_owned(), |path, name| format!("{path}/{}", name.display())),
        Err(_) => folder.display().to_string(),
    }
}

/// How to sign in to the account that was chosen, if nobody is, and otherwise to one that is not there yet.
fn sign_in(system: System, home: &Path, chosen: &Path, found: &[Found]) -> String {
    let usual = PathBuf::new();
    let is_signed_out = |folder: &Path| found.iter().any(|one| one.folder == folder && one.is_signed_out());
    // cmd and PowerShell have different rules for quotes, so there an odd name cannot be written for both.
    let is_easy = |folder: &Path| system != System::Windows || is_plain(&short(folder, home).replace([' ', '\\'], ""));
    let known = [chosen, &usual].into_iter().find(|folder| is_signed_out(folder) && is_easy(folder));
    let new = || {
        let numbered = (2..).map(|number| home.join(format!(".claude-{number}")));
        numbered.into_iter().find(|folder| !folder.exists() || is_signed_out(folder)).unwrap_or_default()
    };
    let folder = known.map_or_else(new, Path::to_owned);
    // Somebody with more than one can have another one set in their terminal.
    let is_only = folder == usual && found.len() == 1;
    let short = short(&folder, home);
    // What is written for Windows works in cmd and in PowerShell, and what is started there later does not hear of it.
    match (system, short.strip_prefix('~')) {
        _ if is_only => LOGIN.into(),
        (System::Windows, _) if folder == usual => format!("cmd /c \"set CLAUDE_CONFIG_DIR=& {LOGIN}\""),
        (System::Windows, rest) => {
            let folder = rest.map(|rest| format!("%USERPROFILE%{}", rest.replace('/', "\\"))).unwrap_or(short);
            format!("cmd /c \"set CLAUDE_CONFIG_DIR={folder}&& {LOGIN}\"")
        }
        _ if folder == usual => format!("env -u CLAUDE_CONFIG_DIR {LOGIN}"),
        _ => {
            // Nobody writes out what "~" stands for in quotes.
            let folder = if is_plain(&short) { short } else { folder.display().to_string() };
            format!("CLAUDE_CONFIG_DIR={} {LOGIN}", in_one_piece(system, &folder))
        }
    }
}

/// Whether every terminal takes this for a single word, and for nothing but that.
fn is_plain(word: &str) -> bool {
    word.chars().all(|letter| letter.is_alphanumeric() || "~/._-+@:".contains(letter))
}

/// A word the way it has to be typed in a terminal.
fn in_one_piece(system: System, word: &str) -> String {
    match system {
        _ if is_plain(word) => word.to_owned(),
        System::Windows => format!("\"{word}\""),
        _ => format!("'{}'", word.replace('\'', r"'\''")),
    }
}

impl Found {
    fn is_signed_out(&self) -> bool {
        self.status.logged_in == Some(false)
    }

    /// Whether both are surely the same account.
    fn is_same(&self, other: &Self) -> bool {
        let who = |one: &Self| Some((one.status.email.clone()?, one.status.org_id.clone()?));
        who(self).is_some_and(|me| who(other) == Some(me))
    }
}

impl Accounts {
    /// Why nobody can translate with any of them, or "" if somebody can.
    pub fn problem(&self) -> &'static str {
        let problems = self.all.iter().map(|account| account.problem);
        problems.reduce(|one, other| if one.is_empty() { one } else { other }).unwrap_or(NOT_INSTALLED)
    }

    /// Whether nothing is known against the account in this folder.
    pub fn can_use(&self, folder: &Path) -> bool {
        self.all.iter().any(|account| account.folder.as_path() == folder && account.problem.is_empty())
    }

    /// The one that somebody named in a terminal, by its address or by its folder.
    pub fn find(&self, word: &str, home: &Path) -> Result<AccountFolder> {
        ensure!(!self.all.is_empty(), "claude is {NOT_INSTALLED}");
        // The shell may have written out where "~" is.
        let place = short(Path::new(word), home);
        let is_meant = |account: &&Account| account.email.eq_ignore_ascii_case(word) || account.place == place;
        let meant: Vec<_> = self.all.iter().filter(is_meant).collect();
        match meant[..] {
            [account] => Ok(account.folder.clone()),
            [] => match words(&self.all).as_str() {
                "" => bail!("Claude Code is not signed in to {word} here."),
                known => bail!("Claude Code is not signed in to {word} here, only to: {known}"),
            },
            _ => bail!("More than one account has this address. Please say which one: {}", words(meant)),
        }
    }
}

/// What to type for each of them.
fn words<'a>(accounts: impl IntoIterator<Item = &'a Account>) -> String {
    let words = accounts.into_iter().map(|account| account.word.as_str());
    words.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use std::{
        env,
        io::Write,
        process::{Command, Stdio},
    };

    use super::*;
    use crate::{
        pretend::{self, NOBODY, claude, who_is},
        settings::By,
        translate::desk::Desk,
    };

    /// A computer where Claude Code is installed, and somebody is signed in to its usual account.
    fn desk() -> Desk {
        let desk = Desk::new(By::Claude, "");
        claude(desk.home(), &who_is("me@example.org", "Mine"));
        desk
    }

    fn look(desk: &Desk, chosen: &Path) -> Accounts {
        accounts(&desk.commands(), System::Mac, chosen, None)
    }

    /// The names, each with what is wrong with it.
    fn names(accounts: &Accounts) -> Vec<String> {
        let name = |account: &Account| match account.problem {
            "" => account.name.clone(),
            problem => format!("{}: {problem}", account.name),
        };
        accounts.all.iter().map(name).collect()
    }

    const USUAL: &str = "";

    #[test]
    fn finds_everybody_who_is_signed_in() {
        let desk = desk();
        let work = desk.account(".claude-work", &who_is("me@work.example", "Work"));
        let other = desk.account(".config/claude", &who_is("me@other.example", "Other"));
        desk.account(".claude-old", NOBODY);
        fs::create_dir(desk.home().join(".claude-backups")).unwrap();
        let accounts = look(&desk, Path::new(USUAL));
        assert_eq!(names(&accounts), ["me@example.org", "me@work.example", "me@other.example"]);
        let folders: Vec<_> = accounts.all.iter().map(|account| account.folder.as_path()).collect();
        assert_eq!(folders, [Path::new(USUAL), &work, &other]);
        assert!(!desk.read("asked").contains("backups"), "Claude Code would write into it");
    }

    #[test]
    fn a_copy_of_an_account_is_no_other_account() {
        let desk = desk();
        let copy = desk.account(".claude-copy", &who_is("me@example.org", "Mine"));
        assert_eq!(names(&look(&desk, Path::new(USUAL))), ["me@example.org"]);
        let accounts = look(&desk, &copy);
        assert_eq!(names(&accounts), ["me@example.org"]);
        assert_eq!(accounts.all[0].folder.as_path(), copy, "the menu has the one that was chosen");
    }

    #[test]
    fn one_address_can_be_in_two_organizations() {
        let desk = desk();
        desk.account(".claude-work", &who_is("me@example.org", "Work Ltd"));
        let accounts = look(&desk, Path::new(USUAL));
        assert_eq!(names(&accounts), ["me@example.org, Mine", "me@example.org, Work Ltd"]);
        let words: Vec<_> = accounts.all.iter().map(|account| account.word.as_str()).collect();
        assert_eq!(words, ["~/.claude", "~/.claude-work"], "an address would not be enough");
    }

    #[test]
    fn two_organizations_can_even_have_the_same_name() {
        let desk = desk();
        let other = who_is("me@example.org", "Mine").replace(r#""mine""#, r#""other""#);
        let nameless = |who: &str| who.replace(r#""orgName": "Mine""#, r#""orgName": null"#);
        for (mine, other) in [
            (who_is("me@example.org", "Mine"), other.clone()),
            (nameless(&who_is("me@example.org", "Mine")), nameless(&other)),
        ] {
            fs::write(desk.home().join("who.json"), mine).unwrap();
            desk.account(".claude-work", &other);
            let expected = ["me@example.org, ~/.claude", "me@example.org, ~/.claude-work"];
            assert_eq!(names(&look(&desk, Path::new(USUAL))), expected);
        }
    }

    #[test]
    fn what_to_type_stays_in_one_piece() {
        let desk = desk();
        // Without quotes, this would be the account next to it, and a model.
        let odd = desk.account(".claude-work sonnet", &who_is("me@example.org", "Work"));
        desk.account(".claude-work", &who_is("o'me@work.example", "Work"));
        let words = |system| {
            let all = accounts(&desk.commands(), system, Path::new(USUAL), None).all;
            all.into_iter().map(|account| account.word).collect::<Vec<_>>()
        };
        assert_eq!(words(System::Mac), ["~/.claude", r"'o'\''me@work.example'", "'~/.claude-work sonnet'"]);
        assert_eq!(words(System::Windows), ["~/.claude", r#""o'me@work.example""#, r#""~/.claude-work sonnet""#]);
        let found = look(&desk, Path::new(USUAL)).find("~/.claude-work sonnet", desk.home()).unwrap();
        assert_eq!(found.as_path(), odd);
    }

    /// The browser could not be told about it, nor about any other translator.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_folder_whose_name_is_no_text_does_not_count() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let desk = desk();
        let odd = desk.home().join(OsStr::from_bytes(b".claude-\xff"));
        crate::pretend::account(&odd, &who_is("me@work.example", "Work"));
        assert_eq!(names(&look(&desk, Path::new(USUAL))), ["me@example.org"]);
    }

    #[test]
    fn says_so_if_the_one_that_was_chosen_is_signed_out_or_gone() {
        let desk = desk();
        let work = desk.account(".claude-work", NOBODY);
        let expected = ["me@example.org", "~/.claude-work: not signed in"];
        assert_eq!(names(&look(&desk, &work)), expected);
        fs::remove_dir_all(&work).unwrap();
        assert_eq!(names(&look(&desk, &work)), expected);
        assert!(!work.exists(), "nobody has asked for a new one");

        fs::write(desk.home().join("who.json"), NOBODY).unwrap();
        assert_eq!(names(&look(&desk, Path::new(USUAL))), [": not signed in"]);
        desk.account(".claude-work", &who_is("me@work.example", "Work"));
        assert_eq!(names(&look(&desk, &work)), ["me@work.example"]);
    }

    #[test]
    fn knows_the_account_of_whoever_started_it() {
        let desk = desk();
        let elsewhere = desk.account("somewhere/else", &who_is("me@work.example", "Work"));
        let look = |here: &Path| accounts(&desk.commands(), System::Mac, Path::new(USUAL), Some(here));
        assert_eq!(names(&look(&elsewhere)), ["me@example.org", "me@work.example"]);
        assert_eq!(names(&look(&desk.home().join("not there"))), ["me@example.org"]);
        assert_eq!(names(&look(Path::new("else"))), ["me@example.org"], "that depends on where it was started");
    }

    #[test]
    fn a_claude_that_says_nothing_useful_may_still_be_able_to_translate() {
        for script in ["echo 'unknown command'; exit 1", "echo '{\"loggedIn\": true}'", "echo '{\"email\": null}'"] {
            let desk = desk();
            desk.program("claude", script);
            desk.account(".claude-work", "");
            assert_eq!(names(&look(&desk, Path::new(USUAL))), ["", "~/.claude-work"], "{script}");
        }
        let desk = Desk::new(By::Claude, "");
        assert_eq!(look(&desk, Path::new(USUAL)), Accounts::default(), "it is not installed");
    }

    #[test]
    fn says_how_to_sign_in_to_another_one() {
        let desk = desk();
        let sign_in = |system| accounts(&desk.commands(), system, Path::new(USUAL), None).sign_in;
        assert_eq!(sign_in(System::Mac), "CLAUDE_CONFIG_DIR=~/.claude-2 claude auth login");
        // Somebody has begun with this one, and the next one is in use.
        desk.account(".claude-2", NOBODY);
        assert_eq!(sign_in(System::Linux), "CLAUDE_CONFIG_DIR=~/.claude-2 claude auth login");
        desk.account(".claude-2", &who_is("me@work.example", "Work"));
        fs::create_dir(desk.home().join(".claude-3")).unwrap();
        assert_eq!(sign_in(System::Linux), "CLAUDE_CONFIG_DIR=~/.claude-4 claude auth login");
        let windows = r#"cmd /c "set CLAUDE_CONFIG_DIR=%USERPROFILE%\.claude-4&& claude auth login""#;
        assert_eq!(sign_in(System::Windows), windows);
        let nobody = Desk::new(By::Claude, "");
        claude(nobody.home(), NOBODY);
        assert_eq!(look(&nobody, Path::new(USUAL)).sign_in, "claude auth login", "one account needs no other folder");
    }

    #[test]
    fn signs_in_to_the_usual_one_even_where_a_terminal_works_with_another_one() {
        let desk = desk();
        desk.account(".claude-work", &who_is("me@work.example", "Work"));
        fs::write(desk.home().join("who.json"), NOBODY).unwrap();
        let sign_in = |system| accounts(&desk.commands(), system, Path::new(USUAL), None).sign_in;
        assert_eq!(sign_in(System::Mac), "env -u CLAUDE_CONFIG_DIR claude auth login");
        assert_eq!(sign_in(System::Windows), r#"cmd /c "set CLAUDE_CONFIG_DIR=& claude auth login""#);
    }

    #[test]
    fn says_how_to_sign_in_to_the_chosen_one_again() {
        let desk = desk();
        for (folder, unix, windows) in [
            (".claude-work", "~/.claude-work", r"%USERPROFILE%\.claude-work"),
            (".config/claude", "~/.config/claude", r"%USERPROFILE%\.config\claude"),
        ] {
            let folder = desk.account(folder, NOBODY);
            let sign_in = |system| accounts(&desk.commands(), system, &folder, None).sign_in;
            assert_eq!(sign_in(System::Linux), format!("CLAUDE_CONFIG_DIR={unix} claude auth login"));
            let expected = format!("cmd /c \"set CLAUDE_CONFIG_DIR={windows}&& claude auth login\"");
            assert_eq!(sign_in(System::Windows), expected);
        }
        let odd = desk.account("Ann's accounts/work", NOBODY);
        let expected =
            format!("CLAUDE_CONFIG_DIR='{}' claude auth login", odd.display().to_string().replace('\'', r"'\''"));
        assert_eq!(look(&desk, &odd).sign_in, expected);
    }

    /// cmd and PowerShell have different rules for quotes, so there is no way to write it for both.
    #[test]
    fn signs_in_to_a_new_one_if_windows_could_misunderstand_the_name() {
        let desk = desk();
        let sign_in = |folder: &Path| accounts(&desk.commands(), System::Windows, folder, None).sign_in;
        for name in [".claude-Research & Development", ".claude-$project", ".claude-100%"] {
            let expected = r#"cmd /c "set CLAUDE_CONFIG_DIR=%USERPROFILE%\.claude-2&& claude auth login""#;
            assert_eq!(sign_in(&desk.account(name, NOBODY)), expected, "{name}");
        }
        let expected = r#"cmd /c "set CLAUDE_CONFIG_DIR=%USERPROFILE%\.claude-my work&& claude auth login""#;
        assert_eq!(sign_in(&desk.account(".claude-my work", NOBODY)), expected);
    }

    /// Each of them has its own rules. The one here already works with another account.
    #[test]
    fn terminals_do_what_it_says_about_signing_in() {
        let terminals: &[&[&str]] = match System::HERE {
            System::Mac => &[&["zsh"], &["bash"]],
            System::Linux => &[&["sh"], &["bash"]],
            System::Windows => &[&["cmd", "/d"], &["powershell", "-NoProfile", "-Command", "-"]],
        };
        let desk = desk();
        let other = desk.account(".claude-other", &who_is("me@example.net", "Other"));
        let odd = desk.account(".claude-my work", NOBODY);
        let path = env::join_paths(pretend::path(desk.home())).unwrap();
        let signs_in_to = |terminal: &[&str], chosen: &Path| {
            let line = accounts(&desk.commands(), System::HERE, chosen, None).sign_in;
            fs::remove_file(desk.home().join("asked")).unwrap();
            let mut shell = Command::new(terminal[0])
                .args(&terminal[1..])
                .envs([("HOME", desk.home()), ("USERPROFILE", desk.home()), ("CLAUDE_CONFIG_DIR", &other)])
                .env("PATH", &path)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            writeln!(shell.stdin.take().unwrap(), "{line}").unwrap();
            shell.wait().unwrap();
            desk.read("asked")
        };
        let usual = Path::new(USUAL);
        for terminal in terminals {
            let new = desk.home().join(".claude-2");
            assert_eq!(signs_in_to(terminal, usual), format!("{}: auth\n", new.display()), "{terminal:?}");
            assert_eq!(signs_in_to(terminal, &odd), format!("{}: auth\n", odd.display()), "{terminal:?}");
        }
        fs::write(desk.home().join("who.json"), NOBODY).unwrap();
        for terminal in terminals {
            assert_eq!(signs_in_to(terminal, usual), "usual: auth\n", "{terminal:?}");
        }
    }

    #[test]
    fn finds_the_one_that_somebody_means() {
        let desk = desk();
        let work = desk.account(".claude-work", &who_is("me@work.example", "Work"));
        let accounts = look(&desk, Path::new(USUAL));
        let folder = |word: &str| accounts.find(word, desk.home()).unwrap();
        for word in ["me@work.example", "ME@Work.example", "~/.claude-work", &work.display().to_string()] {
            assert_eq!(folder(word).as_path(), work, "{word}");
        }
        // A shell writes out where "~" is, and adds a slash when it completes a name.
        let usual = format!("{}/", desk.home().join(".claude").display());
        for word in ["me@example.org", "~/.claude", &usual] {
            assert_eq!(folder(word).as_path(), Path::new(USUAL), "{word}");
        }
        let error = accounts.find("you@work.example", desk.home()).unwrap_err().to_string();
        assert_eq!(
            error,
            "Claude Code is not signed in to you@work.example here, only to: me@example.org, me@work.example"
        );
    }

    #[test]
    fn says_so_if_it_does_not_know_any_account() {
        let desk = Desk::new(By::Claude, "");
        let find = || look(&desk, Path::new(USUAL)).find("me@example.org", desk.home()).unwrap_err().to_string();
        assert_eq!(find(), "claude is not installed");
        desk.program("claude", "echo 'unknown command'; exit 1");
        assert_eq!(find(), "Claude Code is not signed in to me@example.org here.");
    }

    #[test]
    fn an_address_that_two_accounts_have_is_not_enough() {
        let desk = desk();
        desk.account(".claude-work", &who_is("me@example.org", "Work"));
        let error = look(&desk, Path::new(USUAL)).find("me@example.org", desk.home()).unwrap_err().to_string();
        assert_eq!(error, "More than one account has this address. Please say which one: ~/.claude, ~/.claude-work");
    }
}
