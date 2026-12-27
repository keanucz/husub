//! What the user has chosen, in one small file in husub's folder. The popup and the command line both write it, and it
//! is read again for every piece of a video, so a change counts at once.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    iter,
    net::{IpAddr, Ipv6Addr},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::log::note;

/// Far more than any real name, but short enough for a menu.
const LONGEST_MODEL: usize = 200;
/// How the names of computers end that nobody outside of the own network can reach.
const OWN_NETWORK: [&str; 5] = [".localhost", ".local", ".lan", ".home.arpa", ".internal"];

/// Who turns the lines into English.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum By {
    /// The first three are the makers' own command line programs, signed in to the user's own subscription.
    #[default]
    Claude,
    Codex,
    Antigravity,
    /// Models on this computer.
    Ollama,
    /// Any other server that speaks the same language as OpenAI's.
    Server,
}

impl By {
    /// The makers' own programs, with the names of their commands.
    pub const MAKERS: [(Self, &str); 3] =
        [(Self::Claude, "claude"), (Self::Codex, "codex"), (Self::Antigravity, "agy")];

    /// What people know it by.
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::Ollama => "Ollama",
            Self::Server => "The server",
        }
    }

    /// What to type for it on the command line. `server` is the address of the user's own server, if there is one.
    pub fn word(self, server: Option<&Address>) -> &str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
            Self::Ollama => "ollama",
            Self::Server => server.map_or("server", Address::as_str),
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        let all = [Self::Claude, Self::Codex, Self::Antigravity, Self::Ollama];
        all.into_iter().find(|by| by.word(None) == word)
    }
}

/// The name of a language model, or "" for the one husub would choose. It ends up in commands, so it cannot look like an
/// option.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Model(String);

/// The folder where Claude Code keeps one of the user's accounts, or "" for its usual one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "PathBuf", into = "PathBuf")]
pub struct AccountFolder(PathBuf);

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Choice {
    pub by: By,
    #[serde(default)]
    pub model: Model,
    /// Only Claude can have several. None if nobody has said which one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountFolder>,
}

/// The start of a server's addresses, such as "http://127.0.0.1:1234/v1".
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Address(String);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Server {
    pub address: Address,
    /// Most servers at home do not want one.
    #[serde(default)]
    pub key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Settings {
    pub translator: Choice,
    /// Whoever translated before, the last one first and each of them once. They can take over.
    #[serde(default)]
    pub earlier: Vec<Choice>,
    /// Whether nobody may take over.
    #[serde(default)]
    pub only: bool,
    /// Kept when something else translates, so that it is still there to go back to.
    #[serde(default)]
    pub server: Option<Server>,
    /// How often somebody has chosen. Whoever had to wait for a server sees by this whether there was another choice
    /// meanwhile.
    #[serde(default)]
    pub choices: u64,
    /// Where programs were that only a terminal knew about.
    #[serde(default)]
    pub folders: Vec<PathBuf>,
}

impl Settings {
    /// What the user has chosen, or what counts as long as they have not chosen anything.
    pub fn load(file: &Path) -> Result<Self> {
        Ok(Self::read(file)?.unwrap_or_default())
    }

    /// None if there is no file yet. One that makes no sense is an error, because guessing could send the words to a
    /// company that the user has not chosen.
    pub fn read(file: &Path) -> Result<Option<Self>> {
        let text = match fs::read(file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            text => text.with_context(|| format!("{} could not be read", file.display()))?,
        };
        let problem = || format!("{} makes no sense. Choosing a translator again mends it.", file.display());
        serde_json::from_slice(&text).map(Some).with_context(problem)
    }

    /// Changes what is in the file while no other husub can, or one of two changes at the same moment would be lost.
    /// `change` gets the settings as they are by then, or the reason why they cannot be read.
    pub fn change(file: &Path, change: impl FnOnce(Result<Self>) -> Result<Self>) -> Result<()> {
        let problem = || format!("could not save {}", file.display());
        fs::create_dir_all(file.parent().unwrap_or(file)).with_context(problem)?;
        let lock = File::create(file.with_extension("lock")).with_context(problem)?;
        // Not every folder that comes over a network can do this, and two changes at the same moment are rare.
        if let Err(error) = lock.lock() {
            note(format_args!("could not lock the settings: {error}"));
        }
        change(Self::load(file))?.save(file).with_context(problem)
    }

    /// Writes to a second file first, so that a crash never leaves half a file behind.
    fn save(&self, file: &Path) -> io::Result<()> {
        let half = file.with_extension("json.new");
        let text = serde_json::to_vec_pretty(self)?;
        let saved = private(&half).and_then(|mut half| half.write_all(&text)).and_then(|()| fs::rename(&half, file));
        if saved.is_err() {
            fs::remove_file(half).ok();
        }
        saved
    }

    /// The same settings with somebody else to translate. Whoever does not say which account means the one from before,
    /// or the words could go to one that the user keeps for something else.
    pub fn choose(self, translator: Choice) -> Self {
        let everybody = iter::once(self.translator).chain(self.earlier);
        let (before, earlier): (Vec<_>, Vec<_>) = everybody.partition(|other| other.by == translator.by);
        let account = translator.account.or_else(|| before.into_iter().find_map(|choice| choice.account));
        Self { earlier, translator: Choice { account, ..translator }, choices: self.choices + 1, ..self }
    }

    /// Where the account is that this one would translate with, or "" for the usual one.
    pub fn account_of(&self, by: By) -> &Path {
        let mut everybody = iter::once(&self.translator).chain(&self.earlier);
        everybody.find(|choice| choice.by == by).map_or(Path::new(""), Choice::account)
    }

    /// Whether the words surely stay in the user's own network with this translator.
    pub fn is_at_home(&self, translator: &Choice) -> bool {
        let is_near = || self.server.as_ref().is_some_and(|server| server.address.is_near());
        translator.is_own() && (translator.by == By::Ollama || is_near())
    }

    /// The key for a server, or "" if none is known. It never goes to any other server.
    pub fn key_of(&self, address: &Address) -> &str {
        self.server.as_ref().filter(|server| server.address == *address).map_or("", |server| &server.key)
    }
}

/// An empty file that only the user can read, because a server's key can be in it.
fn private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

impl Choice {
    pub fn new(by: By, model: Model) -> Self {
        Self { by, model, account: None }
    }

    /// Whether this is a language model of the user's own, on their computer or on some server. Many have one to keep
    /// what is said to themselves, and nobody can tell from an address whose computer it leads to.
    pub fn is_own(&self) -> bool {
        matches!(self.by, By::Ollama | By::Server) && !self.model.is_elsewhere()
    }

    /// Where the account is, or "" for the usual one.
    pub fn account(&self) -> &Path {
        self.account.as_ref().map_or(Path::new(""), AccountFolder::as_path)
    }

    /// Whether both would have the same one translate.
    pub fn is_like(&self, other: &Self) -> bool {
        (self.by, &self.model, self.account()) == (other.by, &other.model, other.account())
    }
}

impl AccountFolder {
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

impl TryFrom<PathBuf> for AccountFolder {
    type Error = &'static str;

    fn try_from(folder: PathBuf) -> Result<Self, Self::Error> {
        // Anything else would depend on where husub happens to be started.
        let is_sure = folder.as_os_str().is_empty() || folder.is_absolute();
        // Without a slash at the end, or the popup would take it for another one.
        if is_sure { Ok(Self(folder.components().collect())) } else { Err("not the whole path of a folder") }
    }
}

impl From<AccountFolder> for PathBuf {
    fn from(folder: AccountFolder) -> Self {
        folder.0
    }
}

impl Model {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether Ollama would pass the words on to its makers, as it does for "gemma4:cloud" and "gpt-oss:120b-cloud".
    /// This is how it decides that itself, whichever way it is asked.
    fn is_elsewhere(&self) -> bool {
        let version = self.0.rsplit_once(':').map(|(_, version)| version.trim().to_ascii_lowercase());
        version.is_some_and(|version| version == "cloud" || version.ends_with("-cloud") && !version.contains('/'))
    }
}

impl TryFrom<String> for Model {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let text = text.trim();
        let is_name = text.len() <= LONGEST_MODEL && !text.starts_with('-') && !text.contains(char::is_control);
        if is_name { Ok(Self(text.to_owned())) } else { Err("not the name of a model") }
    }
}

impl From<Model> for String {
    fn from(model: Model) -> Self {
        model.0
    }
}

impl Address {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The computer and the port, for instance "127.0.0.1:1234".
    pub fn place(&self) -> &str {
        self.0.split('/').nth(2).unwrap_or_default()
    }

    /// Whether the server is surely on this computer or in the user's own network.
    pub fn is_near(&self) -> bool {
        is_near(&host(self.place()))
    }
}

/// The name or the number of the computer in "Attic:1234" or "[fe80::1%25en0]:1234".
fn host(place: &str) -> String {
    let host = match place.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        Some((number, _)) => number.split('%').next(),
        None => place.split(':').next(),
    };
    let host = host.unwrap_or_default();
    // A dot at the end only says that this is the whole name.
    host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase()
}

/// Whether what we tell this computer stays off the internet.
fn is_near(host: &str) -> bool {
    match host.parse().map(|number: IpAddr| number.to_canonical()) {
        Ok(IpAddr::V4(number)) => {
            let [first, second, ..] = number.octets();
            // Tailscale and others like it give these numbers to people's own computers.
            let is_tunnel = first == 100 && (64..128).contains(&second);
            // 0.0.0.0 is this computer, too.
            let is_here = number.is_loopback() || number.is_unspecified();
            is_here || number.is_private() || number.is_link_local() || is_tunnel
        }
        Ok(IpAddr::V6(number)) => number.is_loopback() || number.is_unique_local() || number.is_unicast_link_local(),
        Err(_) => !host.contains('.') || OWN_NETWORK.iter().any(|end| host.ends_with(end)),
    }
}

/// Whether this looks like a name, but curl can take it for a number: "134744072" and "0x8.8.8.8" are both 8.8.8.8 to it,
/// and "127.1" is this computer.
fn is_odd_number(host: &str) -> bool {
    let end = host.rsplit('.').next().unwrap_or_default();
    let is_hex = end.strip_prefix("0x").is_some_and(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
    (is_hex || end.bytes().all(|byte| byte.is_ascii_digit())) && host.parse::<IpAddr>().is_err()
}

/// An address without what people copy along with it. Doing this again changes nothing, so what is read from the file is
/// what was shown before.
fn start_of(address: &str) -> &str {
    let start = address.trim_end_matches('/');
    let start = ["/chat/completions", "/models"].iter().find_map(|&end| start.strip_suffix(end)).unwrap_or(start);
    if start == address { start } else { start_of(start) }
}

impl TryFrom<String> for Address {
    type Error = &'static str;

    /// Takes what people copy from their server's window, with or without the "http://" and the "/v1". It has to be
    /// plain, because it goes into curl's settings.
    fn try_from(text: String) -> Result<Self, Self::Error> {
        let text = text.trim();
        let is_plain = text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-._~:/[]%+".contains(&byte));
        let (scheme, rest) = text.split_once("://").unwrap_or(("", text));
        let rest = start_of(rest);
        let place = rest.split('/').next().unwrap_or_default();
        let host = host(place);
        // "%2e" would be a dot that nobody sees.
        let is_name = place.starts_with(|first: char| first.is_ascii_alphanumeric()) && !place.contains('%');
        let is_number = place.starts_with('[') && host.parse::<Ipv6Addr>().is_ok();
        let has_place = is_number || is_name && !is_odd_number(&host);
        let scheme = match scheme.to_ascii_lowercase().as_str() {
            "http" => "http",
            "https" => "https",
            // Without encryption, everybody on the way could read the key.
            "" => {
                if is_near(&host) {
                    "http"
                } else {
                    "https"
                }
            }
            _ => return Err("not the address of a server"),
        };
        if !is_plain || !has_place {
            return Err("not the address of a server");
        }
        let path = if rest == place { "/v1" } else { "" };
        Ok(Self(format!("{scheme}://{rest}{path}")))
    }
}

impl From<Address> for String {
    fn from(address: Address) -> Self {
        address.0
    }
}

#[cfg(test)]
mod tests {
    use std::{env, thread};

    use super::*;

    fn address(text: &str) -> Address {
        Address::try_from(text.to_owned()).unwrap()
    }

    fn choice(by: By, model: &str) -> Choice {
        Choice::new(by, Model::try_from(model.to_owned()).unwrap())
    }

    fn with_account(model: &str, folder: &Path) -> Choice {
        Choice { account: Some(folder.to_owned().try_into().unwrap()), ..choice(By::Claude, model) }
    }

    #[test]
    fn claude_translates_until_something_else_is_chosen() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Settings::load(&folder.path().join("settings.json")).unwrap();
        assert_eq!(settings, Settings::default());
        assert_eq!((settings.translator.by, settings.translator.model.as_str()), (By::Claude, ""));
    }

    #[test]
    fn what_was_chosen_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("new/settings.json");
        let server = Server { address: address("http://10.0.0.2:8000/v1"), key: "secret".into() };
        let settings = Settings {
            translator: choice(By::Ollama, "orcarouter/Qwen3.8-27B:q6_K"),
            earlier: vec![choice(By::Codex, "gpt-5.6"), with_account("", &folder.path().join("work"))],
            only: true,
            server: Some(server),
            choices: 3,
            folders: vec![folder.path().into()],
        };
        for _ in 0..2 {
            Settings::change(&file, |_| Ok(settings.clone())).unwrap();
            assert_eq!(Settings::load(&file).unwrap(), settings);
            assert_eq!(files(&folder.path().join("new")), ["settings.json", "settings.lock"]);
        }
    }

    #[test]
    fn remembers_who_was_chosen_before() {
        let mut settings = Settings { only: true, ..Settings::default() };
        for (by, model) in [(By::Codex, "old"), (By::Ollama, "gemma4"), (By::Codex, "new"), (By::Codex, "newer")] {
            settings = settings.choose(choice(by, model));
        }
        assert_eq!(settings.translator, choice(By::Codex, "newer"));
        assert_eq!(settings.earlier, [choice(By::Ollama, "gemma4"), choice(By::Claude, "")], "the last one first");
        assert_eq!((settings.choices, settings.only), (4, true));
    }

    /// The popup looks for this very text in its menu.
    #[test]
    fn a_folder_is_always_written_the_same_way() {
        let plain = env::temp_dir().join("work");
        for odd in ["work/", "work/.", "./work"] {
            let folder = AccountFolder::try_from(env::temp_dir().join(odd)).unwrap();
            assert_eq!(folder.as_path().as_os_str(), plain.as_os_str(), "{odd}");
        }
        assert_eq!(AccountFolder::try_from(PathBuf::new()), Ok(AccountFolder::default()));
        assert!(AccountFolder::try_from(PathBuf::from("work")).is_err());
    }

    #[test]
    fn whoever_only_says_claude_means_the_account_from_before() {
        let folder = tempfile::tempdir().unwrap();
        let [home, work] = ["home", "work"].map(|name| folder.path().join(name));
        let account_after = |choices: &[Choice]| {
            let settings = choices.iter().fold(Settings::default(), |now, choice| now.choose(choice.clone()));
            settings.translator.account().to_owned()
        };
        let (claude, codex) = (choice(By::Claude, ""), choice(By::Codex, ""));
        let at_work = with_account("", &work);
        assert_eq!(account_after(std::slice::from_ref(&claude)), Path::new(""), "the usual one");
        assert_eq!(account_after(&[at_work.clone(), claude.clone()]), work);
        assert_eq!(account_after(&[at_work.clone(), choice(By::Claude, "sonnet")]), work);
        assert_eq!(account_after(&[at_work.clone(), codex.clone(), claude.clone()]), work);
        assert_eq!(account_after(&[at_work.clone(), with_account("", &home), codex.clone(), claude]), home);
        assert_eq!(account_after(&[at_work.clone(), with_account("", Path::new(""))]), Path::new(""));
        assert_eq!(account_after(&[at_work, codex]), Path::new(""), "that is Claude's");
    }

    fn files(folder: &Path) -> Vec<String> {
        let names = fs::read_dir(folder).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    #[test]
    fn changes_at_the_same_moment_are_all_kept() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        thread::scope(|all| {
            for number in 0..20 {
                let add = move |now: Result<Settings>| {
                    let now = now?;
                    Ok(Settings { folders: [now.folders, vec![number.to_string().into()]].concat(), ..now })
                };
                let file = &file;
                all.spawn(move || Settings::change(file, add).unwrap());
            }
        });
        assert_eq!(Settings::load(&file).unwrap().folders.len(), 20);
    }

    #[test]
    fn a_change_that_does_not_work_out_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        fs::write(&file, "{half a file").unwrap();
        let error = Settings::change(&file, |now| now).unwrap_err().to_string();
        assert!(error.contains("makes no sense"), "{error}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "{half a file");

        // Nothing can take the place of a folder.
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        let error = Settings::change(&file, |_| Ok(Settings::default())).unwrap_err().to_string();
        assert!(error.starts_with("could not save"), "{error}");
        assert_eq!(files(folder.path()), ["settings.json", "settings.lock"], "a key could be in what is left behind");
    }

    #[cfg(unix)]
    #[test]
    fn others_on_this_computer_cannot_read_the_key() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        fs::write(&file, r#"{"translator": {"by": "claude"}}"#).unwrap();
        Settings::change(&file, |now| now).unwrap();
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_file_that_makes_no_sense_is_an_error_and_not_a_guess() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        for bad in [
            "{half a file",
            "{}",
            r#"{"server": {"address": "http://localhost:1234"}}"#,
            r#"{"translator": {"by": "somebody newer"}}"#,
            r#"{"translator": {"by": "codex", "model": "--yolo"}}"#,
            r#"{"translator": {"by": "codex"}, "server": {"address": "file:///etc/hosts"}}"#,
            r#"{"translator": {"by": "claude", "account": "work"}}"#,
        ] {
            fs::write(&file, bad).unwrap();
            let error = Settings::load(&file).unwrap_err().to_string();
            assert!(error.contains("settings.json"), "{error}");
        }
        fs::write(&file, r#"{"translator": {"by": "codex"}, "something": "newer"}"#).unwrap();
        assert_eq!(Settings::load(&file).unwrap().translator.by, By::Codex);
        // Something is there, but nobody can tell what is in it.
        fs::remove_file(&file).and_then(|()| fs::create_dir(&file)).unwrap();
        let error = Settings::load(&file).unwrap_err().to_string();
        assert!(error.ends_with("settings.json could not be read"), "{error}");
    }

    #[test]
    fn a_key_stays_with_its_own_server() {
        let server = Server { address: address("http://one/v1"), key: "secret".into() };
        let settings = Settings { server: Some(server), ..Settings::default() };
        assert_eq!(settings.key_of(&address("http://one")), "secret");
        assert_eq!(settings.key_of(&address("http://two")), "");
        assert_eq!(settings.key_of(&address("https://one")), "");
        assert_eq!(Settings::default().key_of(&address("http://one")), "");
    }

    #[test]
    fn the_name_of_a_model_cannot_be_mistaken_for_an_option() {
        for good in ["", "opus", "gemma4:12b-mlx", "hf.co/someone/A model (Q4):latest", "gpt-5.6"] {
            assert_eq!(Model::try_from(good.to_owned()).unwrap().as_str(), good);
        }
        for bad in ["-m", " --yolo", "two\nlines", "\u{7}", &"x".repeat(LONGEST_MODEL + 1)] {
            assert!(Model::try_from(bad.to_owned()).is_err(), "{bad:?}");
        }
        assert_eq!(Model::try_from(" gemma4 \n".to_owned()).unwrap().as_str(), "gemma4", "copied with a bit too much");
    }

    #[test]
    fn an_address_can_be_written_in_many_ways() {
        for (written, meant) in [
            ("localhost:1234", "http://localhost:1234/v1"),
            (" http://127.0.0.1:8080/ ", "http://127.0.0.1:8080/v1"),
            ("http://127.0.0.1:1234/v1/", "http://127.0.0.1:1234/v1"),
            ("http://[::1]:8000", "http://[::1]:8000/v1"),
            ("https://openrouter.ai/api/v1/chat/completions", "https://openrouter.ai/api/v1"),
            ("HTTPS://chat.example.org/api/models", "https://chat.example.org/api"),
            ("http://x/api/models/models/", "http://x/api"),
            ("http://x//models", "http://x/v1"),
            ("http://[fe80::1%25en0]:1234", "http://[fe80::1%25en0]:1234/v1"),
        ] {
            assert_eq!(address(written).as_str(), meant, "{written}");
            assert_eq!(address(meant).as_str(), meant, "what is in the file is what was shown");
        }
        for bad in ["", "http://", "file:///etc/hosts", "ftp://x", "http:///v1", "http://a b", "http://x/?q=1"] {
            assert!(Address::try_from(bad.to_owned()).is_err(), "{bad}");
        }
        for bad in ["http://me:secret@x", "http://x\"\nurl = \"y", "http://x\\y", "http://x/#y", "-x", "a%2eorg"] {
            assert!(Address::try_from(bad.to_owned()).is_err(), "{bad}");
        }
        for bad in ["[attic]:1234", "[]", "[::1%25en0.example.org", "attic..", "[127.1]"] {
            assert!(Address::try_from(bad.to_owned()).is_err(), "{bad}");
        }
    }

    /// The first two are this computer to curl, and the others are 8.8.8.8.
    #[test]
    fn a_number_has_to_be_written_in_the_usual_way() {
        for odd in ["127.1:1234", "http://127.0.0.01", "134744072:8000", "0x08080808", "0X8080808:80", "010.8.8.8"] {
            assert!(Address::try_from(odd.to_owned()).is_err(), "{odd}");
        }
    }

    #[test]
    fn nobody_on_the_way_to_a_server_on_the_internet_can_read_along() {
        for internet in ["api.openai.com/v1", "models.example.org:8443", "8.8.8.8:8000", "[2001:db8::1]:8000"] {
            assert!(address(internet).as_str().starts_with("https://"), "{internet}");
        }
        let names =
            ["localhost:1234", "attic:11434", "Attic.local:1234", "attic.lan", "attic.home.arpa:80", "3dprinter"];
        let numbers = ["127.0.0.1", "192.168.1.20:80", "172.16.0.9", "169.254.1.1", "100.100.1.2:1234", "[fd00::2]:80"];
        for home in names.iter().chain(&numbers) {
            assert!(address(home).as_str().starts_with("http://"), "{home}");
        }
        // Whoever writes it down has decided it.
        assert_eq!(address("http://models.example.org").as_str(), "http://models.example.org/v1");
    }

    #[test]
    fn knows_whose_words_stay_at_home() {
        let with = |place: &str| {
            let server = Server { address: address(place), key: String::new() };
            Settings { server: Some(server), ..Settings::default() }
        };
        let home = with("attic:1234");
        for (by, model, stays) in [
            (By::Claude, "", false),
            (By::Codex, "", false),
            (By::Antigravity, "gemini-4-neon", false),
            (By::Ollama, "gemma4", true),
            (By::Ollama, "someone/thundercloud:12b", true),
            (By::Ollama, "attic:5000/someone/their-cloud", true),
            // Ollama only passes these on to its makers.
            (By::Ollama, "gemma4:cloud", false),
            (By::Ollama, "gpt-oss:120b-Cloud", false),
            (By::Ollama, "gemma4: cloud ", false),
            (By::Server, "gemma4:cloud", false),
            (By::Server, "some-model", true),
        ] {
            let translator = choice(by, model);
            assert_eq!((home.is_at_home(&translator), translator.is_own()), (stays, stays), "{by:?} {model}");
        }
        let server = choice(By::Server, "gemma4");
        assert!(server.is_own(), "nobody can tell from the address of a server whose it is");
        assert!(!with("https://openrouter.ai/api/v1").is_at_home(&server));
        assert!(!Settings::default().is_at_home(&server));
    }

    #[test]
    fn knows_which_addresses_are_surely_in_the_own_network() {
        for near in [
            "localhost:1234",
            "http://127.0.0.1:1",
            "127.1.2.3",
            "http://[::1]:8000/v1",
            "LOCALHOST",
            "localhost.:1234",
            "[::ffff:127.0.0.1]:1234",
            "10.0.0.2:1234",
            // Many servers write this into their window.
            "http://0.0.0.0:8000",
            "[fe80::1%25en0]:1234",
            "attic",
            "https://Attic.LAN.:8443",
        ] {
            assert!(address(near).is_near(), "{near}");
        }
        assert_eq!(address("http://[::1]:8000/api").place(), "[::1]:8000");
        for elsewhere in [
            "https://localhost.example.org",
            "http://127.example.org",
            "[::ffff:8.8.8.8]",
            "[2001:db8::1]",
            "http://[2001:db8::1%251]:1234",
        ] {
            assert!(!address(elsewhere).is_near(), "{elsewhere}");
        }
    }
}
