//! Saved subtitles, one JSON file per video, so that nothing is made twice. The files are the same as the ones that the
//! first version of husub wrote, a service in Python that was never published, so those keep working.

use std::{collections::BTreeMap, fs, path::PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{cues::Cue, video::VideoId};

/// Goes up when a change makes old files wrong, so that they are made again.
const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Saved {
    version: u32,
    pub title: String,
    pub duration: f64,
    /// Empty until something other than English has been heard.
    pub language: String,
    /// Where the video is cut into pieces, in seconds, with the start and the end included.
    #[serde(rename = "boundaries")]
    pub cuts: Vec<f64>,
    /// The finished pieces, by number.
    #[serde(rename = "chunks")]
    pub pieces: BTreeMap<usize, Vec<Cue>>,
}

impl Saved {
    pub fn new(title: String, cuts: Vec<f64>) -> Self {
        let duration = cuts.last().copied().unwrap_or_default();
        Self { version: VERSION, title, duration, language: String::new(), cuts, pieces: BTreeMap::new() }
    }

    /// Files can be edited or damaged, and the rest of the program counts on the numbers fitting together.
    fn makes_sense(&self) -> bool {
        self.version == VERSION
            && self.cuts.len() >= 2
            && self.cuts.is_sorted()
            && self.pieces.keys().all(|&index| index < self.total())
    }

    /// How many pieces the video has in all.
    pub fn total(&self) -> usize {
        self.cuts.len().saturating_sub(1)
    }
}

#[derive(Clone)]
pub struct Store {
    folder: PathBuf,
}

impl Store {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// What is saved for a video. A file that is missing, damaged or outdated counts as nothing.
    pub fn load(&self, video: &VideoId) -> Option<Saved> {
        let text = fs::read(self.path(video)).ok()?;
        serde_json::from_slice(&text).ok().filter(Saved::makes_sense)
    }

    /// Writes to a second file first, so that a crash never leaves half a file behind. It has another name than the one
    /// the first version uses, because both can be busy with the same video.
    pub fn save(&self, video: &VideoId, saved: &Saved) -> Result<()> {
        let path = self.path(video);
        let half = path.with_extension("json.new");
        fs::create_dir_all(&self.folder)
            .and_then(|()| fs::write(&half, serde_json::to_vec(saved)?))
            .and_then(|()| fs::rename(&half, &path))
            .with_context(|| format!("could not save {}", path.display()))
    }

    fn path(&self, video: &VideoId) -> PathBuf {
        self.folder.join(format!("{}.json", video.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn video() -> VideoId {
        VideoId::find("abcDEF12_-x").unwrap()
    }

    fn cue(text: &str) -> Cue {
        Cue { start: 1.0, end: 2.0, text: text.into(), source: "Szia".into() }
    }

    #[test]
    fn what_is_saved_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().join("cache"));
        assert_eq!(store.load(&video()), None);

        let mut saved = Saved::new("Híradó".into(), vec![0.0, 61.0, 150.0]);
        saved.language = "hu".into();
        saved.pieces.insert(1, vec![cue("Hi")]);
        store.save(&video(), &saved).unwrap();
        assert_eq!(store.load(&video()), Some(saved.clone()));
        assert_eq!((saved.duration, saved.total()), (150.0, 2));

        let files: Vec<_> =
            fs::read_dir(folder.path().join("cache")).unwrap().map(|f| f.unwrap().file_name()).collect();
        assert_eq!(files, ["abcDEF12_-x.json"], "nothing else is left behind");
    }

    #[test]
    fn the_first_version_can_save_the_same_video_at_the_same_moment() {
        let folder = tempfile::tempdir().unwrap();
        let theirs = folder.path().join("abcDEF12_-x.json.tmp");
        fs::write(&theirs, "half").unwrap();
        Store::new(folder.path().into()).save(&video(), &Saved::new(String::new(), vec![0.0, 1.0])).unwrap();
        assert_eq!(fs::read_to_string(theirs).unwrap(), "half");
    }

    #[test]
    fn files_of_the_first_version_still_work() {
        let folder = tempfile::tempdir().unwrap();
        let old = r#"{"version": 1, "title": "Híradó", "duration": 90.5, "language": "hu", "boundaries": [0.0, 59.85, 90.5],
                      "chunks": {"0": [{"s": 1, "e": 2.5, "t": "Hi", "o": "Szia"}], "1": []}}"#;
        fs::write(folder.path().join("abcDEF12_-x.json"), old).unwrap();
        let saved = Store::new(folder.path().into()).load(&video()).unwrap();
        assert_eq!((saved.title.as_str(), saved.language.as_str(), saved.total()), ("Híradó", "hu", 2));
        assert_eq!((saved.pieces[&0][0].text.as_str(), saved.pieces[&1].len()), ("Hi", 0));
    }

    #[test]
    fn damaged_or_outdated_files_count_as_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().into());
        for bad in [
            "{not json",
            r#"{"version": 0, "title": "", "duration": 9, "language": "hu", "boundaries": [0, 9], "chunks": {}}"#,
            r#"{"version": 1, "title": "x"}"#,
            r#"{"version": 1, "title": "", "duration": 9, "language": "hu", "boundaries": [0], "chunks": {}}"#,
            r#"{"version": 1, "title": "", "duration": 9, "language": "hu", "boundaries": [0, 9], "chunks": {"7": []}}"#,
            r#"{"version": 1, "title": "", "duration": 9, "language": "hu", "boundaries": [9, 0], "chunks": {}}"#,
        ] {
            fs::write(folder.path().join("abcDEF12_-x.json"), bad).unwrap();
            assert_eq!(store.load(&video()), None, "{bad}");
        }
    }
}
