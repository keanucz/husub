//! Turning speech into text on this computer.
//!
//! OpenAI's Whisper hears best and knows about a hundred languages. Without a fast graphics chip, though, it can take
//! longer than people speak. There, Parakeet listens first: it needs a sixth of the time and gets a few more words
//! wrong. It only knows European languages, but it can tell when it does not understand.

mod ear;
mod language;
mod lines;
mod processor;
#[cfg(all(test, target_os = "macos"))]
mod with_the_models;

use std::path::PathBuf;

use anyhow::Result;
use ear::{Ear, Loaded};
pub use language::ENGLISH;

use crate::{pieces, youtube::RATE};

/// How sure Parakeet has to be of each passage. In two hours of its own languages it was at least 0.945 sure of every
/// one, but it hardly ever got this far with ten seconds of Arabic, Turkish, Japanese or Chinese.
const SURE: f32 = 0.93;
/// This many pieces of words, about five seconds. One word that it did not understand should not count.
const PASSAGE: usize = 30;
/// How sure it has to be on average as long as nobody knows the language. It was at least 0.978 sure of every minute in
/// its own languages, but never surer than 0.977 of Norwegian and 0.95 of Hindi.
const SURE_AT_FIRST: f32 = 0.978;
/// Nobody can say anything in less than a tenth of a second, and Parakeet fails if it is much less.
const MOMENT: usize = RATE / 10;
/// Whisper hears 30 seconds at a time, and each cut can move by 3 seconds to reach a quiet moment.
const PART: f64 = 24.0;

/// Something that was said. Times are in seconds from the start of the sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub lines: Vec<Line>,
    /// A short code, such as "hu".
    pub language: String,
    /// Whether the language is clear from the sound itself.
    pub is_clear: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Model {
    Whisper,
    Parakeet,
}

/// Brings a model into memory.
type Load = Box<dyn Fn(Model) -> Result<Box<dyn Ear>> + Send>;

pub struct Speech {
    load: Load,
    /// What this computer needs, once that is known.
    needed: Option<&'static [Model]>,
    /// Only one at a time, because each of them takes up to 1.4 GB.
    loaded: Option<(Model, Box<dyn Ear>)>,
}

impl Model {
    /// The name of its file.
    pub fn file(self) -> &'static str {
        match self {
            Self::Whisper => "ggml-large-v3-turbo-q8_0.bin",
            Self::Parakeet => "parakeet-ultra-Q8_0.gguf",
        }
    }
}

/// The models that this computer needs. Fails if none of them can work here.
pub fn needed() -> Result<&'static [Model]> {
    processor::check()?;
    // It would write hundreds of lines about itself.
    transcribe_cpp::disable_logging();
    Ok(if ear::has_fast_chip() { &[Model::Whisper] } else { &[Model::Parakeet, Model::Whisper] })
}

impl Speech {
    /// `folder` is where the models are.
    pub fn new(folder: PathBuf) -> Self {
        let load = move |model| Ok(Box::new(Loaded::new(&folder, model)?) as Box<dyn Ear>);
        Self { load: Box::new(load), needed: None, loaded: None }
    }

    /// Finds out whether it works. It also gets the graphics chip ready, which takes a few seconds the very first time.
    pub fn try_out(&mut self) -> Result<()> {
        for &model in self.needed()? {
            // Some silence uses every part of a model.
            self.ear(model)?.hear(&[0.0; RATE])?;
        }
        Ok(())
    }

    /// Writes down what is said. `usual` is the language of the rest of the video, or "" if that is not known yet.
    pub fn listen(&mut self, samples: &[i16], usual: &str) -> Result<Heard> {
        // Also asked if it makes no difference, because this is where a processor that is too old gets noticed.
        let needed = self.needed()?;
        if samples.len() < MOMENT {
            return Ok(Heard { language: usual.to_owned(), ..Heard::default() });
        }
        let is_easy = usual.is_empty() || language::is_easy(usual);
        let is_quick = is_easy && needed.contains(&Model::Parakeet);
        let quick = if is_quick { self.quickly(samples, usual)? } else { None };
        let heard = quick.map_or_else(|| self.thoroughly(samples, usual), Ok)?;
        Ok(Heard { lines: lines::readable(heard.lines, samples.len() as f64 / RATE as f64), ..heard })
    }

    /// What Parakeet makes of it, or None if that is not to be trusted.
    fn quickly(&mut self, samples: &[i16], usual: &str) -> Result<Option<Heard>> {
        let said = self.ear(Model::Parakeet)?.hear(&floats(samples))?;
        let lines = lines::from_words(&said.words);
        let languages = language::of_text(&lines, usual);
        // An older version noted English down as soon as a video began with it, so that says nothing.
        let is_known = !usual.is_empty() && usual != ENGLISH;
        // To some languages, such as Korean, it says nothing at all.
        let is_lost = !is_known && languages.is_empty();
        let is_sure = least(&said.sureness) >= SURE && (is_known || mean(&said.sureness) >= SURE_AT_FIRST);
        let is_good = !is_lost && !language::has_greek(&lines) && (is_sure || lines.is_empty());
        let (language, is_clear) = language::choose(&languages, usual);
        Ok(is_good.then(|| Heard { lines, language: language.to_owned(), is_clear }))
    }

    /// What Whisper makes of it. Each part is heard in the language that it finds there, because it writes nonsense when
    /// it expects another one.
    fn thoroughly(&mut self, samples: &[i16], usual: &str) -> Result<Heard> {
        let even = pieces::evenly(samples.len() as f64 / RATE as f64, PART);
        let mut lines = Vec::new();
        let mut languages = Vec::new();
        for cuts in pieces::move_to_quiet(samples, RATE, &even).windows(2) {
            let [from, to] = [cuts[0], cuts[1]].map(|cut| ((cut * RATE as f64) as usize).min(samples.len()));
            let part = &samples[from..to];
            let said = self.ear(Model::Whisper)?.hear(&floats(part))?;
            let found: Vec<_> = said.lines.into_iter().filter_map(|line| lines::heard(line, part)).collect();
            languages.push((said.language, found.iter().map(|line| line.text.chars().count()).sum()));
            let start = from as f64 / RATE as f64;
            let later = |line: Line| Line { start: start + line.start, end: start + line.end, ..line };
            lines.extend(found.into_iter().map(later));
        }
        let languages: Vec<_> = languages.iter().map(|(language, letters)| (language.as_str(), *letters)).collect();
        let (language, is_clear) = language::choose(&languages, usual);
        Ok(Heard { lines, language: language.to_owned(), is_clear })
    }

    fn needed(&mut self) -> Result<&'static [Model]> {
        match self.needed {
            Some(needed) => Ok(needed),
            None => Ok(self.needed.insert(needed()?)),
        }
    }

    fn ear(&mut self, model: Model) -> Result<&mut dyn Ear> {
        // The other one has to go first, or both would be in memory for a moment.
        self.loaded.take_if(|(loaded, _)| *loaded != model);
        let (_, ear) = match &mut self.loaded {
            Some(loaded) => loaded,
            none => none.insert((model, (self.load)(model)?)),
        };
        Ok(ear.as_mut())
    }

    /// Gives the memory back. Loading a model again takes about a third of a second.
    pub fn rest(&mut self) {
        self.loaded = None;
    }
}

fn mean(sureness: &[f32]) -> f32 {
    sureness.iter().sum::<f32>() / sureness.len().max(1) as f32
}

/// How sure it was of the passage that it was least sure of.
fn least(sureness: &[f32]) -> f32 {
    sureness.windows(PASSAGE.min(sureness.len()).max(1)).map(mean).fold(1.0, f32::min)
}

/// The way that the models want it.
fn floats(samples: &[i16]) -> Vec<f32> {
    samples.iter().map(|&sample| f32::from(sample) / 32768.0).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    use super::{ear::Said, *};

    const HUNGARIAN: &str = "Uniós csatlakozásunk óta még soha nem tudtunk annyi forrást kiharcolni magunknak.";
    const EXAMPLE: &str = "The government has decided to close three schools this year, and nobody knows why.";
    const GREEK: &str = "Καλημέρα σας, σήμερα θα μιλήσουμε για την ιστορία της πόλης μας και των ανθρώπων της.";

    /// A fake in the place of both models. It says what `says` makes of the loudness in the middle of the sound.
    struct Fake {
        model: Model,
        says: fn(Model, i16) -> Said,
        diary: Arc<Mutex<Vec<String>>>,
        awake: Arc<AtomicUsize>,
    }

    impl Ear for Fake {
        fn hear(&mut self, samples: &[f32]) -> Result<Said> {
            let seconds = samples.len() as f64 / RATE as f64;
            assert!(self.model == Model::Parakeet || seconds <= 30.0, "Whisper hears no more than 30 s: {seconds}");
            self.diary.lock().unwrap().push(format!("{:?} {seconds:.0}", self.model));
            assert_eq!(self.awake.load(Ordering::Relaxed), 1, "one model in memory is enough");
            let loudness = samples.get(samples.len() / 2).map_or(0.0, |sample| sample * 32768.0);
            Ok((self.says)(self.model, loudness as i16))
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.awake.fetch_sub(1, Ordering::Relaxed);
        }
    }

    struct Desk {
        speech: Speech,
        diary: Arc<Mutex<Vec<String>>>,
        awake: Arc<AtomicUsize>,
    }

    impl Desk {
        fn new(needed: &'static [Model], says: fn(Model, i16) -> Said) -> Self {
            let (diary, awake) = (Arc::<Mutex<Vec<String>>>::default(), Arc::<AtomicUsize>::default());
            let (notes, count) = (diary.clone(), awake.clone());
            let load = move |model| {
                assert_eq!(count.fetch_add(1, Ordering::Relaxed), 0, "the other one has to go first");
                Ok(Box::new(Fake { model, says, diary: notes.clone(), awake: count.clone() }) as Box<dyn Ear>)
            };
            Self { speech: Speech { load: Box::new(load), needed: Some(needed), loaded: None }, diary, awake }
        }

        fn listen(&mut self, samples: &[i16], usual: &str) -> (String, bool, String) {
            let heard = self.speech.listen(samples, usual).unwrap();
            let texts: Vec<_> = heard.lines.into_iter().map(|line| line.text).collect();
            (heard.language, heard.is_clear, texts.join(" "))
        }

        /// Who has listened since the last time, and to how many seconds.
        fn listened(&self) -> Vec<String> {
            std::mem::take(&mut self.diary.lock().unwrap())
        }
    }

    const SLOW: &[Model] = &[Model::Parakeet, Model::Whisper];
    const FAST: &[Model] = &[Model::Whisper];

    fn whisper(language: &str, text: &str) -> Said {
        let lines = vec![Line { start: 1.0, end: 5.0, text: text.into() }];
        Said { language: language.into(), lines, ..Said::default() }
    }

    fn parakeet(text: &str, sureness: f32) -> Said {
        let word = |(number, word): (usize, &str)| {
            let start = number as f64 * 0.3;
            Line { start, end: start + 0.3, text: word.into() }
        };
        let words: Vec<_> = text.split_whitespace().enumerate().map(word).collect();
        Said { sureness: vec![sureness; words.len()], words, ..Said::default() }
    }

    /// One after the other.
    fn both(mut first: Said, second: Said) -> Said {
        let end = first.words.last().map_or(0.0, |word| word.end);
        let later = |word: Line| Line { start: end + word.start, end: end + word.end, ..word };
        first.words.extend(second.words.into_iter().map(later));
        first.sureness.extend(second.sureness);
        first
    }

    /// So many seconds of sound with this loudness.
    fn sound(seconds: usize, loudness: i16) -> Vec<i16> {
        vec![loudness; seconds * RATE]
    }

    #[test]
    fn only_whisper_listens_if_it_is_fast() {
        let mut desk = Desk::new(FAST, |_, _| whisper("hu", HUNGARIAN));
        assert_eq!(desk.listen(&sound(20, 1000), ""), ("hu".into(), true, HUNGARIAN.into()));
        assert_eq!(desk.listened(), ["Whisper 20"]);
    }

    #[test]
    fn parakeet_is_enough_if_it_understands() {
        let mut desk = Desk::new(SLOW, |_, _| parakeet(HUNGARIAN, 0.99));
        for usual in ["", "hu", "de", "en"] {
            assert_eq!(desk.listen(&sound(60, 1000), usual), ("hu".into(), true, HUNGARIAN.into()));
            assert_eq!(desk.listened(), ["Parakeet 60"], "{usual}");
        }
    }

    #[test]
    fn whisper_listens_too_if_parakeet_does_not_understand() {
        let mut desk = Desk::new(SLOW, |model, _| match model {
            Model::Whisper => whisper("tr", "Bölgede yeni bir çatışmanın ateşlenmeden önce"),
            Model::Parakeet => parakeet(EXAMPLE, 0.84),
        });
        for usual in ["", "hu"] {
            assert_eq!(desk.listen(&sound(20, 1000), usual).0, "tr");
            assert_eq!(desk.listened(), ["Parakeet 20", "Whisper 20"], "{usual}");
        }
        desk.listen(&sound(20, 1000), "tr");
        assert_eq!(desk.listened(), ["Whisper 20"], "nobody else needs to try any more");
    }

    /// It writes Norwegian as Swedish, and is almost as sure of that as of a language that it knows.
    #[test]
    fn parakeet_has_to_be_surer_as_long_as_the_language_is_not_known() {
        let mut desk = Desk::new(SLOW, |model, _| match model {
            Model::Whisper => whisper("no", "Hva forventer du der i morgen tidlig, når vi skal reise til byen?"),
            Model::Parakeet => parakeet("Vad förväntar du där i morgon bitti, när vi ska resa till staden?", 0.97),
        });
        assert_eq!(desk.listen(&sound(20, 1000), "").0, "no");
        assert_eq!(desk.listened(), ["Parakeet 20", "Whisper 20"]);
        assert_eq!(desk.listen(&sound(20, 1000), "sv").0, "sv");
        assert_eq!(desk.listened(), ["Parakeet 20"], "a noisy part of a Swedish video");
    }

    #[test]
    fn parakeet_is_not_asked_to_write_greek() {
        let mut desk = Desk::new(SLOW, |model, _| match model {
            Model::Whisper => whisper("el", GREEK),
            Model::Parakeet => parakeet(GREEK, 0.98),
        });
        assert_eq!(desk.listen(&sound(20, 1000), "").0, "el");
        assert_eq!(desk.listened(), ["Parakeet 20", "Whisper 20"]);
        desk.listen(&sound(20, 1000), "el");
        assert_eq!(desk.listened(), ["Whisper 20"]);
    }

    #[test]
    fn somebody_who_speaks_greek_in_between_is_for_whisper_too() {
        let mut desk = Desk::new(SLOW, |model, _| match model {
            Model::Whisper => whisper("el", GREEK),
            Model::Parakeet => parakeet(&format!("{HUNGARIAN} Καλημέρα σας, πώς είστε σήμερα; {HUNGARIAN}"), 0.99),
        });
        assert_eq!(desk.listen(&sound(20, 1000), "hu").0, "el");
        assert_eq!(desk.listened(), ["Parakeet 20", "Whisper 20"]);
    }

    /// Most of it was easy, so that it was sure enough on average.
    #[test]
    fn one_passage_that_parakeet_does_not_understand_is_enough_to_ask_whisper() {
        let mut desk = Desk::new(SLOW, |model, _| match model {
            Model::Whisper => whisper("hu", HUNGARIAN),
            Model::Parakeet => {
                let turkish = "Bol gede yen birchat ishman un atesh len me den once";
                both(parakeet(&[HUNGARIAN; 20].join(" "), 0.999), parakeet(&[turkish; 3].join(" "), 0.88))
            }
        });
        for usual in ["", "hu"] {
            desk.listen(&sound(20, 1000), usual);
            assert_eq!(desk.listened(), ["Parakeet 20", "Whisper 20"], "{usual}");
        }
    }

    #[test]
    fn a_single_word_that_parakeet_is_not_sure_of_does_no_harm() {
        let mut desk = Desk::new(SLOW, |_, _| {
            both(parakeet(&[HUNGARIAN; 5].join(" "), 0.99), both(parakeet("Hmm.", 0.1), parakeet(HUNGARIAN, 0.99)))
        });
        desk.listen(&sound(20, 1000), "hu");
        assert_eq!(desk.listened(), ["Parakeet 20"]);
    }

    /// Lines that are taken for English are not translated.
    #[test]
    fn a_sentence_in_another_language_is_not_lost_between_english_ones() {
        let mut desk = Desk::new(SLOW, |_, _| parakeet(&format!("{HUNGARIAN} {EXAMPLE} {EXAMPLE}"), 0.99));
        for usual in ["", "hu"] {
            assert_eq!(desk.listen(&sound(20, 1000), usual).0, "hu", "{usual}");
        }
    }

    /// Parakeet writes nothing at all when it hears Korean.
    #[test]
    fn silence_is_only_believed_once_the_language_is_known() {
        let mut desk = Desk::new(SLOW, |model, _| match model {
            Model::Whisper => {
                whisper("ko", "안녕하세요 여러분 오늘은 한국의 역사에 대해서 이야기해 보겠습니다 감사합니다")
            }
            Model::Parakeet => Said::default(),
        });
        // The version before this one wrote down that a video is in English if it only began that way.
        for usual in ["", "en"] {
            assert_eq!(desk.listen(&sound(20, 1000), usual).0, "ko");
            assert_eq!(desk.listened(), ["Parakeet 20", "Whisper 20"], "{usual}");
        }
        assert_eq!(desk.listen(&sound(20, 1000), "hu"), ("hu".into(), false, String::new()));
        assert_eq!(desk.listened(), ["Parakeet 20"]);
    }

    #[test]
    fn a_few_words_are_not_enough_to_know_the_language() {
        let mut desk = Desk::new(SLOW, |model, _| match model {
            Model::Whisper => whisper("hu", "Jó estét kívánok!"),
            Model::Parakeet => parakeet("Oké, oké.", 0.99),
        });
        assert_eq!(desk.listen(&sound(20, 1000), ""), ("hu".into(), false, "Jó estét kívánok!".into()));
        assert_eq!(desk.listened(), ["Parakeet 20", "Whisper 20"]);
        assert_eq!(desk.listen(&sound(20, 1000), "hu"), ("hu".into(), false, "Oké, oké.".into()));
    }

    #[test]
    fn whisper_hears_each_part_in_its_own_language() {
        let mut desk = Desk::new(FAST, |_, loudness| match loudness {
            1000 => whisper("en", EXAMPLE),
            _ => whisper("hu", HUNGARIAN),
        });
        let mut samples = sound(20, 1000);
        samples.extend(sound(40, 2000));
        let heard = desk.speech.listen(&samples, "").unwrap();
        assert_eq!((heard.language.as_str(), heard.is_clear), ("hu", true));
        let line = |line: &Line| (line.start.round(), line.end.round(), line.text.clone());
        let lines: Vec<_> = heard.lines.iter().map(line).collect();
        let expected = [(1.0, 5.0, EXAMPLE), (21.0, 25.0, HUNGARIAN), (41.0, 45.0, HUNGARIAN)];
        assert_eq!(lines, expected.map(|(start, end, text)| (start, end, text.into())), "the times of the piece");
        assert_eq!(desk.listened().len(), 3);
    }

    #[test]
    fn whisper_never_hears_more_than_it_can() {
        for seconds in [1, 24, 25, 31, 48, 57, 60, 63, 72, 90, 93] {
            // A quiet moment every 7 seconds pulls the cuts away from their places.
            let mut samples = sound(seconds, 5000);
            samples.chunks_mut(7 * RATE).for_each(|part| part[..RATE / 5].fill(0));
            let mut desk = Desk::new(FAST, |_, _| whisper("hu", HUNGARIAN));
            desk.listen(&samples, "");
            assert!(!desk.listened().is_empty());
        }
    }

    #[test]
    fn made_up_words_in_silence_are_left_out() {
        let mut desk = Desk::new(FAST, |_, _| whisper("en", "Thank you."));
        assert_eq!(desk.listen(&sound(20, 0), "hu"), ("hu".into(), false, String::new()));
    }

    #[test]
    fn nothing_is_left_in_memory_afterwards() {
        let mut desk = Desk::new(SLOW, |_, _| parakeet(HUNGARIAN, 0.5));
        desk.speech.try_out().unwrap();
        assert_eq!(desk.listened(), ["Parakeet 1", "Whisper 1"], "both have to work");
        desk.speech.rest();
        assert_eq!(desk.awake.load(Ordering::Relaxed), 0);
    }

    /// Parakeet refuses less than a hundredth of a second, and counts with NaN if it is less than two.
    #[test]
    fn a_moment_of_sound_needs_nobody() {
        let mut desk = Desk::new(SLOW, |_, _| parakeet(HUNGARIAN, 0.99));
        for length in [0, 1, 159, 319, RATE / 10 - 1] {
            assert_eq!(desk.listen(&vec![1000; length], "hu"), ("hu".into(), false, String::new()), "{length}");
            assert_eq!(desk.listen(&vec![1000; length], ""), (String::new(), false, String::new()), "{length}");
        }
        assert!(desk.listened().is_empty());
        desk.listen(&vec![1000; RATE / 10], "hu");
        assert_eq!(desk.listened(), ["Parakeet 0"]);
    }

    /// A word at the very end of the sound, which the page would never show.
    #[test]
    fn a_line_can_be_read_whoever_heard_it() {
        let says = |model, _| {
            let last = vec![Line { start: 19.96, end: 20.12, text: "Igen.".into() }];
            match model {
                Model::Whisper => Said { language: "hu".into(), lines: last, ..Said::default() },
                Model::Parakeet => Said { words: last, sureness: vec![0.99], ..Said::default() },
            }
        };
        for needed in [FAST, SLOW] {
            let heard = Desk::new(needed, says).speech.listen(&sound(20, 1000), "hu").unwrap();
            let [line] = &heard.lines[..] else { panic!("{heard:?}") };
            assert_eq!((line.start, line.end), (19.0, 20.0), "{needed:?}");
        }
    }

    /// Whisper is the only one who hears Japanese, so that nothing has to be found out about this computer, but its
    /// processor still has to be new enough.
    #[test]
    fn finds_out_what_this_computer_can_do_before_anybody_listens() {
        let mut desk = Desk::new(FAST, |_, _| whisper("ja", "明日は晴れです。"));
        desk.speech.needed = None;
        desk.listen(&sound(5, 1000), "ja");
        assert!(desk.speech.needed.is_some());
    }
}
