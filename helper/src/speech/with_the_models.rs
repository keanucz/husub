//! Tests with the real models and the Mac's own voices. Both models have to be in husub's folder.

use std::{env, fs, process::Command};

use super::*;
use crate::{config::Config, system::System};

const WAYS: [&[Model]; 2] = [&[Model::Whisper], &[Model::Parakeet, Model::Whisper]];

fn speech(needed: &'static [Model]) -> Speech {
    let config = Config::load(System::HERE, |name| env::var_os(name)).unwrap();
    Speech { needed: Some(needed), ..Speech::new(config.models()) }
}

/// Has one of the Mac's voices read a text into a file. Nothing is heard.
fn read_out(voice: &str, text: &str) -> Vec<i16> {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("speech.wav");
    let format = format!("--data-format=LEI16@{RATE}");
    let done = Command::new("/usr/bin/say").args(["-v", voice, &format, "-o"]).arg(&file).arg(text).status();
    assert!(done.unwrap().success());
    let bytes = fs::read(file).unwrap();
    let start = bytes.windows(4).position(|name| name == b"data").unwrap() + 8;
    bytes[start..].as_chunks().0.iter().map(|&pair| i16::from_le_bytes(pair)).collect()
}

/// The end of the longest silence, in seconds.
fn end_of_pause(samples: &[i16]) -> f64 {
    let quiet = |part: &[i16]| part.iter().all(|sample| sample.unsigned_abs() < 100);
    let (mut longest, mut length, mut end) = (0, 0, 0);
    for (number, part) in samples.chunks(RATE / 100).enumerate() {
        length = if quiet(part) { length + 1 } else { 0 };
        if length > longest {
            (longest, end) = (length, number + 1);
        }
    }
    end as f64 / 100.0
}

#[test]
#[ignore = "needs both speech models"]
fn hear_hungarian_and_when_it_is_spoken() {
    let samples = read_out(
        "Tünde",
        "Jó napot kívánok mindenkinek, kezdődik a mai adásunk! [[slnc 4000]] Ma nagyon szép idő van Budapesten.",
    );
    for way in WAYS {
        let mut speech = speech(way);
        speech.try_out().unwrap();
        let heard = speech.listen(&samples, "").unwrap();
        assert_eq!((heard.language.as_str(), heard.is_clear), ("hu", true), "{heard:?}");
        let [first, second] = &heard.lines[..] else { panic!("{:?}", heard.lines) };
        assert!(first.text.contains("Jó napot") && second.text.contains("Budapest"), "{first:?} {second:?}");
        assert!((second.start - end_of_pause(&samples)).abs() < 0.5, "{second:?} {}", end_of_pause(&samples));
        assert!(second.end <= samples.len() as f64 / RATE as f64);

        speech.rest();
        assert_eq!(speech.listen(&samples, "").unwrap(), heard, "it works again after a rest");
        assert!(speech.listen(&samples[..MOMENT], "hu").is_ok(), "a tenth of a second does no harm");
        let silence = speech.listen(&[0; 30 * RATE], "hu").unwrap();
        assert_eq!(silence, Heard { lines: vec![], language: "hu".into(), is_clear: false });
    }
}

#[test]
#[ignore = "needs both speech models"]
fn hear_each_language_of_a_video() {
    let english = "Good evening. The government has decided to close three schools this year, and nobody knows why. ";
    let hungarian =
        "Jó estét kívánok. A kormány úgy döntött, hogy idén három iskolát bezár, és senki sem tudja, miért. ";
    let mut samples = read_out("Daniel", &english.repeat(4));
    samples.extend(read_out("Tünde", &hungarian.repeat(5)));
    for way in WAYS {
        for usual in ["", "hu"] {
            let heard = speech(way).listen(&samples, usual).unwrap();
            assert_eq!((heard.language.as_str(), heard.is_clear), ("hu", true), "{heard:?}");
            let text: Vec<_> = heard.lines.iter().map(|line| line.text.to_lowercase()).collect();
            let text = text.join(" ");
            assert!(text.matches("three schools").count() >= 3, "{way:?} {text}");
            assert!(text.matches("három iskolát").count() >= 4, "{way:?} {text}");
        }
    }
}

/// Dice are thrown to find other words if Whisper is not sure, unless somebody forbids it.
#[test]
#[ignore = "needs both speech models"]
fn hear_the_same_in_the_same_noise() {
    let mut state = 1_u32;
    let noise: Vec<i16> = std::iter::repeat_with(|| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 20) as i16 - 2048
    })
    .take(60 * RATE)
    .collect();
    for way in WAYS {
        let mut speech = speech(way);
        let heard = speech.listen(&noise, "").unwrap();
        assert!(heard.lines.iter().all(|line| line.text.contains(char::is_alphanumeric)), "{heard:?}");
        assert_eq!((heard.language.as_str(), speech.listen(&noise, "").unwrap()), ("en", heard.clone()));
    }
}
