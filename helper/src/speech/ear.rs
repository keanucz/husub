//! One speech model in memory, run by transcribe.cpp.

use std::{env::consts::ARCH, num::NonZero, path::Path, thread};

use anyhow::{Context, Result};
use transcribe_cpp::{DeviceType, RunExtension, RunOptions, Session, SessionOptions, WhisperRunOptions};

use super::{Line, Model};

/// The fewest and the most threads that listen, see `threads`.
const THREADS: (usize, usize) = (4, 8);

/// Somebody who can listen. Tests put something simple in its place.
pub trait Ear: Send {
    /// `samples` go from -1 to 1.
    fn hear(&mut self, samples: &[f32]) -> Result<Said>;
}

/// What a model makes of some sound. Whisper says it in lines and Parakeet in single words.
#[derive(Debug, Default)]
pub struct Said {
    /// Only Whisper says which one it is.
    pub language: String,
    pub lines: Vec<Line>,
    pub words: Vec<Line>,
    /// How sure Parakeet is of each piece of a word, from 0 to 1.
    pub sureness: Vec<f32>,
}

pub struct Loaded {
    session: Session,
    options: RunOptions,
}

impl Loaded {
    /// `folder` is where the models are.
    pub fn new(folder: &Path, model: Model) -> Result<Self> {
        let problem = "The speech model could not be loaded. Installing husub again may help.";
        let threads = threads(thread::available_parallelism().map_or(THREADS.0, NonZero::get));
        let settings = SessionOptions { n_threads: i32::try_from(threads)?, ..SessionOptions::default() };
        let loaded = transcribe_cpp::Model::load(folder.join(model.file()));
        let session = loaded.and_then(|loaded| loaded.session_with(&settings)).context(problem)?;
        Ok(Self { session, options: options(model) })
    }
}

fn options(model: Model) -> RunOptions {
    // When Whisper is not sure of what it hears, it would listen up to five more times and throw dice to find other
    // words. That never changed a word of an hour of speech, and it made up more when it heard noise.
    let whisper = WhisperRunOptions { temperature_inc: Some(0.0), ..WhisperRunOptions::default() };
    let family = (model == Model::Whisper).then_some(RunExtension::Whisper(whisper));
    RunOptions { family, ..RunOptions::default() }
}

impl Ear for Loaded {
    fn hear(&mut self, samples: &[f32]) -> Result<Said> {
        let heard = self.session.run(samples, &self.options);
        let heard = heard.context("The speech model could not handle this sound.")?;
        let line = |start: i64, end: i64, text: &str| {
            let [start, end] = [start, end].map(|time| time as f64 / 1000.0);
            Line { start, end, text: text.trim().to_owned() }
        };
        Ok(Said {
            language: heard.language.unwrap_or_default(),
            lines: heard.segments.iter().map(|part| line(part.t0_ms, part.t1_ms, &part.text)).collect(),
            words: heard.words.iter().map(|word| line(word.t0_ms, word.t1_ms, &word.text)).collect(),
            sureness: heard.tokens.iter().map(|token| token.p).collect(),
        })
    }
}

/// Whether there is a graphics chip that makes the listening fast.
pub fn has_fast_chip() -> bool {
    transcribe_cpp::devices().iter().any(|device| is_fast(device.device_type, &device.kind, ARCH))
}

/// The library does not use the graphics chips of Macs with an Intel processor, because they get everything wrong.
fn is_fast(device: DeviceType, kind: &str, processor: &str) -> bool {
    matches!(device, DeviceType::Gpu | DeviceType::Igpu) && (kind != "metal" || processor == "aarch64")
}

/// How many threads listen on a computer with this many cores. Without a graphics chip that helps, everything depends on
/// them: six took 19 seconds for 46 seconds of sound, and four took 26. With one it makes no difference.
fn threads(cores: usize) -> usize {
    let (fewest, most) = THREADS;
    (cores / 2).clamp(fewest.min(cores), most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_half_of_the_processor_to_others() {
        for (cores, expected) in [(1, 1), (2, 2), (4, 4), (6, 4), (8, 4), (12, 6), (16, 8), (64, 8)] {
            assert_eq!(threads(cores), expected, "{cores} cores");
        }
    }

    #[test]
    fn graphics_chips_only_count_if_they_are_used() {
        assert!(is_fast(DeviceType::Gpu, "metal", "aarch64"));
        assert!(!is_fast(DeviceType::Gpu, "metal", "x86_64"), "a Mac with an Intel processor");
        assert!(is_fast(DeviceType::Gpu, "vulkan", "x86_64") && is_fast(DeviceType::Igpu, "cuda", "aarch64"));
        assert!(!is_fast(DeviceType::Cpu, "cpu", "aarch64") && !is_fast(DeviceType::Accel, "accel", "aarch64"));
    }
}
