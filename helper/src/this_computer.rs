//! The real tools behind the worker: yt-dlp, ffmpeg, the speech model and whoever translates.

use std::{path::PathBuf, sync::Arc, time::SystemTime};

use anyhow::Result;

use crate::{
    claim::Claim,
    config::Config,
    cues::Cue,
    programs::Programs,
    speech::{Heard, Speech},
    translate::{Translated, Translator},
    video::VideoId,
    worker::Tools,
    youtube::{Sound, Youtube},
};

pub struct ThisComputer {
    youtube: Youtube,
    speech: Speech,
    translator: Translator,
    /// Where the sound is kept.
    folder: PathBuf,
    /// For the video that is being worked on.
    claim: Option<Claim>,
}

impl ThisComputer {
    pub fn new(config: &Config, programs: &Arc<Programs>) -> Self {
        let youtube = Youtube::new(programs.clone(), config.sound());
        youtube.delete_old(SystemTime::now());
        let translator = Translator::new(config, programs);
        Self { youtube, speech: Speech::new(config.models()), translator, folder: config.sound(), claim: None }
    }
}

impl Tools for ThisComputer {
    fn fetch(&mut self, video: &VideoId, first_time: bool) -> Result<Sound> {
        // Lets go of the last video first.
        self.claim = None;
        self.claim = Some(Claim::on(video, &self.folder)?);
        self.youtube.fetch(video, first_time)
    }

    fn listen(&mut self, samples: &[i16], usual: &str) -> Result<Heard> {
        self.speech.listen(samples, usual)
    }

    fn translate(&mut self, lines: &[String], earlier: &[Cue], language: &str) -> Result<Translated> {
        self.translator.translate(lines, earlier, language)
    }

    fn delete_sound(&mut self, video: &VideoId) {
        self.youtube.delete(video);
    }

    fn rest(&mut self) {
        self.claim = None;
        self.speech.rest();
        self.translator.rest();
    }
}
