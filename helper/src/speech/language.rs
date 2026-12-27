//! Which language somebody speaks.

use whatlang::{Detector, Info, Lang};

use super::Line;

pub const ENGLISH: &str = "en";
/// The languages that Parakeet is good at. It also writes Maltese, but nobody here can tell that from the others, and
/// Greek, but it gets a third of the words wrong.
const LANGUAGES: [(Lang, &str); 23] = [
    (Lang::Bul, "bg"),
    (Lang::Ces, "cs"),
    (Lang::Dan, "da"),
    (Lang::Deu, "de"),
    (Lang::Eng, ENGLISH),
    (Lang::Est, "et"),
    (Lang::Fin, "fi"),
    (Lang::Fra, "fr"),
    (Lang::Hrv, "hr"),
    (Lang::Hun, "hu"),
    (Lang::Ita, "it"),
    (Lang::Lav, "lv"),
    (Lang::Lit, "lt"),
    (Lang::Nld, "nl"),
    (Lang::Pol, "pl"),
    (Lang::Por, "pt"),
    (Lang::Ron, "ro"),
    (Lang::Rus, "ru"),
    (Lang::Slk, "sk"),
    (Lang::Slv, "sl"),
    (Lang::Spa, "es"),
    (Lang::Swe, "sv"),
    (Lang::Ukr, "uk"),
];
/// This many Greek letters are words. In other languages Parakeet wrote two at most, as signs.
const GREEK_WORDS: usize = 5;
/// The text is looked at in pieces of this many letters. In 1,020 of them the detector was sure, and always right.
const ENOUGH: usize = 100;
/// Fewer letters than this say nothing about a language. Whisper makes some words up when there is only music.
const FEW: usize = 40;
/// But a single line with this many shows that it is not in English. The detector was only wrong about 4 of 12,000
/// English ones. It was sure of 719 out of 839 Hungarian ones, and of nearly all if it was told to expect Hungarian.
const ENOUGH_ALONE: usize = 20;

/// Whether Parakeet is good at this language.
pub fn is_easy(language: &str) -> bool {
    LANGUAGES.iter().any(|&(_, code)| code == language)
}

/// Whether some of it is in Greek.
pub fn has_greek(lines: &[Line]) -> bool {
    let letters = lines.iter().flat_map(|line| line.text.chars());
    letters.filter(|letter| ('\u{370}'..='\u{3ff}').contains(letter)).count() >= GREEK_WORDS
}

/// The languages that the lines are surely in, and how many letters are in each. English is left out if another one hides
/// between the lines. `usual` is the one to expect, or "".
pub fn of_text(lines: &[Line], usual: &str) -> Vec<(&'static str, usize)> {
    let any = detector(|_| true);
    let mut pieces = vec![(String::new(), 0)];
    let length = |line: &Line| line.text.chars().count();
    let mut left: usize = lines.iter().map(length).sum();
    for line in lines {
        // If what is left is not enough for a piece of its own, it belongs to this one.
        if left >= ENOUGH && pieces.last().is_some_and(|(_, letters)| *letters >= ENOUGH) {
            pieces.push((String::new(), 0));
        }
        if let Some((text, letters)) = pieces.last_mut() {
            *text += &line.text;
            *text += "\n";
            *letters += length(line);
        }
        left -= length(line);
    }
    let found = pieces.iter().filter_map(|(text, letters)| Some((surely(&any, text)?, *letters)));
    let found: Vec<_> = found.collect();
    if found.is_empty() || found.iter().any(|&(language, _)| language != ENGLISH) {
        return found;
    }
    // Together with the English ones around it, a sentence in another language looks like English too.
    let one_of_two = detector(|language| language == usual || language == ENGLISH);
    let alone = lines.iter().map(|line| (line.text.as_str(), length(line)));
    let foreign = alone.filter(|&(_, letters)| letters >= ENOUGH_ALONE).filter_map(|(text, letters)| {
        let language = surely(&any, text).or_else(|| surely(&one_of_two, text))?;
        (language != ENGLISH).then_some((language, letters))
    });
    let foreign: Vec<_> = foreign.collect();
    if foreign.is_empty() { found } else { foreign }
}

/// Knows some of the languages. The fewer there are, the more often it is sure.
fn detector(is_possible: impl Fn(&str) -> bool) -> Detector {
    let possible = LANGUAGES.iter().filter(|(_, code)| is_possible(code));
    Detector::with_allowlist(possible.map(|&(language, _)| language).collect())
}

fn surely(detector: &Detector, text: &str) -> Option<&'static str> {
    let found = detector.detect(text).filter(Info::is_reliable)?;
    LANGUAGES.iter().find(|(language, _)| *language == found.lang()).map(|&(_, code)| code)
}

/// The language that counts for all of it, and whether that is clear. `heard` says how many letters are in which one.
/// English is the last choice, because lines that are taken for English are not translated: even a few words in the usual
/// language count for more.
pub fn choose<'a>(heard: &[(&'a str, usize)], usual: &'a str) -> (&'a str, bool) {
    let letters = |language: &str| {
        heard.iter().filter(|(other, _)| *other == language).map(|(_, letters)| letters).sum::<usize>()
    };
    let is_clear = |language: &&str| letters(language) >= FEW;
    let is_spoken = |language: &&str| letters(language) > 0;
    let is_foreign = |language: &&str| !language.is_empty() && *language != ENGLISH;
    let usual = Some(usual).filter(is_foreign);
    let languages = heard.iter().map(|&(language, _)| language);
    let foreign = languages.filter(is_foreign).filter(is_spoken).max_by_key(|language| letters(language));
    let clear = usual.filter(is_clear).or(foreign.filter(is_clear)).or(usual.filter(is_spoken));
    let guess = usual.or(foreign).unwrap_or(ENGLISH);
    let language = clear.or(Some(ENGLISH).filter(is_clear)).unwrap_or(guess);
    (language, is_clear(&language))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUNGARIAN: &str = "Uniós csatlakozásunk óta még soha nem tudtunk annyi forrást kiharcolni magunknak.";
    const EXAMPLE: &str = "The government has decided to close three schools this year, and nobody knows why.";

    fn lines(texts: &[&str]) -> Vec<Line> {
        texts.iter().map(|&text| Line { start: 0.0, end: 1.0, text: text.into() }).collect()
    }

    /// The language of a text.
    fn found(texts: &[&str], usual: &str) -> String {
        choose(&of_text(&lines(texts), usual), usual).0.into()
    }

    #[test]
    fn a_text_shows_its_languages() {
        let both = of_text(&lines(&[HUNGARIAN, HUNGARIAN, EXAMPLE, EXAMPLE]), "");
        let letters = |text: &str| 2 * text.chars().count();
        assert_eq!(both, [("hu", letters(HUNGARIAN)), ("en", letters(EXAMPLE))]);
    }

    /// Together with the ones around it, it looks like English.
    #[test]
    fn one_sentence_in_another_language_is_found_between_english_ones() {
        for usual in ["", "en", "hu", "de", "ja"] {
            assert_eq!(found(&[HUNGARIAN, EXAMPLE, "Okay.", EXAMPLE, EXAMPLE], usual), "hu", "{usual}");
        }
        let short = "Szerintem ez nagyon rossz döntés volt.";
        for texts in [[short, EXAMPLE, EXAMPLE], [EXAMPLE, short, EXAMPLE], [EXAMPLE, EXAMPLE, short]] {
            let found = of_text(&lines(&texts), "");
            assert_eq!(choose(&found, ""), ("hu", false), "but a short one does not decide about the video");
        }
        assert_eq!(found(&["Nem tudom, majd meglátjuk.", EXAMPLE], "hu"), "hu", "the usual one is easier to find");
        assert_eq!(found(&["Nem tudom, majd meglátjuk.", EXAMPLE], ""), "en");
    }

    #[test]
    fn nothing_else_is_taken_for_the_usual_language() {
        for usual in ["", "en", "hu", "de", "el", "ja"] {
            assert_eq!(found(&[EXAMPLE, "Szia!", EXAMPLE], usual), "en", "{usual}");
        }
        let italian = "Buonasera a tutti, oggi parliamo della storia della nostra città e della sua gente.";
        assert_eq!(found(&[italian, italian], "hu"), "it");
    }

    #[test]
    fn a_few_words_show_nothing() {
        assert!(of_text(&lines(&["Oké."]), "hu").is_empty());
        assert!(of_text(&[], "hu").is_empty());
    }

    #[test]
    fn some_languages_are_too_hard_for_the_small_model() {
        assert!(is_easy("hu") && is_easy("en") && is_easy("uk"));
        assert!(!is_easy("tr") && !is_easy("el") && !is_easy(""));
    }

    #[test]
    fn greek_is_seen_wherever_it_is() {
        assert!(has_greek(&lines(&[HUNGARIAN, "Καλημέρα σας, πώς είστε σήμερα;", HUNGARIAN])));
        assert!(!has_greek(&lines(&[HUNGARIAN, "A β-karotin és az Ω jele.", EXAMPLE])), "a few letters are only signs");
    }

    #[test]
    fn the_usual_language_wins_if_it_is_spoken_at_all() {
        assert_eq!(choose(&[("en", 900), ("hu", 60)], "hu"), ("hu", true));
        assert_eq!(choose(&[("en", 82), ("ja", 15)], "ja"), ("ja", false), "15 letters can be a whole sentence");
        assert_eq!(choose(&[("it", 500), ("it", 400)], "hu"), ("it", true), "but not if it is not");
        assert_eq!(choose(&[("it", 500), ("hu", 5)], "hu"), ("it", true), "somebody translates it anyway");
    }

    #[test]
    fn the_language_with_the_most_letters_comes_next() {
        assert_eq!(choose(&[("nn", 50), ("hu", 300), ("nn", 60)], ""), ("hu", true));
    }

    #[test]
    fn english_is_the_last_choice() {
        assert_eq!(choose(&[("en", 900), ("hu", 60)], ""), ("hu", true));
        assert_eq!(choose(&[("en", 900), ("hu", 60)], "en"), ("hu", true), "even if an older version noted it down");
        assert_eq!(choose(&[("en", 900)], "hu"), ("en", true));
    }

    #[test]
    fn a_few_words_only_count_if_nothing_better_is_known() {
        assert_eq!(choose(&[("en", 10)], "hu"), ("hu", false));
        assert_eq!(choose(&[("en", 10), ("nn", 27)], ""), ("nn", false));
        assert_eq!(choose(&[("en", 900), ("nn", 27)], ""), ("en", true));
        assert_eq!(choose(&[("en", 13), ("ja", 0)], ""), ("en", false), "nothing is left of what it said");
        assert_eq!(choose(&[("en", 82), ("hu", 0)], "hu"), ("en", true));
        assert_eq!(choose(&[], ""), ("en", false));
        assert_eq!(choose(&[], "hu"), ("hu", false));
    }
}
