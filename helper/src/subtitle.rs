//! Subtitles for a whole video at once, without a browser.

use std::{fs, path::Path, sync::Arc};

use anyhow::{Context, Result, ensure};

use crate::{
    config::Config,
    cues::{self, Cue},
    log::{note, say},
    messages::{Request, Status, Update},
    programs::Programs,
    store::Store,
    this_computer::ThisComputer,
    video::VideoId,
    worker::Worker,
};

/// What has come out of making the subtitles of one video so far.
#[derive(Default)]
struct Outcome {
    lines: Vec<Cue>,
    is_failed: bool,
    /// Why it failed, or what is not quite right.
    remark: String,
}

impl Outcome {
    fn take(&mut self, update: Update) {
        match update {
            Update::Lines { lines, .. } => self.lines.extend(lines),
            Update::Progress { status, message, .. } => {
                self.is_failed = status == Status::Failed;
                self.remark = message;
            }
        }
    }
}

/// Makes the subtitles of a whole video, showing how far it is.
pub fn subtitle(config: &Config, programs: &Arc<Programs>, video: VideoId, file: &Path) -> Result<()> {
    let store = Store::new(config.saved());
    let saved = store.load(&video).into_iter().flat_map(|saved| saved.pieces).flat_map(|(_, piece)| piece);
    let mut outcome = Outcome { lines: saved.collect(), ..Outcome::default() };
    let send = |update| {
        if let Update::Progress { done, total, .. } = &update {
            note(format_args!("{done} of {total} pieces"));
        }
        outcome.take(update);
    };
    let mut worker = Worker::new(ThisComputer::new(config, programs), store, send);
    worker.take(Request::Watch { video, position: 0.0 });
    while worker.is_busy() {
        worker.step();
    }
    drop(worker);
    let Outcome { lines, is_failed, remark } = outcome;
    ensure!(!is_failed, remark);
    fs::write(file, cues::to_srt(&lines)).with_context(|| format!("could not write {}", file.display()))?;
    if !remark.is_empty() {
        note(remark);
    }
    say(file.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_lines_and_what_is_not_quite_right() {
        let video = VideoId::find("abcDEF12_-x").unwrap();
        let cue = Cue { start: 1.0, end: 2.0, text: "Szia".into(), source: "Szia".into() };
        let progress = |status, message: &str| Update::Progress {
            video: video.clone(),
            status,
            done: 1,
            total: 1,
            message: message.into(),
        };
        let mut outcome = Outcome::default();
        outcome.take(progress(Status::Working, ""));
        outcome.take(Update::Lines { video: video.clone(), from: 0.0, to: 60.0, lines: vec![cue.clone()] });
        outcome.take(progress(Status::Done, "Some lines are still in the original language."));
        assert_eq!((outcome.lines.as_slice(), outcome.is_failed), (&[cue][..], false));
        assert_eq!(outcome.remark, "Some lines are still in the original language.");
        outcome.take(progress(Status::Failed, "It broke."));
        assert_eq!((outcome.is_failed, outcome.remark.as_str()), (true, "It broke."));
    }
}
