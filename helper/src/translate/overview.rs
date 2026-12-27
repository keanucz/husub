//! Who could translate, for the popup and for people in a terminal.

use std::{fmt, slice};

use serde::Serialize;

use super::accounts::Account;
use crate::settings::{Address, By, Choice, Model};

/// Somebody who could translate.
#[derive(Debug, PartialEq, Serialize)]
pub struct Offer {
    pub by: By,
    /// What there is to choose from. The makers' own programs have none here, because they choose a good one themselves.
    pub models: Vec<Model>,
    /// Only Claude can have several.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<Account>,
    /// Why it cannot translate, in a few words, or "" if it can.
    pub problem: &'static str,
}

/// Who can translate, and who does.
#[derive(Debug, PartialEq, Serialize)]
pub struct Overview {
    /// None if the settings cannot be read.
    pub chosen: Option<Choice>,
    pub offers: Vec<Offer>,
    /// Where the user's own server is, if there is one.
    pub server: Option<Address>,
    /// Who takes over if the chosen one cannot translate, in this order.
    pub others: Vec<Choice>,
    /// Whether nobody may take over.
    pub only: bool,
    /// What to type in a terminal to add a Claude account, or "" without Claude Code.
    pub sign_in: String,
    /// What is wrong with the settings, or "".
    pub problem: String,
}

impl Offer {
    /// `problem` is what is wrong if there are no models.
    pub fn of(by: By, models: Vec<Model>, problem: &'static str) -> Self {
        let problem = if models.is_empty() { problem } else { "" };
        Self { by, models, accounts: Vec::new(), problem }
    }
}

impl Overview {
    /// The lines for one account of somebody who could translate. A star is for the one that translates now, and a number
    /// for the others in the queue.
    fn lines(&self, offer: &Offer, account: &Account) -> Vec<String> {
        let is_meant = |choice: &Choice| {
            choice.by == offer.by && (offer.accounts.is_empty() || choice.account() == account.folder.as_path())
        };
        let queue = self.chosen.iter().chain(&self.others).enumerate();
        let queue: Vec<_> = queue.filter(|(_, choice)| is_meant(choice)).collect();
        let usual = Model::default();
        let models = if offer.models.is_empty() { slice::from_ref(&usual) } else { &offer.models };
        let missing = queue.iter().map(|(_, choice)| &choice.model).filter(|model| !models.contains(model));
        let line = |model: &Model| {
            let mark = match queue.iter().find(|(_, choice)| choice.model == *model) {
                Some((0, _)) => "*".into(),
                Some((place, _)) => (place + 1).to_string(),
                None => " ".into(),
            };
            let has_news = *model == usual && !account.problem.is_empty();
            let news = if has_news { format!("({})", account.problem) } else { String::new() };
            let words = [&mark, offer.by.word(self.server.as_ref()), &account.word, model.as_str(), &news];
            words.into_iter().filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
        };
        models.iter().chain(missing).map(line).collect()
    }
}

impl fmt::Display for Overview {
    /// Every line is what to type after `husub translator`, with a mark in front.
    fn fmt(&self, text: &mut fmt::Formatter) -> fmt::Result {
        for offer in &self.offers {
            let usual = Account { problem: offer.problem, ..Account::default() };
            let accounts = if offer.accounts.is_empty() { slice::from_ref(&usual) } else { &offer.accounts };
            let mut lines = accounts.iter().flat_map(|account| self.lines(offer, account));
            lines.try_for_each(|line| writeln!(text, "{line}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;
    use crate::{settings::AccountFolder, translate::desk::address};

    fn model(name: &str) -> Model {
        Model::try_from(name.to_owned()).unwrap()
    }

    fn choice(by: By, name: &str) -> Choice {
        Choice::new(by, model(name))
    }

    fn offer(by: By, models: &[&str], problem: &'static str) -> Offer {
        Offer { by, models: models.iter().map(|name| model(name)).collect(), accounts: vec![], problem }
    }

    /// What a terminal shows if the first one in the queue translates.
    fn shown(queue: &[Choice], offers: Vec<Offer>) -> String {
        let overview = Overview {
            chosen: queue.first().cloned(),
            offers,
            server: Some(address("http://10.0.0.2:1234")),
            others: queue.iter().skip(1).cloned().collect(),
            only: false,
            sign_in: String::new(),
            problem: String::new(),
        };
        overview.to_string()
    }

    #[test]
    fn the_command_line_shows_what_to_type() {
        let offers = vec![
            offer(By::Claude, &[], ""),
            offer(By::Codex, &[], "not installed"),
            offer(By::Ollama, &["gemma4", "qwen3.8:27b"], ""),
            offer(By::Server, &["big-model"], ""),
        ];
        let queue = [choice(By::Ollama, "qwen3.8:27b"), choice(By::Server, "big-model"), choice(By::Claude, "")];
        let expected = "3 claude
  codex (not installed)
  ollama gemma4
* ollama qwen3.8:27b
2 http://10.0.0.2:1234/v1 big-model
";
        assert_eq!(shown(&queue, offers), expected);
    }

    #[test]
    fn the_command_line_shows_a_choice_that_is_not_on_offer_too() {
        let server = "http://10.0.0.2:1234/v1";
        for (by, name, problem, expected) in [
            (By::Claude, "sonnet", "", "  claude\n* claude sonnet\n".to_owned()),
            (By::Ollama, "gone:7b", "no models", "  ollama (no models)\n* ollama gone:7b\n".to_owned()),
            (By::Server, "some", "not available", format!("  {server} (not available)\n* {server} some\n")),
        ] {
            assert_eq!(shown(&[choice(by, name)], vec![offer(by, &[], problem)]), expected);
        }
        let offers = vec![offer(By::Claude, &[], ""), offer(By::Ollama, &["new"], "")];
        let queue = [Choice::default(), choice(By::Ollama, "old")];
        assert_eq!(shown(&queue, offers), "* claude\n  ollama new\n2 ollama old\n");
    }

    #[test]
    fn the_command_line_has_a_line_for_every_claude_account() {
        let folder = |name: &str| AccountFolder::try_from(env::temp_dir().join(name)).unwrap();
        let account =
            |folder, word: &str, problem| Account { folder, word: word.into(), problem, ..Account::default() };
        let accounts = vec![
            account(AccountFolder::default(), "me@example.org", ""),
            account(folder("work"), "me@work.example", ""),
            account(folder("old"), "~/.claude-old", "not signed in"),
        ];
        let offers =
            || vec![Offer { accounts: accounts.clone(), ..offer(By::Claude, &[], "") }, offer(By::Codex, &[], "")];
        let with = |name: &str, folder| Choice { account: Some(folder), ..choice(By::Claude, name) };
        for (queue, expected) in [
            (
                vec![choice(By::Claude, "")],
                ["* claude me@example.org", "  claude me@work.example", OLD, "  codex"].as_slice(),
            ),
            (
                vec![choice(By::Codex, ""), with("", folder("work"))],
                &["  claude me@example.org", "2 claude me@work.example", OLD, "* codex"],
            ),
            (
                vec![with("sonnet", folder("work"))],
                &[
                    "  claude me@example.org",
                    "  claude me@work.example",
                    "* claude me@work.example sonnet",
                    OLD,
                    "  codex",
                ],
            ),
            (
                vec![with("", folder("old"))],
                &[
                    "  claude me@example.org",
                    "  claude me@work.example",
                    "* claude ~/.claude-old (not signed in)",
                    "  codex",
                ],
            ),
        ] {
            assert_eq!(shown(&queue, offers()).lines().collect::<Vec<_>>(), expected);
        }
    }

    const OLD: &str = "  claude ~/.claude-old (not signed in)";
}
