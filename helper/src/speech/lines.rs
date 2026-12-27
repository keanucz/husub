//! Lines that somebody can read: out of single words, and from the moment when they are spoken.

use super::Line;
use crate::youtube::RATE;

/// A line ends where somebody says nothing for this many seconds.
const PAUSE: f64 = 0.7;
/// The most seconds and the most letters in one line.
const LONGEST: f64 = 6.5;
const WIDEST: usize = 84;
/// Nobody can read a line that is gone after less than this many seconds.
const SHORTEST: f64 = 1.0;
/// Loudness is compared in steps of a tenth of a second.
const STEP: usize = RATE / 10;
/// As long as the sound has less than this share of the line's usual power, nobody is speaking yet.
const QUIET: f64 = 0.03;
/// Anything quieter than this (-50 dB) cannot be speech, but Whisper still makes something up.
const SILENCE: u16 = 100;

/// Puts words together to lines, whole sentences if they are not too long.
pub fn from_words(words: &[Line]) -> Vec<Line> {
    let sentences = words.chunk_by(|word, next| next.start - word.end < PAUSE && !is_end(word, next));
    sentences.flat_map(cut).fold(Vec::new(), |mut lines, line| {
        let is_short = |line: &Line| line.end - line.start < SHORTEST;
        let before = lines.last_mut().filter(|before| line.start - before.end < PAUSE);
        match before.map(|before| (joined(&[before.clone(), line.clone()]), before)) {
            Some((both, before)) if fits(&both) && (is_short(before) || is_short(&line)) => *before = both,
            _ => lines.push(line),
        }
        lines
    })
}

/// Gives everybody enough time to read each line, as far as there is room. The sound lasts for so many `seconds`.
pub fn readable(lines: Vec<Line>, seconds: f64) -> Vec<Line> {
    let shortest = SHORTEST.min(seconds / lines.len() as f64);
    let starts = lines.iter().skip(1).map(|next| next.start).chain([seconds]);
    // All the lines after it need their time as well before the sound is over.
    let after = (0..lines.len()).rev().map(|count| count as f64 * shortest);
    let limits: Vec<_> = starts.zip(after).map(|(start, after)| start.min(seconds - after)).collect();
    let mut before = 0.0;
    let stretched = |(line, limit): (Line, f64)| {
        let end = line.end.max(line.start + shortest).min(limit);
        let start = line.start.min(end - shortest).max(before);
        before = end;
        Line { start, end, ..line }
    };
    lines.into_iter().zip(limits).map(stretched).collect()
}

/// Whether a sentence ends with this word. There is a full stop in the middle of some: "Ma december 25. napja van."
fn is_end(word: &Line, next: &Line) -> bool {
    let word = word.text.trim_end_matches(['"', '\'', '”', '’', '»', ')', ']']);
    word.ends_with(['.', '?', '!', '…']) && !next.text.starts_with(char::is_lowercase)
}

/// Cuts a sentence into lines that fit.
fn cut(words: &[Line]) -> Vec<Line> {
    let line = joined(words);
    let places = 1..words.len();
    let best = places.max_by(|&one, &other| quality(words, one).total_cmp(&quality(words, other)));
    match best.filter(|_| !fits(&line)).map(|place| words.split_at(place)) {
        Some((before, after)) => [cut(before), cut(after)].concat(),
        None => vec![line],
    }
}

/// How good it would be to cut before the word with this number: in the middle, after a comma or in a short pause.
fn quality(words: &[Line], place: usize) -> f64 {
    let (before, after) = words.split_at(place);
    let letters = |words: &[Line]| words.iter().map(|word| word.text.chars().count() + 1).sum::<usize>() as f64;
    let balance = 1.0 - (2.0 * letters(before) / letters(words) - 1.0).abs();
    let last = &before[place - 1];
    let comma = if last.text.ends_with([',', ';', ':', '-', '–']) { 0.5 } else { 0.0 };
    balance + comma + (after[0].start - last.end)
}

fn fits(line: &Line) -> bool {
    line.end - line.start <= LONGEST && line.text.chars().count() <= WIDEST
}

fn joined(parts: &[Line]) -> Line {
    let texts: Vec<_> = parts.iter().map(|part| part.text.as_str()).collect();
    let time = |part: Option<&Line>, time: fn(&Line) -> f64| part.map(time).unwrap_or_default();
    Line {
        start: time(parts.first(), |part| part.start),
        end: time(parts.last(), |part| part.end),
        text: texts.join(" "),
    }
}

/// Lets a line of Whisper's start when it can be heard, because many start in the pause before it. None if there is
/// nothing to hear at all.
pub fn heard(line: Line, samples: &[i16]) -> Option<Line> {
    let place = |seconds: f64| ((seconds * RATE as f64) as usize).min(samples.len());
    let sound = samples.get(place(line.start)..place(line.end))?;
    // When it hears noise, it also writes lines such as "." or "¶¶".
    let says_something = line.text.contains(char::is_alphanumeric);
    if !says_something || sound.iter().all(|sample| sample.unsigned_abs() < SILENCE) {
        return None;
    }
    let power = |sound: &[i16]| sound.iter().map(|&sample| f64::from(sample).powi(2)).sum::<f64>() / sound.len() as f64;
    let quiet = sound.chunks(STEP).take_while(|step| power(step) < QUIET * power(sound)).count();
    // One step earlier, so that the first sound of the word is not missed.
    let start = line.start + (quiet.saturating_sub(1) * STEP) as f64 / RATE as f64;
    let end = line.end.min(samples.len() as f64 / RATE as f64);
    Some(Line { start: start.min(end - SHORTEST).max(line.start), end, ..line })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words of half a second, one after the other. A number with a tilde is a pause of that many seconds.
    fn words(text: &str) -> Vec<Line> {
        let mut now = 0.0;
        let mut words = Vec::new();
        for word in text.split(' ') {
            match word.strip_prefix('~') {
                Some(pause) => now += pause.parse::<f64>().unwrap(),
                None => {
                    words.push(Line { start: now, end: now + 0.5, text: word.into() });
                    now += 0.5;
                }
            }
        }
        words
    }

    fn texts(text: &str) -> Vec<String> {
        from_words(&words(text)).into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn a_line_is_a_sentence() {
        let lines = from_words(&words("Jó estét kívánok! Hogy van ma? Én jól…"));
        let times: Vec<_> = lines.iter().map(|line| (line.start, line.end)).collect();
        assert_eq!(times, [(0.0, 1.5), (1.5, 3.0), (3.0, 4.0)]);
        assert_eq!(lines[1].text, "Hogy van ma?");
        assert!(from_words(&[]).is_empty());
    }

    #[test]
    fn a_full_stop_in_the_middle_of_a_sentence_does_not_end_it() {
        assert_eq!(texts("Ma december 25. napja van. Boldog karácsonyt mindenkinek!").len(), 2);
        assert_eq!(
            texts("Azt mondta: „Gyere ide!” Aztán elment innen."),
            ["Azt mondta: „Gyere ide!”", "Aztán elment innen."]
        );
    }

    #[test]
    fn a_line_also_ends_where_somebody_pauses() {
        assert_eq!(texts("és akkor azt ~0.8 mondta nekem hogy"), ["és akkor azt", "mondta nekem hogy"]);
        assert_eq!(texts("és akkor azt ~0.6 mondta nekem hogy").len(), 1);
    }

    #[test]
    fn a_long_sentence_is_cut_where_it_hurts_least() {
        let comma = "Amikor tegnap este végre hazaértem a munkából, már senki sem volt ott a házban.";
        assert_eq!(
            texts(comma),
            ["Amikor tegnap este végre hazaértem a munkából,", "már senki sem volt ott a házban."],
            "after a comma"
        );
        let pause = "Amikor tegnap este végre hazaértem ~0.4 a munkából akkor már senki sem volt ott a házban.";
        assert!(texts(pause)[0].ends_with("hazaértem"), "{:?}", texts(pause));
    }

    #[test]
    fn no_line_is_too_long_and_no_word_gets_lost() {
        let text = "nagyon hosszú szöveg amelyben egyetlen írásjel sincs ".repeat(12);
        let lines = from_words(&words(text.trim()));
        for line in &lines {
            assert!(line.end - line.start <= LONGEST && line.text.chars().count() <= WIDEST, "{line:?}");
        }
        let all: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(all.join(" "), text.trim());
        // There is nowhere to cut a single word.
        assert_eq!(texts(&"a".repeat(100)).len(), 1);
    }

    #[test]
    fn very_short_sentences_share_a_line() {
        assert_eq!(
            texts("Igen. Persze. Akkor most induljunk el gyorsan."),
            ["Igen. Persze.", "Akkor most induljunk el gyorsan."]
        );
        assert_eq!(texts("Igen. ~2 Akkor most induljunk el gyorsan.").len(), 2, "but not across a pause");
    }

    /// The times of the lines, once they can be read.
    fn times(lines: &[(f64, f64)], seconds: f64) -> Vec<(f64, f64)> {
        let lines = lines.iter().map(|&(start, end)| line(start, end)).collect();
        readable(lines, seconds).into_iter().map(|line| (line.start, line.end)).collect()
    }

    #[test]
    fn a_short_line_stays_until_somebody_can_have_read_it() {
        assert_eq!(times(&[(2.0, 2.0), (8.0, 8.3), (10.0, 14.0)], 60.0), [(2.0, 3.0), (8.0, 9.0), (10.0, 14.0)]);
        assert_eq!(times(&[(2.0, 2.2), (2.5, 4.0)], 60.0), [(1.5, 2.5), (2.5, 4.0)], "or comes earlier");
        assert_eq!(times(&[(0.0, 1.8), (2.0, 2.2), (2.5, 4.0)], 60.0)[1], (1.8, 2.5), "as far as there is room");
        assert_eq!(times(&[(0.1, 0.2), (0.3, 4.0)], 60.0)[0], (0.0, 0.3));
    }

    /// Parakeet can hear the last word a little longer than the sound lasts.
    #[test]
    fn no_line_lasts_longer_than_the_sound() {
        assert_eq!(times(&[(3.0, 12.4)], 12.0), [(3.0, 12.0)]);
        assert_eq!(times(&[(9.0, 10.5), (11.96, 12.12)], 12.0), [(9.0, 10.5), (11.0, 12.0)]);
        assert_eq!(times(&[], 12.0), []);
    }

    #[test]
    fn several_short_lines_share_the_end_of_the_sound() {
        assert_eq!(times(&[(8.9, 9.0), (9.9, 10.1)], 10.0), [(8.0, 9.0), (9.0, 10.0)]);
        assert_eq!(times(&[(2.0, 9.8), (9.9, 10.1)], 10.0), [(2.0, 9.0), (9.0, 10.0)]);
        assert_eq!(times(&[(0.0, 0.1), (0.8, 0.9), (1.4, 1.6)], 1.5), [(0.0, 0.5), (0.5, 1.0), (1.0, 1.5)]);
    }

    /// Sound with one loudness for each tenth of a second.
    fn sound(steps: &[(usize, i16)]) -> Vec<i16> {
        steps.iter().flat_map(|&(count, loudness)| vec![loudness; count * STEP]).collect()
    }

    fn line(start: f64, end: f64) -> Line {
        Line { start, end, text: "Szia".into() }
    }

    #[test]
    fn a_line_starts_just_before_it_can_be_heard() {
        let samples = sound(&[(10, 9000), (15, 300), (25, 8000)]);
        let found = heard(line(1.0, 5.0), &samples).unwrap();
        assert!((found.start - 2.4).abs() < 0.01 && found.end == 5.0, "{found:?}");
        let already = heard(line(3.0, 5.0), &samples).unwrap();
        assert_eq!(already, line(3.0, 5.0), "it stays where it is if somebody is speaking already");
    }

    #[test]
    fn a_line_stays_long_enough_to_read() {
        let samples = sound(&[(48, 200), (2, 9000)]);
        assert_eq!(heard(line(0.0, 5.0), &samples).unwrap().start, 4.0);
        assert_eq!(heard(line(4.5, 5.0), &samples).unwrap().start, 4.5, "and never starts earlier than it did");
    }

    #[test]
    fn nothing_can_be_said_in_silence() {
        assert_eq!(heard(line(0.0, 2.0), &sound(&[(20, 90), (20, 9000)])), None);
        assert_eq!(heard(line(3.0, 4.0), &sound(&[(20, 9000)])), None, "or after the end");
        assert_eq!(heard(Line { text: String::new(), ..line(0.0, 2.0) }, &sound(&[(20, 9000)])), None);
    }

    /// Whisper writes such lines when it hears noise or music.
    #[test]
    fn a_line_without_a_word_says_nothing() {
        let sound = sound(&[(20, 9000)]);
        let line = |text: &str| Line { text: text.into(), ..line(0.0, 2.0) };
        for text in [".", "¶¶", "♪♪♪", "...", "- -"] {
            assert_eq!(heard(line(text), &sound), None, "{text}");
        }
        for text in ["♪ Szia ♪", "3.", "はい。"] {
            assert_eq!(heard(line(text), &sound), Some(line(text)));
        }
    }

    #[test]
    fn a_line_ends_with_the_sound() {
        assert_eq!(heard(line(1.0, 30.0), &sound(&[(25, 9000)])), Some(line(1.0, 2.5)));
    }
}
