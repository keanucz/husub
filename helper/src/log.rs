//! What husub has to say. Unlike `println!` and `eprintln!`, nothing here ends the program if it cannot be written, for
//! instance because the disk is full or because nobody reads on.

use std::{
    fmt::Display,
    io::{self, Write},
};

/// For whoever looks into a problem. It ends up in the log, or in the terminal if husub was started there.
pub fn note(text: impl Display) {
    writeln!(io::stderr(), "{}", harmless(&text.to_string())).ok();
}

/// For somebody who has asked for it in a terminal.
pub fn say(text: impl Display) {
    writeln!(io::stdout(), "{}", harmless(&text.to_string())).ok();
}

/// Without control characters, which could make a terminal do things. Some of the words come from other people, such as
/// the complaints of a server.
fn harmless(text: &str) -> String {
    text.chars().filter(|letter| !letter.is_control() || matches!(letter, '\n' | '\t')).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_else_decides_what_a_terminal_does() {
        let (title, shown) = ("\u{1b}[2J\u{1b}]0;Mine\u{7}Híradó\r\u{9b}31m", "[2J]0;MineHíradó31m");
        assert_eq!(harmless(title), shown);
        assert_eq!(harmless("one\n\ttwo"), "one\n\ttwo");
    }
}
