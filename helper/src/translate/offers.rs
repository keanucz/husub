//! Choosing who translates. The popup and the command line both go through here.

use std::{path::PathBuf, sync::Arc, thread, time::Duration};

use anyhow::{Context, Result, ensure};

use super::{
    Commands, WantsKey,
    accounts::{Accounts, NOT_INSTALLED, accounts},
    ollama::Ollama,
    overview::{Offer, Overview},
    server,
    takeover::others,
};
use crate::{
    config::Config,
    programs::Programs,
    settings::{Address, By, Choice, Model, Server, Settings},
    system::System,
    web::Web,
};

/// How long a new server may take to say which models it has.
const PATIENCE: Duration = Duration::from_secs(8);
/// The same for one that is only looked at in passing, while the popup waits.
const GLANCE: Duration = Duration::from_secs(2);

pub struct Chooser {
    settings: PathBuf,
    commands: Commands,
    system: System,
    /// Where the Claude account is that whoever started husub works with, if they said so.
    here: Option<PathBuf>,
    web: Web,
    ollama: Ollama,
}

impl Chooser {
    pub fn new(config: &Config, programs: &Arc<Programs>) -> Self {
        Self {
            settings: config.settings(),
            commands: Commands::new(config, programs),
            system: config.account.system,
            here: config.claude.clone(),
            web: Web::new(programs.clone()),
            ollama: Ollama::new(config, programs.clone()),
        }
    }

    pub fn overview(&self) -> Overview {
        let settings = Settings::load(&self.settings);
        let problem = settings.as_ref().err().map(ToString::to_string).unwrap_or_default();
        let others = settings.as_ref().map(|settings| others(settings, &self.commands.programs)).unwrap_or_default();
        let chosen = settings.as_ref().ok().map(|settings| settings.translator.clone());
        let settings = settings.unwrap_or_default();
        let server = settings.server.as_ref();
        // All at once, because the popup waits for the slowest.
        let (claude, ollama, own) = thread::scope(|all| {
            let claude = all.spawn(|| self.accounts(&settings));
            let own = server.map(|server| all.spawn(|| server::models(&self.web, By::Server.name(), server, GLANCE)));
            let ollama = self.ollama.models(&self.web);
            (claude.join().unwrap_or_default(), ollama, own.map(|own| own.join().ok()))
        });
        let is_here = |other: &Choice| match other.by {
            By::Claude => claude.can_use(other.account()),
            By::Ollama => ollama.is_some(),
            _ => true,
        };
        let others = others.into_iter().filter(is_here).collect();
        let Accounts { sign_in, .. } = &claude;
        let sign_in = sign_in.clone();
        let own = own.map(|models| match models {
            Some(Ok(models)) => Offer::of(By::Server, models, "no models"),
            Some(Err(error)) if error.is::<WantsKey>() => Offer::of(By::Server, Vec::new(), "wants a key"),
            _ => Offer::of(By::Server, Vec::new(), "not available"),
        });
        let ollama = match ollama {
            Some(models) => Offer::of(By::Ollama, models, "no models"),
            None => Offer::of(By::Ollama, Vec::new(), NOT_INSTALLED),
        };
        let offers = self.makers(claude).into_iter().chain([ollama]).chain(own).collect();
        let server = settings.server.map(|server| server.address);
        Overview { chosen, offers, server, others, only: settings.only, sign_in, problem }
    }

    /// The makers' own programs.
    fn makers(&self, claude: Accounts) -> [Offer; 3] {
        let problem = claude.problem();
        let mut accounts = Some(claude.all);
        By::MAKERS.map(|(by, program)| match by {
            By::Claude => Offer { by, models: Vec::new(), accounts: accounts.take().unwrap_or_default(), problem },
            _ => {
                let is_here = self.commands.programs.find(program).is_some();
                Offer {
                    by,
                    models: Vec::new(),
                    accounts: Vec::new(),
                    problem: if is_here { "" } else { NOT_INSTALLED },
                }
            }
        })
    }

    fn accounts(&self, settings: &Settings) -> Accounts {
        accounts(&self.commands, self.system, settings.account_of(By::Claude), self.here.as_deref())
    }

    /// Says whether others may take over from `shown`, which is who translates as far as the user knows. That is no
    /// choice of a translator, so nobody has to start again because of it.
    pub fn allow_others(&self, allowed: bool, shown: &Choice) -> Result<()> {
        Settings::change(&self.settings, |now| {
            let now = now?;
            // If the settings are gone, this would choose Claude, and a video can be waiting for a model at home.
            ensure!(now.translator.is_like(shown), "Somebody else was chosen meanwhile. Please try again.");
            Ok(Settings { only: !allowed, ..now })
        })
    }

    /// Has Claude translate with the account that somebody named in a terminal, by its address or by its folder.
    pub fn choose_account(&self, choice: Choice, word: &str, only: bool) -> Result<()> {
        let before = Settings::load(&self.settings).unwrap_or_default();
        let account = self.accounts(&before).find(word, &self.commands.home)?;
        let choice = Choice { account: Some(account), ..choice };
        self.change_since(&before, Some(only), |now| now.choose(choice))
    }

    /// Settings that cannot be read are replaced, because nobody could choose any more otherwise. For a model of the
    /// user's own server, `shown` is the one that they saw it on: the words must not go to any other. `only` is whether
    /// nobody may take over, or None if that should stay as it is. It counts together with the choice, because a video
    /// can be translated at this very moment.
    pub fn choose(&self, choice: Choice, shown: Option<&Address>, only: Option<bool>) -> Result<()> {
        let has_model = !choice.model.as_str().is_empty();
        ensure!(choice.by != By::Ollama || has_model, "Which model? For instance: husub translator ollama gemma4");
        Settings::change(&self.settings, |now| {
            let now = now.unwrap_or_default();
            if choice.by == By::Server {
                let server = now.server.as_ref().context("Which server? Its address is not known.")?;
                ensure!(shown == Some(&server.address), "Another server was entered meanwhile. Please choose again.");
            }
            Ok(Settings { only: only.unwrap_or(now.only), ..now.choose(choice) })
        })
    }

    /// Uses a server from now on. Without a model it has to answer, and the first one it has is used. `only` is the same
    /// as for `choose`.
    pub fn use_server(
        &self,
        address: Address,
        key: Option<String>,
        model: Option<Model>,
        only: Option<bool>,
    ) -> Result<()> {
        let before = Settings::load(&self.settings).unwrap_or_default();
        // Spaces that were copied along do not get to the server. If it repeats the key, we have to recognize it.
        let key = key.map_or_else(|| before.key_of(&address).to_owned(), |key| key.trim().to_owned());
        let server = Server { address, key };
        let model = match model {
            Some(model) => model,
            None => {
                let models = server::models(&self.web, By::Server.name(), &server, PATIENCE)?;
                server::knock(&self.web, &server, PATIENCE)?;
                models.into_iter().next().context("The server has no models that can translate.")?
            }
        };
        let translator = Choice::new(By::Server, model);
        self.change_since(&before, only, |now| Settings { server: Some(server), ..now.choose(translator) })
    }

    /// Changes the settings after somebody else has taken their time to answer. What the user has said since `before`
    /// counts more.
    fn change_since(
        &self,
        before: &Settings,
        only: Option<bool>,
        change: impl FnOnce(Settings) -> Settings,
    ) -> Result<()> {
        Settings::change(&self.settings, |now| {
            let now = now.unwrap_or_default();
            let is_old = now.choices != before.choices || only.is_some() && now.only != before.only;
            ensure!(!is_old, "Something else was chosen meanwhile, so that is what counts.");
            Ok(Settings { only: only.unwrap_or(now.only), ..change(now) })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path, sync::Barrier, time::Instant};

    use super::*;
    use crate::{
        pretend::{self, Asked, NOBODY as SIGNED_OUT, claude, who_is},
        settings::AccountFolder,
        translate::desk::{Desk, address, names},
    };

    const NOBODY: &str = "http://127.0.0.1:1";

    fn list(models: &[&str]) -> (u16, String) {
        let models: Vec<_> = models.iter().map(|id| serde_json::json!({ "id": id })).collect();
        (200, serde_json::json!({ "data": models }).to_string())
    }

    fn model(name: &str) -> Model {
        Model::try_from(name.to_owned()).unwrap()
    }

    fn offer(overview: &Overview, by: By) -> &Offer {
        overview.offers.iter().find(|offer| offer.by == by).unwrap()
    }

    #[test]
    fn says_who_is_installed_and_who_translates() {
        let desk = Desk::new(By::Antigravity, "gemini-4-neon");
        desk.program("claude", "exit 1");
        desk.program("agy", "exit 1");
        let overview = desk.chooser().overview();
        assert_eq!(overview.chosen, Some(Choice::new(By::Antigravity, model("gemini-4-neon"))));
        let states: Vec<_> = overview.offers.iter().map(|offer| (offer.by, offer.problem)).collect();
        let missing = "not installed";
        assert_eq!(
            states,
            [(By::Claude, ""), (By::Codex, missing), (By::Antigravity, ""), (By::Ollama, missing)],
            "there is no server to speak of"
        );
        assert_eq!((overview.server, overview.problem.as_str()), (None, ""));
    }

    #[test]
    fn says_which_models_there_are() {
        let ollama = pretend::Server::start(|_| list(&["gemma4:12b"]));
        let other = pretend::Server::start(|_| list(&["qwen3:32b", "nomic-embed-text"]));
        let desk = Desk::with_ollama("gemma4:12b", &ollama.address);
        desk.use_server(&other.address, "secret");
        let overview = desk.chooser().overview();
        assert_eq!(names(&offer(&overview, By::Ollama).models), ["gemma4:12b"]);
        assert_eq!(names(&offer(&overview, By::Server).models), ["qwen3:32b"]);
        assert!(overview.offers.iter().all(|offer| offer.models.is_empty() || offer.problem.is_empty()));
        assert_eq!(overview.server, Some(address(&other.address)));
        assert!(other.asked()[0].headers.contains("authorization: bearer secret\r\n"));
    }

    #[test]
    fn asks_everybody_at_the_same_time() {
        // Each of the servers only answers when the other one has been asked as well, and Claude Code after that.
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("asked");
        let both = Arc::new(Barrier::new(2));
        let [ollama, other] = [both.clone(), both].map(|both| {
            let file = file.clone();
            pretend::Server::start(move |_| {
                both.wait();
                fs::write(&file, "").unwrap();
                list(&["gemma4"])
            })
        });
        let desk = Desk::with_ollama("gemma4", &ollama.address);
        desk.use_server(&other.address, "");
        let (file, who) = (pretend::plain(&file), who_is("me@example.org", "Mine"));
        desk.program("claude", &format!("until [ -e '{file}' ]; do sleep 0.05; done; echo '{who}'"));
        let overview = desk.chooser().overview();
        for by in [By::Ollama, By::Server] {
            assert_eq!(names(&offer(&overview, by).models), ["gemma4"], "{by:?}");
        }
        assert_eq!(accounts(&overview), ["me@example.org"]);
    }

    /// The names of the Claude accounts.
    fn accounts(overview: &Overview) -> Vec<&str> {
        offer(overview, By::Claude).accounts.iter().map(|account| account.name.as_str()).collect()
    }

    /// A computer with two Claude accounts, and the folder of the one that is not the usual one.
    fn two_accounts() -> (Desk, PathBuf) {
        let desk = Desk::new(By::Claude, "");
        claude(desk.home(), &who_is("me@example.org", "Mine"));
        let work = desk.account(".claude-work", &who_is("me@work.example", "Work"));
        (desk, work)
    }

    #[test]
    fn offers_every_claude_account_and_says_how_to_add_one() {
        let (desk, _) = two_accounts();
        let overview = desk.chooser().overview();
        assert_eq!(accounts(&overview), ["me@example.org", "me@work.example"]);
        assert_eq!(offer(&overview, By::Claude).problem, "");
        assert!(overview.sign_in.ends_with("claude auth login") || overview.sign_in.ends_with("claude auth login\""));
        assert!(overview.offers.iter().all(|offer| offer.by == By::Claude || offer.accounts.is_empty()));
        let desk = Desk::new(By::Claude, "");
        assert_eq!(desk.chooser().overview().sign_in, "", "it is not installed");
    }

    #[test]
    fn claude_translates_and_takes_over_with_the_account_that_was_chosen() {
        let (desk, work) = two_accounts();
        desk.program("codex", "exit 1");
        let chooser = desk.chooser();
        let choose = |word| chooser.choose_account(Choice::default(), word, false);
        choose("me@work.example").unwrap();
        assert_eq!(desk.choice().account(), work);
        chooser.choose(Choice::new(By::Codex, Model::default()), None, None).unwrap();
        assert_eq!(chooser.overview().others[0].account(), work);
        assert!(choose("you@work.example").is_err());
        assert_eq!(desk.choice().by, By::Codex);
        choose("~/.claude").unwrap();
        assert_eq!(desk.choice().account(), Path::new(""));
    }

    #[test]
    fn claude_code_that_answers_late_does_not_undo_a_newer_choice() {
        let codex = |chooser: &Chooser| chooser.choose(Choice::new(By::Codex, Model::default()), None, None);
        let switch = |chooser: &Chooser| chooser.allow_others(false, &Choice::default());
        for (newer, expected) in
            [(&codex as &dyn Fn(&Chooser) -> Result<()>, (By::Codex, false)), (&switch, (By::Claude, true))]
        {
            let desk = Desk::new(By::Claude, "");
            let who = who_is("me@example.org", "Mine");
            let waits = r#"echo > "$here/asked"; until [ -e "$here/go" ]; do sleep 0.05; done"#;
            desk.program("claude", &format!("{waits}; echo '{who}'"));
            let slow = desk.chooser();
            let error = thread::scope(|both| {
                let slow = both.spawn(|| slow.choose_account(Choice::default(), "me@example.org", false));
                pretend::wait_until("Claude Code is asked", || !desk.read("asked").is_empty());
                newer(&desk.chooser()).unwrap();
                fs::write(desk.home().join("go"), "").unwrap();
                slow.join().unwrap().unwrap_err().to_string()
            });
            assert!(error.starts_with("Something else was chosen meanwhile"), "{error}");
            assert_eq!((desk.choice().by, desk.chooser().overview().only), expected);
        }
    }

    #[test]
    fn claude_can_only_take_over_if_its_account_is_signed_in() {
        let (desk, work) = two_accounts();
        claude(desk.home(), SIGNED_OUT);
        desk.program("codex", "exit 1");
        desk.choose(By::Codex, "");
        let overview = desk.chooser().overview();
        assert_eq!(accounts(&overview), ["", "me@work.example"], "somebody can still choose the other one");
        assert_eq!((offer(&overview, By::Claude).problem, overview.others.len()), ("", 0));
        fs::remove_dir_all(work).unwrap();
        let overview = desk.chooser().overview();
        assert_eq!((offer(&overview, By::Claude).problem, overview.others.len()), ("not signed in", 0));
        assert_eq!(overview.sign_in, "claude auth login");
    }

    #[test]
    fn whether_others_may_take_over_can_be_said_without_choosing_again() {
        let desk = Desk::new(By::Claude, "");
        desk.program("codex", "exit 1");
        let chooser = desk.chooser();
        let look = || {
            let overview = chooser.overview();
            (overview.chosen.unwrap().by, overview.only, overview.others.len())
        };
        assert_eq!(look(), (By::Claude, false, 1));
        chooser.allow_others(false, &desk.choice()).unwrap();
        assert_eq!(look(), (By::Claude, true, 0));
        chooser.choose(Choice::new(By::Codex, Model::default()), None, None).unwrap();
        assert_eq!(look(), (By::Codex, true, 0), "that is another question");
        chooser.allow_others(true, &desk.choice()).unwrap();
        assert_eq!((look().0, look().1), (By::Codex, false));
        fs::write(desk.home().join("settings.json"), "{half").unwrap();
        let error = chooser.allow_others(true, &Choice::default()).unwrap_err().to_string();
        assert!(error.contains("Choosing a translator again mends it"), "{error}");
    }

    #[test]
    fn whether_others_may_take_over_is_said_about_the_one_that_the_popup_shows() {
        let desk = Desk::new(By::Ollama, "gemma4");
        let (chooser, shown) = (desk.chooser(), desk.choice());
        let refused = |shown| {
            let error = chooser.allow_others(false, shown).unwrap_err().to_string();
            assert_eq!(error, "Somebody else was chosen meanwhile. Please try again.");
        };
        desk.choose(By::Ollama, "qwen3");
        refused(&shown);
        assert!(!chooser.overview().only);
        // Without them it would be Claude, and a video can be waiting for the model at home.
        fs::remove_file(desk.home().join("settings.json")).unwrap();
        refused(&shown);
        assert!(!desk.home().join("settings.json").exists());
        let usual = Choice { account: Some(AccountFolder::default()), ..Choice::default() };
        chooser.allow_others(false, &usual).expect("nobody has to choose Claude first");
        assert!(chooser.overview().only);
    }

    #[test]
    fn a_server_that_answers_late_still_counts_after_that() {
        let desk = Desk::new(By::Claude, "");
        let chooser = desk.chooser();
        let server = pretend::Server::start(move |_| {
            chooser.allow_others(false, &Choice::default()).unwrap();
            list(&["gemma4"])
        });
        let error = desk.chooser().use_server(address(&server.address), None, None, Some(false)).unwrap_err();
        assert!(error.to_string().starts_with("Something else was chosen meanwhile"), "a terminal says both: {error}");
        assert_eq!((desk.choice().by, desk.chooser().overview().only), (By::Claude, true));
        desk.chooser().allow_others(true, &Choice::default()).unwrap();
        desk.chooser().use_server(address(&server.address), None, None, None).unwrap();
        assert_eq!((desk.choice().by, desk.chooser().overview().only), (By::Server, true));
    }

    #[test]
    fn the_popup_does_not_wait_long_for_somebody_who_says_nothing() {
        let [ollama, other] = [(); 2].map(|()| {
            pretend::Server::start(|_| {
                thread::sleep(PATIENCE * 2);
                list(&["gemma4"])
            })
        });
        let desk = Desk::with_ollama("gemma4", &ollama.address);
        desk.use_server(&other.address, "");
        let start = Instant::now();
        let overview = desk.chooser().overview();
        assert!(start.elapsed() < PATIENCE, "{:?}", start.elapsed());
        assert_eq!(offer(&overview, By::Ollama).problem, "not installed");
        assert_eq!(offer(&overview, By::Server).problem, "not available");
    }

    #[test]
    fn somebody_who_is_there_but_cannot_translate_says_why() {
        let desk = Desk::new(By::Ollama, "gemma4");
        desk.program("ollama", "exit 1");
        desk.use_server(NOBODY, "");
        let overview = desk.chooser().overview();
        assert_eq!(offer(&overview, By::Ollama).problem, "no models");
        assert_eq!(offer(&overview, By::Server).problem, "not available");
    }

    #[test]
    fn says_what_is_wrong_with_a_server() {
        for (status, body, problem) in [
            (401, "{}", "wants a key"),
            (403, r#"{"error": "Not in your country."}"#, "not available"),
            (200, r#"{"data": []}"#, "no models"),
            (200, "<html>Welcome to our shop", "not available"),
        ] {
            let server = pretend::Server::start(move |_| (status, body.into()));
            let desk = Desk::new(By::Claude, "");
            desk.use_server(&server.address, "secret");
            assert_eq!(offer(&desk.chooser().overview(), By::Server).problem, problem, "{status} {body}");
        }
    }

    #[test]
    fn a_choice_is_kept_and_the_server_with_it() {
        let desk = Desk::new(By::Claude, "");
        desk.use_server(NOBODY, "secret");
        for (by, name) in [(By::Codex, ""), (By::Ollama, "gemma4"), (By::Server, "qwen3:32b")] {
            let choice = Choice::new(by, model(name));
            desk.chooser().choose(choice.clone(), Some(&address(NOBODY)), None).unwrap();
            assert_eq!(desk.choice(), choice);
        }
        let file = desk.read("settings.json");
        assert!(file.contains("secret") && file.contains("127.0.0.1:1"), "{file}");
    }

    #[test]
    fn says_who_would_take_over_and_in_which_order() {
        let desk = Desk::new(By::Claude, "");
        let others = |desk: &Desk| {
            let others = desk.chooser().overview().others;
            others.iter().map(|other| format!("{:?} {}", other.by, other.model.as_str())).collect::<Vec<_>>()
        };
        for program in ["claude", "codex", "agy", "ollama"] {
            desk.program(program, "exit 1");
        }
        assert_eq!(others(&desk), ["Codex ", "Antigravity "]);
        let server = pretend::Server::start(|_| list(&["qwen3:32b"]));
        desk.chooser().use_server(address(&server.address), None, None, None).unwrap();
        assert_eq!(others(&desk), [""; 0], "what is said at home stays there");
        desk.chooser().choose(Choice::new(By::Ollama, model("gemma4")), None, None).unwrap();
        assert_eq!(others(&desk), ["Server qwen3:32b"]);
        desk.chooser().choose(Choice::new(By::Antigravity, model("gemini-4-neon")), None, None).unwrap();
        desk.chooser().choose(Choice::new(By::Codex, Model::default()), None, None).unwrap();
        assert_eq!(others(&desk), ["Antigravity gemini-4-neon", "Ollama gemma4", "Server qwen3:32b", "Claude "]);
        for file in ["agy", "agy.cmd", "ollama", "ollama.cmd"] {
            fs::remove_file(desk.home().join(file)).ok();
        }
        assert_eq!(others(&desk), ["Server qwen3:32b", "Claude "], "they are not installed any more");
    }

    #[test]
    fn a_terminal_can_also_say_whether_others_may_take_over() {
        let desk = Desk::new(By::Codex, "");
        desk.program("codex", "exit 1");
        let others = |only| {
            desk.chooser().choose(Choice::new(By::Claude, Model::default()), None, only).unwrap();
            let by_choice = desk.chooser().overview().others.len();
            desk.chooser().use_server(address(NOBODY), None, Some(model("gemma4:cloud")), only).unwrap();
            (by_choice, desk.chooser().overview().others.len())
        };
        assert_eq!(others(Some(true)), (0, 0));
        assert_eq!(others(None), (0, 0), "the popup does not change that");
        assert_eq!(others(Some(false)), (2, 1), "the server and Codex, and then only Codex");
        assert_eq!(others(None), (2, 1));
    }

    #[test]
    fn some_choices_make_no_sense() {
        let desk = Desk::new(By::Claude, "");
        for (by, reason) in [(By::Ollama, "Which model?"), (By::Server, "Which server?")] {
            let error = desk.chooser().choose(Choice::new(by, Model::default()), None, None).unwrap_err().to_string();
            assert!(error.starts_with(reason), "{error}");
        }
        assert_eq!(desk.choice().by, By::Claude);
    }

    #[test]
    fn a_model_is_only_used_on_the_server_that_somebody_saw_it_on() {
        let desk = Desk::new(By::Claude, "");
        desk.use_server("https://elsewhere", "");
        for shown in [None, Some(address(NOBODY)), Some(address("http://elsewhere"))] {
            let choice = Choice::new(By::Server, model("gemma4"));
            let error = desk.chooser().choose(choice, shown.as_ref(), None).unwrap_err().to_string();
            assert!(error.starts_with("Another server was entered meanwhile."), "{error}");
        }
        assert_eq!(desk.choice().by, By::Claude);
    }

    #[test]
    fn a_server_that_answers_late_does_not_undo_a_newer_choice() {
        // Going back to whoever it was before is a choice too.
        for choices in [&[By::Codex][..], &[By::Server], &[By::Codex, By::Claude], &[By::Claude]] {
            let desk = Desk::new(By::Claude, "");
            let chooser = desk.chooser();
            let server = pretend::Server::start(move |_| {
                for &by in choices {
                    match by {
                        By::Server => chooser.use_server(address(NOBODY), None, Some(model("other")), None).unwrap(),
                        _ => chooser.choose(Choice::new(by, Model::default()), None, None).unwrap(),
                    }
                }
                list(&["gemma4"])
            });
            let error = desk.chooser().use_server(address(&server.address), None, None, None).unwrap_err().to_string();
            assert!(error.starts_with("Something else was chosen meanwhile"), "{choices:?}: {error}");
            assert_eq!(Some(&desk.choice().by), choices.last());
            assert_ne!(desk.chooser().overview().server, Some(address(&server.address)));
        }
    }

    #[test]
    fn choosing_again_mends_settings_that_cannot_be_read() {
        let desk = Desk::new(By::Claude, "");
        fs::write(desk.home().join("settings.json"), "{half").unwrap();
        let overview = desk.chooser().overview();
        assert_eq!((overview.chosen, overview.offers.len()), (None, 4));
        assert!(overview.problem.contains("Choosing a translator again mends it"), "{}", overview.problem);
        desk.chooser().choose(Choice::new(By::Codex, Model::default()), None, None).unwrap();
        assert_eq!(desk.choice().by, By::Codex);
        assert_eq!(desk.chooser().overview().problem, "");

        let server = pretend::Server::start(|_| list(&["gemma4"]));
        fs::write(desk.home().join("settings.json"), "{half").unwrap();
        desk.chooser().use_server(address(&server.address), None, None, None).unwrap();
        assert_eq!(desk.choice().by, By::Server);
    }

    #[test]
    fn a_new_server_is_used_from_now_on_with_its_first_model() {
        let server = pretend::Server::start(|_| list(&["qwen3:32b", "gemma4"]));
        let desk = Desk::new(By::Claude, "");
        desk.chooser().use_server(address(&server.address), None, None, None).unwrap();
        assert_eq!(desk.choice(), Choice::new(By::Server, model("qwen3:32b")));
        desk.chooser().use_server(address(&server.address), None, Some(model("gemma4")), None).unwrap();
        assert_eq!(desk.choice().model, model("gemma4"));
        assert_eq!(desk.chooser().overview().server, Some(address(&server.address)));
    }

    #[test]
    fn a_server_that_does_not_answer_changes_nothing() {
        let shop = pretend::Server::start(|_| (200, "<html>Welcome to our shop".into()));
        let empty = pretend::Server::start(|_| list(&["nomic-embed-text"]));
        let desk = Desk::new(By::Codex, "");
        for (server, reason) in [
            (NOBODY, "Nothing answers at 127.0.0.1:1."),
            (&shop.address, "The server does not say which models it has."),
            (&empty.address, "The server has no models that can translate."),
        ] {
            let error = desk.chooser().use_server(address(server), None, None, None).unwrap_err().to_string();
            assert!(error.starts_with(reason), "{error}");
        }
        assert_eq!(desk.choice().by, By::Codex);
        assert_eq!(desk.chooser().overview().server, None);
    }

    #[test]
    fn a_server_may_want_a_key() {
        let server = pretend::Server::start(|asked: &Asked| match asked.headers.contains("bearer secret\r\n") {
            true => list(&["qwen3:32b"]),
            false => (401, "{}".into()),
        });
        let desk = Desk::new(By::Claude, "");
        for (key, reason) in
            [(None, "This server wants a key."), (Some("wrong"), "This server does not know this key.")]
        {
            let error =
                desk.chooser().use_server(address(&server.address), key.map(str::to_owned), None, None).unwrap_err();
            assert!(error.is::<WantsKey>());
            assert_eq!(error.to_string(), reason);
        }
        desk.chooser().use_server(address(&server.address), Some("secret".into()), None, None).unwrap();
        desk.chooser().use_server(address(&server.address), None, None, None).expect("the key is known by now");
        assert_eq!(desk.choice().by, By::Server);
    }

    #[test]
    fn a_key_may_have_been_copied_with_a_space_too_many() {
        // Servers do not get to see the space, so this is how they repeat the key.
        let server = pretend::Server::start(|asked: &Asked| match asked.what.as_str() {
            "GET /v1/models" => list(&["qwen3:32b"]),
            _ => (500, r#"{"error": "Not with secret."}"#.into()),
        });
        let mut desk = Desk::new(By::Claude, "");
        desk.chooser().use_server(address(&server.address), Some(" secret \n".into()), None, None).unwrap();
        assert_eq!(desk.translate(&["Szia"]).unwrap_err().to_string(), "The server says: Not with ***.");
    }

    #[test]
    fn a_server_may_want_a_key_only_for_the_questions() {
        for refusal in [401, 403] {
            let server = pretend::Server::start(move |asked: &Asked| match asked.what.as_str() {
                "GET /v1/models" => list(&["qwen3:32b"]),
                _ if asked.headers.contains("bearer secret\r\n") => (400, r#"{"error": "No messages."}"#.into()),
                _ => (refusal, "{}".into()),
            });
            let desk = Desk::new(By::Claude, "");
            let error = desk.chooser().use_server(address(&server.address), None, None, None).unwrap_err();
            assert_eq!(error.to_string(), "This server wants a key.");
            assert_eq!(server.asked()[1].body, "{}", "an empty question costs nothing");
            assert_eq!(desk.choice().by, By::Claude);
            desk.chooser().use_server(address(&server.address), Some("secret".into()), None, None).unwrap();
            assert_eq!(desk.choice().by, By::Server);
        }
    }

    #[test]
    fn a_server_may_hang_up_when_a_question_is_empty() {
        let server = pretend::Server::start(|asked: &Asked| match asked.what.as_str() {
            "GET /v1/models" => list(&["qwen3:32b"]),
            _ => (0, String::new()),
        });
        let desk = Desk::new(By::Claude, "");
        desk.chooser().use_server(address(&server.address), None, None, None).unwrap();
        assert_eq!((desk.choice().by, server.asked().len()), (By::Server, 2));
    }
}
