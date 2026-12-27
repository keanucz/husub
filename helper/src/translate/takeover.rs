//! Who translates when the user's choice cannot.

use std::{
    iter,
    time::{Duration, Instant},
};

use anyhow::Error;

use crate::{
    programs::Programs,
    settings::{By, Choice, Model, Settings},
};

/// How long somebody who could not do it is left alone. A limit that is reached takes longer than this to go away, but
/// much else does not.
const PAUSE: Duration = Duration::from_secs(5 * 60);

/// Whoever may take over from the user's choice, in the order in which they are asked: first the ones that were chosen
/// before, and then the makers' own programs.
pub fn others(settings: &Settings, programs: &Programs) -> Vec<Choice> {
    if settings.only {
        return Vec::new();
    }
    let makers = By::MAKERS.map(|(by, _)| Choice::new(by, Model::default()));
    let is_missing =
        |other: &Choice| By::MAKERS.iter().any(|&(by, program)| by == other.by && programs.find(program).is_none());
    // Words that should stay at home may only go to somebody else who surely is there.
    let stays = settings.translator.is_own();
    let mut others: Vec<Choice> = Vec::new();
    for other in settings.earlier.iter().cloned().chain(makers) {
        let is_known = iter::once(&settings.translator).chain(&others).any(|known| known.by == other.by);
        if !is_known && !is_missing(&other) && (!stays || settings.is_at_home(&other)) {
            others.push(other);
        }
    }
    others
}

/// Who could not do it a moment ago, and why.
pub struct Failures {
    all: Vec<Failure>,
    /// How often the user had chosen by then.
    choices: u64,
    pub(super) pause: Duration,
}

struct Failure {
    by: By,
    when: Instant,
    reason: String,
}

impl Failures {
    pub fn new() -> Self {
        Self { all: Vec::new(), choices: 0, pause: PAUSE }
    }

    /// Forgets what was a while ago. If the user has chosen again, they may have mended it, so that everybody gets a new
    /// chance.
    pub fn forget(&mut self, choices: u64) {
        let is_new = choices != self.choices;
        self.choices = choices;
        self.all.retain(|failure| !is_new && failure.when.elapsed() < self.pause);
    }

    pub fn add(&mut self, by: By, error: &Error) {
        self.remove(by);
        self.all.push(Failure { by, when: Instant::now(), reason: error.to_string() });
    }

    pub fn remove(&mut self, by: By) {
        self.all.retain(|failure| failure.by != by);
    }

    pub fn reason(&self, by: By) -> Option<&str> {
        self.all.iter().find(|failure| failure.by == by).map(|failure| failure.reason.as_str())
    }
}
