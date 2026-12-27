//! For the tests of all translators: one with a folder of its own, in which stand-ins can be put.

use std::env;

use super::*;
use crate::{
    pretend,
    settings::{Address, Choice, Model, Server},
    system::{System, under},
};

pub struct Desk {
    home: tempfile::TempDir,
    config: Config,
    pub translator: Translator,
}

impl Desk {
    pub fn new(by: By, model: &str) -> Self {
        Self::with(by, model, "http://127.0.0.1:1")
    }

    pub fn with_ollama(model: &str, address: &str) -> Self {
        Self::with(By::Ollama, model, address)
    }

    fn with(by: By, model: &str, ollama: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        let config = Config::load(System::HERE, |name| match name {
            "HOME" | "USERPROFILE" | "HUSUB_FOLDER" => Some(home.path().into()),
            "HUSUB_PROGRAMS" => Some(env::join_paths(pretend::path(home.path())).unwrap()),
            "HUSUB_OLLAMA" => Some(ollama.into()),
            _ => None,
        })
        .unwrap();
        let translator = Translator::new(&config, &Arc::new(Programs::new(config.everywhere())));
        let desk = Self { home, config, translator };
        desk.choose(by, model);
        desk
    }

    /// As if husub had been started just now.
    pub fn restart(&mut self) {
        self.translator = Translator::new(&self.config, &Arc::new(Programs::new(self.config.everywhere())));
    }

    pub fn chooser(&self) -> Chooser {
        Chooser::new(&self.config, &Arc::new(Programs::new(self.config.everywhere())))
    }

    pub fn home(&self) -> &Path {
        self.home.path()
    }

    pub(super) fn commands(&self) -> Commands {
        Commands::new(&self.config, &Arc::new(Programs::new(self.config.everywhere())))
    }

    pub fn program(&self, name: &str, script: &str) {
        pretend::program(self.home(), name, script);
    }

    /// Makes the folder of another Claude account, and says where it is.
    pub fn account(&self, folder: &str, who: &str) -> PathBuf {
        let folder = under(self.home(), folder);
        pretend::account(&folder, who);
        folder
    }

    /// What a stand-in wrote down.
    pub fn read(&self, name: &str) -> String {
        pretend::read(self.home(), name)
    }

    pub fn choice(&self) -> Choice {
        Settings::load(&self.config.settings()).unwrap().translator
    }

    pub fn choose(&self, by: By, model: &str) {
        let translator = Choice::new(by, Model::try_from(model.to_owned()).unwrap());
        Settings::change(&self.config.settings(), |now| Ok(now?.choose(translator))).unwrap();
    }

    /// Has Claude translate, with the account in this folder.
    pub fn choose_account(&self, folder: &Path) {
        let account = Some(folder.to_owned().try_into().unwrap());
        let translator = Choice { account, ..Choice::default() };
        Settings::change(&self.config.settings(), |now| Ok(now?.choose(translator))).unwrap();
    }

    /// Nobody may take over any more.
    pub fn insist(&self) {
        Settings::change(&self.config.settings(), |now| Ok(Settings { only: true, ..now? })).unwrap();
    }

    pub fn use_server(&self, server: &str, key: &str) {
        let server = Some(Server { address: address(server), key: key.into() });
        Settings::change(&self.config.settings(), |now| Ok(Settings { server, ..now? })).unwrap();
    }

    pub fn translate(&mut self, lines: &[&str]) -> Result<Vec<String>> {
        Ok(self.translate_and_tell(lines)?.lines)
    }

    /// The same, together with what the viewer gets to read about it.
    pub fn translate_and_tell(&mut self, lines: &[&str]) -> Result<Translated> {
        self.translator.translate(&lines.iter().map(|&line| line.to_owned()).collect::<Vec<_>>(), &[], "hu")
    }

    /// Asks with more and more patience, until something comes of it: on a busy computer, it can take seconds until a
    /// stand-in even starts.
    pub fn translate_patiently<T>(&mut self, come_of_it: impl Fn(&Self, Result<Translated>) -> Option<T>) -> T {
        for seconds in [1, 2, 4, 8, 16, 32] {
            self.translator.elsewhere = Duration::from_secs(seconds).into();
            let outcome = self.translate_and_tell(&["Szia"]);
            if let Some(outcome) = come_of_it(self, outcome) {
                return outcome;
            }
        }
        panic!("nothing came of it");
    }

    /// Asks a stand-in that never answers, but writes something into `file`, and gives back the error.
    pub fn translate_in_vain(&mut self, file: &str) -> String {
        self.translate_patiently(|desk, outcome| {
            let error = outcome.unwrap_err().to_string();
            (!desk.read(file).is_empty()).then_some(error)
        })
    }
}

pub fn names(models: &[Model]) -> Vec<&str> {
    models.iter().map(Model::as_str).collect()
}

pub fn address(text: &str) -> Address {
    Address::try_from(text.to_owned()).unwrap()
}
