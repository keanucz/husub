//! One subtitle line, and the .srt file format.

use serde::{Deserialize, Serialize, Serializer};

/// Times are in seconds from the start of the video. The short names are what the saved files have always used.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Cue {
    #[serde(rename = "s", serialize_with = "hundredths")]
    pub start: f64,
    #[serde(rename = "e", serialize_with = "hundredths")]
    pub end: f64,
    #[serde(rename = "t")]
    pub text: String,
    /// What was said, in the original language.
    #[serde(rename = "o", default)]
    pub source: String,
}

fn hundredths<S: Serializer>(seconds: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_f64((seconds * 100.0).round() / 100.0)
}

/// The lines as an .srt file, in the order they are spoken.
pub fn to_srt<'a>(cues: impl IntoIterator<Item = &'a Cue>) -> String {
    let mut cues: Vec<_> = cues.into_iter().collect();
    cues.sort_by(|a, b| a.start.total_cmp(&b.start));
    let block = |(index, cue): (usize, &Cue)| {
        format!("{}\n{} --> {}\n{}\n", index + 1, stamp(cue.start), stamp(cue.end), cue.text)
    };
    cues.into_iter().enumerate().map(block).collect::<Vec<_>>().join("\n")
}

fn stamp(seconds: f64) -> String {
    let millis = (seconds * 1000.0).round() as u64;
    let (hours, minutes, whole) = (millis / 3_600_000, millis / 60_000 % 60, millis / 1000 % 60);
    format!("{hours:02}:{minutes:02}:{whole:02},{:03}", millis % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: f64, end: f64, text: &str) -> Cue {
        Cue { start, end, text: text.into(), source: String::new() }
    }

    #[test]
    fn writes_srt_in_order_with_its_own_kind_of_times() {
        let srt = to_srt(&[cue(3661.5, 3663.25, "Second"), cue(0.0, 2.0, "First")]);
        assert_eq!(srt, "1\n00:00:00,000 --> 00:00:02,000\nFirst\n\n2\n01:01:01,500 --> 01:01:03,250\nSecond\n");
    }

    #[test]
    fn reads_lines_saved_by_the_first_version() {
        let old: Cue = serde_json::from_str(r#"{"s":0.18,"e":7.54,"t":"Hi","o":"Szia"}"#).unwrap();
        assert_eq!(old, Cue { start: 0.18, end: 7.54, text: "Hi".into(), source: "Szia".into() });
    }
}
