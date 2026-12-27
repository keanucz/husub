//! The one worker. It makes the subtitles of the videos that have them switched on, one piece at a time.

use std::{
    collections::BTreeSet,
    sync::mpsc::{Receiver, TryRecvError},
};

use anyhow::Result;

use crate::{
    cues::Cue,
    log::note,
    messages::{Request, Status, Update},
    pieces,
    speech::{ENGLISH, Heard},
    store::{Saved, Store},
    translate::Translated,
    video::VideoId,
    youtube::{RATE, Sound},
};

/// About how long a piece is, in seconds. Shorter ones show up sooner but cut more sentences in two.
const PIECE: f64 = 60.0;

/// What the worker needs from the outside world. Tests put something simple in its place.
pub trait Tools {
    fn fetch(&mut self, video: &VideoId, first_time: bool) -> Result<Sound>;
    /// `usual` is the language of the rest of the video, or "" if that is not known yet.
    fn listen(&mut self, samples: &[i16], usual: &str) -> Result<Heard>;
    fn translate(&mut self, lines: &[String], earlier: &[Cue], language: &str) -> Result<Translated>;
    /// Every piece of this video is saved, so its sound is not needed any more.
    fn delete_sound(&mut self, video: &VideoId);
    /// There is nothing to do for now, so big things should be let go of.
    fn rest(&mut self);
}

pub struct Worker<T, S> {
    tools: T,
    store: Store,
    send: S,
    /// Unfinished videos, the one that was switched on last at the end.
    jobs: Vec<Job>,
    /// Only the sound of the video that is being worked on is kept in memory.
    sound: Option<(VideoId, Vec<i16>)>,
}

struct Job {
    video: VideoId,
    position: f64,
    /// Has no pieces at all until the sound is here for the first time.
    saved: Saved,
    /// Pieces shown in the original language. They are not saved, so that they get another chance the next time.
    untranslated: BTreeSet<usize>,
    note: String,
}

impl<T: Tools, S: FnMut(Update)> Worker<T, S> {
    pub fn new(tools: T, store: Store, send: S) -> Self {
        Self { tools, store, send, jobs: Vec::new(), sound: None }
    }

    /// Works until the other side of `requests` is gone.
    pub fn run(mut self, requests: &Receiver<Request>) {
        loop {
            let request = if self.is_busy() {
                requests.try_recv()
            } else {
                self.tools.rest();
                requests.recv().map_err(|_| TryRecvError::Disconnected)
            };
            match request {
                Ok(request) => self.take(request),
                Err(TryRecvError::Empty) => self.step(),
                Err(TryRecvError::Disconnected) => return,
            }
        }
    }

    pub fn take(&mut self, request: Request) {
        match request {
            Request::Watch { video, position } => self.watch(video, position),
            Request::Position { video, position } => {
                self.jobs.iter_mut().filter(|job| job.video == video).for_each(|job| job.position = position);
            }
            Request::Stop { video } => {
                self.jobs.retain(|job| job.video != video);
                self.sound.take_if(|(other, _)| *other == video);
            }
        }
    }

    /// Always starts from what is saved, so that pieces that could not be translated get another chance.
    fn watch(&mut self, video: VideoId, position: f64) {
        self.jobs.retain(|job| job.video != video);
        let saved = self.store.load(&video).unwrap_or_else(|| Saved::new(String::new(), Vec::new()));
        let job = Job { video, position, saved, untranslated: BTreeSet::new(), note: String::new() };
        if job.is_finished() {
            self.report(&job, Status::Done);
        } else {
            self.report(&job, if self.has_sound(&job) { Status::Working } else { Status::Downloading });
            self.jobs.push(job);
        }
    }

    pub fn is_busy(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// Does the next bit of work: fetches the sound of a video, or makes one piece of it.
    pub fn step(&mut self) {
        let Some(mut job) = self.jobs.pop() else { return };
        let worked = if self.has_sound(&job) { self.make_piece(&mut job) } else { self.prepare(&mut job) };
        match worked {
            Ok(()) if !job.is_finished() => {
                self.report(&job, Status::Working);
                self.jobs.push(job);
            }
            Ok(()) => {
                self.sound = None;
                if job.untranslated.is_empty() {
                    self.tools.delete_sound(&job.video);
                }
                self.report(&job, Status::Done);
            }
            Err(error) => {
                note(format_args!("{}: {error:#}", job.video.as_str()));
                self.sound = None;
                job.note = error.to_string();
                self.report(&job, Status::Failed);
            }
        }
    }

    fn has_sound(&self, job: &Job) -> bool {
        self.sound.as_ref().is_some_and(|(video, _)| *video == job.video)
    }

    fn report(&mut self, job: &Job, status: Status) {
        let total = job.saved.total();
        let done = total - job.left().len();
        (self.send)(Update::Progress { video: job.video.clone(), status, done, total, message: job.note.clone() });
    }

    fn prepare(&mut self, job: &mut Job) -> Result<()> {
        self.report(job, Status::Downloading);
        self.sound = None;
        let first_time = job.saved.total() == 0;
        let sound = self.tools.fetch(&job.video, first_time)?;
        if first_time {
            let plan = pieces::plan(sound.samples.len() as f64 / RATE as f64, PIECE);
            job.saved = Saved::new(sound.title, pieces::move_to_quiet(&sound.samples, RATE, &plan));
            self.store.save(&job.video, &job.saved)?;
        }
        self.sound = Some((job.video.clone(), sound.samples));
        Ok(())
    }

    fn make_piece(&mut self, job: &mut Job) -> Result<()> {
        let Some(index) = pieces::next(&job.left(), &job.saved.cuts, job.position) else { return Ok(()) };
        let (from, to) = (job.saved.cuts[index], job.saved.cuts[index + 1]);
        let samples = self.sound.as_ref().map(|(_, samples)| part(samples, from, to)).unwrap_or_default();
        let heard = self.tools.listen(samples, &job.saved.language)?;
        // A video in another language can have some English in it. That says nothing about the rest.
        if heard.is_clear && heard.language != ENGLISH && !heard.lines.is_empty() {
            job.saved.language.clone_from(&heard.language);
        }
        let english = self.translate(job, index, &heard);
        let is_english = english.is_ok();
        let translated = english.unwrap_or_else(|error| {
            note(format_args!("{}: piece {index} was not translated: {error:#}", job.video.as_str()));
            let note = format!("Some lines are still in the original language. {error}");
            Translated { lines: texts(&heard), note }
        });
        // Lines that are still in the original language are the worse news.
        if !is_english || job.untranslated.is_empty() {
            job.note = translated.note;
        }
        let lines = cues(from, heard, translated.lines);
        if is_english {
            job.saved.pieces.insert(index, lines.clone());
            self.store.save(&job.video, &job.saved)?;
        } else {
            job.untranslated.insert(index);
        }
        (self.send)(Update::Lines { video: job.video.clone(), from, to, lines });
        Ok(())
    }

    fn translate(&mut self, job: &Job, index: usize, heard: &Heard) -> Result<Translated> {
        let lines = texts(heard);
        if lines.is_empty() || heard.language == ENGLISH {
            // Nobody is asked, so that there is no news.
            return Ok(Translated { lines, note: job.note.clone() });
        }
        let before = index.checked_sub(1).and_then(|before| job.saved.pieces.get(&before));
        self.tools.translate(&lines, before.map(Vec::as_slice).unwrap_or_default(), &heard.language)
    }
}

impl Job {
    /// The pieces that are not made yet.
    fn left(&self) -> BTreeSet<usize> {
        let is_made = |index: &usize| self.saved.pieces.contains_key(index) || self.untranslated.contains(index);
        (0..self.saved.total()).filter(|index| !is_made(index)).collect()
    }

    fn is_finished(&self) -> bool {
        self.saved.total() > 0 && self.left().is_empty()
    }
}

fn part(samples: &[i16], from: f64, to: f64) -> &[i16] {
    let place = |seconds: f64| ((seconds * RATE as f64) as usize).min(samples.len());
    &samples[place(from)..place(to)]
}

fn texts(heard: &Heard) -> Vec<String> {
    heard.lines.iter().map(|line| line.text.clone()).collect()
}

/// Puts the times of a piece that starts at `from` in their place in the video.
fn cues(from: f64, heard: Heard, texts: Vec<String>) -> Vec<Cue> {
    let pairs = heard.lines.into_iter().zip(texts).filter(|(_, text)| !text.is_empty());
    pairs.map(|(line, text)| Cue { start: from + line.start, end: from + line.end, text, source: line.text }).collect()
}

/// What is already finished, so that it can be shown while the rest is made.
pub fn finished(video: &VideoId, saved: &Saved) -> Vec<Update> {
    let piece = |(&index, lines): (&usize, &Vec<Cue>)| Update::Lines {
        video: video.clone(),
        from: saved.cuts[index],
        to: saved.cuts[index + 1],
        lines: lines.clone(),
    };
    let (done, total) = (saved.pieces.len(), saved.total());
    let all = Update::Progress { video: video.clone(), status: Status::Done, done, total, message: String::new() };
    saved.pieces.iter().map(piece).chain((done == total).then_some(all)).collect()
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc, sync::mpsc};

    use anyhow::{anyhow, bail};

    use super::*;
    use crate::speech::Line;

    const VIDEO: &str = "abcDEF12_-x";
    const OTHER: &str = "xyzXYZ98_-a";

    /// Everything that happened, in order, as short notes.
    type Diary = Rc<RefCell<Vec<String>>>;

    /// Three minutes of sound with one line in every piece.
    struct Fake {
        diary: Diary,
        /// The language of each piece, with a "?" if it is only a guess. Pieces that are not listed are in Hungarian.
        languages: Vec<&'static str>,
        /// What there is to say about the translation of each piece.
        remarks: Vec<&'static str>,
        fails: Vec<&'static str>,
    }

    impl Fake {
        fn note(&self, what: String) -> Result<()> {
            let fails = self.fails.iter().any(|&start| what.starts_with(start));
            self.diary.borrow_mut().push(what);
            if fails { Err(anyhow!("It broke.")) } else { Ok(()) }
        }
    }

    impl Tools for Fake {
        fn fetch(&mut self, video: &VideoId, first_time: bool) -> Result<Sound> {
            self.note(format!("fetch {} {first_time}", video.as_str()))?;
            // Every second of sound is as loud as its number, so that a piece can be recognised.
            let samples = (0..180 * RATE).map(|sample| (sample / RATE) as i16 + 1000).collect();
            Ok(Sound { title: "Híradó".into(), samples })
        }

        fn listen(&mut self, samples: &[i16], language: &str) -> Result<Heard> {
            let second = samples[0] - 1000;
            self.note(format!("listen {second} {language}"))?;
            let language = if self.languages.is_empty() { "hu" } else { self.languages.remove(0) };
            if language == "silence" {
                return Ok(Heard { lines: vec![], language: "nn".into(), is_clear: true });
            }
            let line = Line { start: 1.0, end: 2.5, text: format!("szöveg {second}") };
            let (language, is_clear) = language.strip_suffix('?').map_or((language, true), |guess| (guess, false));
            Ok(Heard { lines: vec![line], language: language.into(), is_clear })
        }

        fn translate(&mut self, lines: &[String], earlier: &[Cue], language: &str) -> Result<Translated> {
            let before: Vec<_> = earlier.iter().map(|cue| cue.text.as_str()).collect();
            self.note(format!("translate {} {before:?} {language}", lines.join("|")))?;
            let lines = lines.iter().map(|line| line.replace("szöveg", "text")).collect();
            let note = if self.remarks.is_empty() { "" } else { self.remarks.remove(0) };
            Ok(Translated { lines, note: note.into() })
        }

        fn delete_sound(&mut self, video: &VideoId) {
            self.note(format!("delete {}", video.as_str())).unwrap();
        }

        fn rest(&mut self) {
            self.note("rest".into()).unwrap();
        }
    }

    struct Desk {
        worker: Worker<Fake, Box<dyn FnMut(Update)>>,
        diary: Diary,
        sent: Rc<RefCell<Vec<Update>>>,
        store: Store,
        _folder: tempfile::TempDir,
    }

    impl Desk {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let (diary, sent) = (Diary::default(), Rc::<RefCell<Vec<Update>>>::default());
            let (store, inbox) = (Store::new(folder.path().into()), sent.clone());
            let fake = Fake { diary: diary.clone(), languages: vec![], remarks: vec![], fails: vec![] };
            let send: Box<dyn FnMut(Update)> = Box::new(move |update| inbox.borrow_mut().push(update));
            Self { worker: Worker::new(fake, store.clone(), send), diary, sent, store, _folder: folder }
        }

        fn watch(&mut self, id: &str, position: f64) {
            self.worker.take(Request::Watch { video: video(id), position });
        }

        fn finish(&mut self) {
            for _ in 0..20 {
                self.worker.step();
            }
            assert!(!self.worker.is_busy());
        }

        fn did(&self, what: &str) -> Vec<String> {
            self.diary.borrow().iter().filter(|note| note.starts_with(what)).cloned().collect()
        }

        /// Progress messages as "status done/total message".
        fn progress(&self) -> Vec<String> {
            let text = |update: &Update| match update {
                Update::Progress { status, done, total, message, .. } => {
                    Some(format!("{status:?} {done}/{total} {message}").trim().to_owned())
                }
                Update::Lines { .. } => None,
            };
            self.sent.borrow().iter().filter_map(text).collect()
        }

        /// The lines that were sent as (from, to, text of the first line, its start).
        fn lines(&self) -> Vec<(f64, f64, String, f64)> {
            let text = |update: &Update| match update {
                Update::Lines { from, to, lines, .. } => {
                    let first = lines.first();
                    let start = first.map(|cue| cue.start).unwrap_or_default();
                    Some((
                        from.floor(),
                        to.floor(),
                        first.map(|cue| cue.text.clone()).unwrap_or_default(),
                        start.floor(),
                    ))
                }
                Update::Progress { .. } => None,
            };
            self.sent.borrow().iter().filter_map(text).collect()
        }
    }

    fn video(id: &str) -> VideoId {
        VideoId::find(id).unwrap()
    }

    #[test]
    fn makes_a_video_piece_by_piece_from_where_it_is_being_watched() {
        let mut desk = Desk::new();
        desk.watch(VIDEO, 70.0);
        desk.finish();
        let lines = desk.lines();
        assert_eq!(lines.iter().map(|line| line.0).collect::<Vec<_>>(), [57.0, 117.0, 0.0]);
        assert_eq!(lines[0], (57.0, 117.0, "text 57".into(), 58.0));
        assert_eq!(
            desk.progress(),
            ["Downloading 0/0", "Downloading 0/0", "Working 0/3", "Working 1/3", "Working 2/3", "Done 3/3"]
        );
        assert_eq!(desk.did("fetch"), [format!("fetch {VIDEO} true")]);
        assert_eq!(desk.did("delete"), [format!("delete {VIDEO}")]);
        let saved = desk.store.load(&video(VIDEO)).unwrap();
        assert_eq!((saved.title.as_str(), saved.language.as_str(), saved.pieces.len()), ("Híradó", "hu", 3));
        assert_eq!((saved.pieces[&0][0].text.as_str(), saved.pieces[&0][0].source.as_str()), ("text 0", "szöveg 0"));
    }

    #[test]
    fn a_jump_in_the_video_changes_what_is_made_next() {
        let mut desk = Desk::new();
        desk.watch(VIDEO, 0.0);
        desk.worker.step();
        desk.worker.take(Request::Position { video: video(VIDEO), position: 150.0 });
        desk.worker.take(Request::Position { video: video(OTHER), position: 0.0 });
        desk.finish();
        assert_eq!(desk.lines().iter().map(|line| line.0).collect::<Vec<_>>(), [117.0, 0.0, 57.0]);
    }

    #[test]
    fn the_lines_before_a_piece_help_to_translate_it() {
        let mut desk = Desk::new();
        desk.watch(VIDEO, 0.0);
        desk.finish();
        assert_eq!(
            desk.did("translate"),
            [
                "translate szöveg 0 [] hu",
                "translate szöveg 57 [\"text 0\"] hu",
                "translate szöveg 117 [\"text 57\"] hu"
            ]
        );
    }

    #[test]
    fn carries_on_with_a_half_finished_video() {
        let mut desk = Desk::new();
        desk.watch(VIDEO, 0.0);
        desk.worker.step();
        desk.worker.step();
        let saved = desk.store.load(&video(VIDEO)).unwrap();
        desk.worker.take(Request::Stop { video: video(VIDEO) });
        assert!(!desk.worker.is_busy());

        desk.diary.borrow_mut().clear();
        desk.sent.borrow_mut().clear();
        desk.watch(VIDEO, 0.0);
        desk.finish();
        assert_eq!(desk.progress()[0], "Downloading 1/3");
        assert_eq!(desk.did("fetch"), [format!("fetch {VIDEO} false")]);
        assert_eq!(desk.did("listen"), ["listen 57 hu", "listen 117 hu"]);
        assert_eq!(desk.store.load(&video(VIDEO)).unwrap().cuts, saved.cuts, "the cuts stay the same");
    }

    #[test]
    fn a_finished_video_needs_no_work() {
        let mut desk = Desk::new();
        desk.watch(VIDEO, 0.0);
        desk.finish();
        desk.sent.borrow_mut().clear();
        desk.watch(VIDEO, 0.0);
        assert!(!desk.worker.is_busy());
        assert_eq!(desk.progress(), ["Done 3/3"]);
    }

    #[test]
    fn english_is_not_translated() {
        let mut desk = Desk::new();
        desk.worker.tools.languages = vec!["en", "en", "en"];
        desk.watch(VIDEO, 0.0);
        desk.finish();
        assert_eq!(desk.did("translate"), [""; 0]);
        assert_eq!(desk.lines()[0].2, "szöveg 0");
    }

    #[test]
    fn a_piece_without_speech_does_not_decide_the_language() {
        let mut desk = Desk::new();
        desk.worker.tools.languages = vec!["silence", "hu"];
        desk.watch(VIDEO, 0.0);
        desk.finish();
        assert_eq!(desk.did("listen"), ["listen 0 ", "listen 57 ", "listen 117 hu"]);
        assert_eq!(desk.lines()[0], (0.0, 57.0, String::new(), 0.0), "the browser hears that nothing is said there");
        assert_eq!(desk.store.load(&video(VIDEO)).unwrap().language, "hu");
    }

    #[test]
    fn an_english_or_doubtful_start_does_not_decide_the_language_of_the_rest() {
        for start in ["en", "nn?"] {
            let mut desk = Desk::new();
            desk.worker.tools.languages = vec![start, "hu"];
            desk.watch(VIDEO, 0.0);
            desk.finish();
            assert_eq!(desk.did("listen"), ["listen 0 ", "listen 57 ", "listen 117 hu"], "{start}");
            assert_eq!(desk.lines()[1].2, "text 57", "{start}");
        }
    }

    #[test]
    fn a_change_of_language_is_followed() {
        let mut desk = Desk::new();
        desk.worker.tools.languages = vec!["it", "hu"];
        desk.watch(VIDEO, 0.0);
        desk.finish();
        assert_eq!(desk.did("listen"), ["listen 0 ", "listen 57 it", "listen 117 hu"]);
        assert_eq!(desk.did("translate")[1], "translate szöveg 57 [\"text 0\"] hu");
        assert_eq!(desk.store.load(&video(VIDEO)).unwrap().language, "hu");
    }

    #[test]
    fn lines_that_cannot_be_translated_are_shown_as_they_are_and_tried_again_next_time() {
        let mut desk = Desk::new();
        desk.worker.tools.fails = vec!["translate szöveg 57"];
        desk.watch(VIDEO, 0.0);
        desk.finish();
        assert_eq!(desk.lines()[1].2, "szöveg 57");
        let note = "Some lines are still in the original language. It broke.";
        assert_eq!(desk.progress().last().unwrap(), &format!("Done 3/3 {note}"));
        assert_eq!(desk.did("delete"), [""; 0], "the sound is still needed");

        desk.worker.tools.fails.clear();
        desk.diary.borrow_mut().clear();
        desk.watch(VIDEO, 0.0);
        desk.finish();
        assert_eq!(desk.did("listen"), ["listen 57 hu"]);
        assert_eq!(desk.progress().last().unwrap(), "Done 3/3");
        assert_eq!(desk.did("delete").len(), 1);
    }

    #[test]
    fn says_when_somebody_else_had_to_translate() {
        const REMARK: &str = "Claude is tired. Codex took over.";
        let mut desk = Desk::new();
        desk.worker.tools.remarks = vec!["", REMARK, REMARK];
        desk.watch(VIDEO, 0.0);
        desk.finish();
        let progress = desk.progress();
        assert_eq!(progress[3], "Working 1/3");
        assert_eq!(progress[4..], [format!("Working 2/3 {REMARK}"), format!("Done 3/3 {REMARK}")]);
    }

    #[test]
    fn says_nothing_more_once_the_chosen_one_is_back() {
        const REMARK: &str = "Claude is tired. Codex took over.";
        let mut desk = Desk::new();
        // Nobody was asked about the second part, so that nothing is known about Claude there.
        desk.worker.tools.languages = vec!["hu", "en", "hu"];
        desk.worker.tools.remarks = vec![REMARK, ""];
        desk.watch(VIDEO, 0.0);
        desk.finish();
        assert_eq!(
            desk.progress()[3..],
            [format!("Working 1/3 {REMARK}"), format!("Working 2/3 {REMARK}"), "Done 3/3".into()]
        );
    }

    #[test]
    fn lines_that_are_not_translated_at_all_are_the_worse_news() {
        let mut desk = Desk::new();
        desk.worker.tools.fails = vec!["translate szöveg 57"];
        desk.worker.tools.remarks = vec!["Codex took over.", ""];
        desk.watch(VIDEO, 0.0);
        desk.finish();
        let note = "Some lines are still in the original language. It broke.";
        assert_eq!(desk.progress()[4..], [format!("Working 2/3 {note}"), format!("Done 3/3 {note}")]);
    }

    #[test]
    fn trouble_is_reported_and_switching_on_again_tries_again() {
        let mut desk = Desk::new();
        for (trouble, before) in [("fetch", 0), ("listen", 3)] {
            desk.worker.tools.fails = vec![trouble];
            desk.watch(VIDEO, 0.0);
            desk.finish();
            assert_eq!(desk.progress().last().unwrap(), &format!("Failed 0/{before} It broke."));
            assert!(desk.worker.sound.is_none(), "a failed video does not keep its sound in memory");
        }
        desk.worker.tools.fails.clear();
        desk.watch(VIDEO, 0.0);
        desk.finish();
        assert_eq!(desk.progress().last().unwrap(), "Done 3/3");
    }

    #[test]
    fn the_video_switched_on_last_goes_first_and_the_other_one_follows() {
        let mut desk = Desk::new();
        desk.watch(VIDEO, 0.0);
        desk.worker.step();
        desk.worker.step();
        desk.watch(OTHER, 0.0);
        desk.worker.take(Request::Position { video: video(VIDEO), position: 60.0 });
        desk.finish();
        let fetched = [format!("fetch {VIDEO} true"), format!("fetch {OTHER} true"), format!("fetch {VIDEO} false")];
        assert_eq!(desk.did("fetch"), fetched);
        assert_eq!(desk.lines().len(), 6);
    }

    #[test]
    fn a_video_that_is_switched_off_is_dropped() {
        let mut desk = Desk::new();
        desk.watch(VIDEO, 0.0);
        desk.watch(OTHER, 0.0);
        desk.worker.step();
        desk.worker.take(Request::Stop { video: video(OTHER) });
        assert!(desk.worker.sound.is_none());
        desk.finish();
        assert_eq!(desk.did("listen").len(), 3);
        assert_eq!(desk.store.load(&video(OTHER)).unwrap().pieces.len(), 0);
    }

    #[test]
    fn takes_requests_between_steps_and_rests_when_there_is_nothing_to_do() {
        let desk = Desk::new();
        let (requests, inbox) = mpsc::channel();
        requests.send(Request::Watch { video: video(VIDEO), position: 0.0 }).unwrap();
        requests.send(Request::Stop { video: video(VIDEO) }).unwrap();
        drop(requests);
        desk.worker.run(&inbox);
        assert_eq!(desk.diary.borrow().as_slice(), ["rest", "rest"]);
    }

    #[test]
    fn finished_pieces_can_be_shown_at_once() {
        let mut desk = Desk::new();
        let shown = |desk: &Desk| {
            let updates = finished(&video(VIDEO), &desk.store.load(&video(VIDEO)).unwrap());
            desk.sent.borrow_mut().clear();
            desk.sent.borrow_mut().extend(updates);
            (desk.lines().iter().map(|line| line.0).collect::<Vec<_>>(), desk.progress())
        };
        desk.watch(VIDEO, 70.0);
        desk.worker.step();
        desk.worker.step();
        assert_eq!(shown(&desk), (vec![57.0], vec![]));
        desk.finish();
        assert_eq!(shown(&desk), (vec![0.0, 57.0, 117.0], vec!["Done 3/3".into()]));
    }

    #[test]
    fn a_video_without_any_sound_is_simply_finished() {
        struct Silent;
        impl Tools for Silent {
            fn fetch(&mut self, _: &VideoId, _: bool) -> Result<Sound> {
                Ok(Sound { title: String::new(), samples: vec![] })
            }
            fn listen(&mut self, _: &[i16], _: &str) -> Result<Heard> {
                Ok(Heard::default())
            }
            fn translate(&mut self, _: &[String], _: &[Cue], _: &str) -> Result<Translated> {
                bail!("there is nothing to translate")
            }
            fn delete_sound(&mut self, _: &VideoId) {}
            fn rest(&mut self) {}
        }
        let folder = tempfile::tempdir().unwrap();
        let last = Rc::new(RefCell::new(None));
        let sent = last.clone();
        let mut worker =
            Worker::new(Silent, Store::new(folder.path().into()), move |update| *sent.borrow_mut() = Some(update));
        worker.take(Request::Watch { video: video(VIDEO), position: 0.0 });
        (0..3).for_each(|_| worker.step());
        assert!(matches!(*last.borrow(), Some(Update::Progress { status: Status::Done, .. })));
    }
}
