//! What the words after `husub` ask for.

use std::path::{Path, PathBuf};

use crate::{
    settings::{Address, By, Choice, Model},
    system::System,
    video::VideoId,
};

pub const HELP: &str = "husub makes English subtitles for YouTube videos. The browser extension starts it by itself.

  husub install                        get it ready for the browsers here, or update it
  husub sub <link or id> [-o <file>]   write the subtitles of one video to an .srt file
  husub translator [<who>]             see who can translate, or choose somebody else
  husub check                          see whether everything it needs is here
  husub remove                         undo the installation, but keep the subtitles it made";
/// Stands under the list of everybody who can translate.
pub const CHOOSING: &str =
    "The one with the star translates now. If it cannot, the one with the next number takes over.
To choose another one, add it to the command:

  husub translator codex
  husub translator claude you@work.example   one of several Claude accounts
  husub translator ollama gemma4:12b
  husub translator localhost:1234            the address of a server, such as LM Studio or llama.cpp
  husub translator claude --only             with nobody to take over";

#[derive(Debug, PartialEq)]
pub enum Task {
    /// Talk to the browser that started us.
    Serve,
    Subtitle {
        video: VideoId,
        file: PathBuf,
    },
    /// Show who can translate.
    Translators,
    TranslateWith {
        choice: Choice,
        /// Which Claude account, by its address or by its folder.
        account: Option<String>,
        /// Whether nobody may take over.
        only: bool,
    },
    UseServer {
        address: Address,
        model: Option<Model>,
        /// The key itself is asked for, because everybody on this computer can see the words a program is started with.
        has_key: bool,
        only: bool,
    },
    Check,
    Install,
    Remove,
}

pub fn task(words: &[&str]) -> Option<Task> {
    match *words {
        // Chrome gives the address of the extension, and Firefox the file that describes us to it.
        [from, ..] if from.starts_with("chrome-extension://") || from.ends_with(".json") => Some(Task::Serve),
        ["sub", video] => {
            let video = VideoId::find(video)?;
            Some(Task::Subtitle { file: format!("{}.en.srt", video.as_str()).into(), video })
        }
        ["sub", video, "-o", file] => Some(Task::Subtitle { video: VideoId::find(video)?, file: file.into() }),
        ["translator"] => Some(Task::Translators),
        ["translator", ref words @ ..] => translator(words),
        ["check"] => Some(Task::Check),
        ["install"] => Some(Task::Install),
        ["remove"] => Some(Task::Remove),
        _ => None,
    }
}

/// Somebody else to translate: a name or the address of a server, and a model if it should not be the usual one.
fn translator(words: &[&str]) -> Option<Task> {
    let (options, who): (Vec<&str>, Vec<&str>) = words.iter().partition(|word| ["--key", "--only"].contains(word));
    let [has_key, only] = ["--key", "--only"].map(|option| options.contains(&option));
    let (who, account, model) = match who[..] {
        [who, account] if is_account(who, account) => (who, Some(account.to_owned()), None),
        [who, account, model] if is_account(who, account) => (who, Some(account.to_owned()), Some(model)),
        [who] => (who, None, None),
        [who, model] => (who, None, Some(model)),
        _ => return None,
    };
    let model = model.map(|model| Model::try_from(model.to_owned())).transpose().ok()?;
    if let Some(by) = By::from_word(who) {
        let choice = Choice::new(by, model.unwrap_or_default());
        return (!has_key).then_some(Task::TranslateWith { choice, account, only });
    }
    // A name that was only misspelt is no address.
    let address = Address::try_from(who.to_owned()).ok().filter(|_| who.contains(['.', ':']))?;
    Some(Task::UseServer { address, model, has_key, only })
}

/// Whether the word after somebody's name is one of their accounts and not a model: an e-mail address, or a folder.
fn is_account(who: &str, word: &str) -> bool {
    By::from_word(who) == Some(By::Claude) && word.contains(['@', '/', '\\'])
}

/// What to type in a terminal to start `program` with these words. No terminal finds husub by its name alone.
pub fn typed(system: System, program: &Path, words: &str) -> String {
    let program = program.display().to_string();
    let plain = if system == System::Windows { r"\/:._-" } else { "/:._-" };
    if program.chars().all(|letter| letter.is_alphanumeric() || plain.contains(letter)) {
        return format!("{program} {words}");
    }
    match system {
        // Without the "&", PowerShell would only repeat what is in the quotes.
        System::Windows => format!("& \"{program}\" {words}"),
        _ => format!("'{}' {words}", program.replace('\'', r"'\''")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(name: &str) -> Model {
        Model::try_from(name.to_owned()).unwrap()
    }

    fn address(text: &str) -> Address {
        Address::try_from(text.to_owned()).unwrap()
    }

    #[test]
    fn knows_when_a_browser_starts_it() {
        for words in [
            &["chrome-extension://abcdefghijklmnopabcdefghijklmnop/"][..],
            &["chrome-extension://abcdefghijklmnopabcdefghijklmnop/", "--parent-window=1234"],
            &["/Users/me/Library/x/local.husub.json", "husub@local"],
            &[r"C:\Users\me\AppData\Local\husub\hosts\firefox.json", "husub@local"],
        ] {
            assert_eq!(task(words), Some(Task::Serve));
        }
    }

    #[test]
    fn understands_which_video_it_should_subtitle() {
        let video = VideoId::find("abcDEF12_-x").unwrap();
        let link = "https://youtu.be/abcDEF12_-x";
        let file = |name: &str| Some(Task::Subtitle { video: video.clone(), file: name.into() });
        assert_eq!(task(&["sub", link]), file("abcDEF12_-x.en.srt"));
        assert_eq!(task(&["sub", link, "-o", "film.srt"]), file("film.srt"));
        for wrong in [&["sub"][..], &["sub", "nonsense"], &["sub", link, "-o"], &["sub", link, "film.srt"]] {
            assert_eq!(task(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn understands_the_small_words() {
        for (word, meant) in [("install", Task::Install), ("remove", Task::Remove), ("check", Task::Check)] {
            assert_eq!(task(&[word]), Some(meant));
            assert_eq!(task(&[word, "it"]), None);
            assert!(HELP.contains(&format!("\n  husub {word} ")), "{word}");
        }
        assert_eq!((task(&[]), task(&["help"])), (None, None));
    }

    #[test]
    fn understands_who_should_translate() {
        assert_eq!(task(&["translator"]), Some(Task::Translators));
        for (words, by, name) in [
            (&["translator", "claude"][..], By::Claude, ""),
            (&["translator", "codex", "gpt-5.6"], By::Codex, "gpt-5.6"),
            (&["translator", "antigravity"], By::Antigravity, ""),
            (&["translator", "ollama", "gemma4:12b-mlx"], By::Ollama, "gemma4:12b-mlx"),
        ] {
            let choice = Choice::new(by, model(name));
            let with = |only| Some(Task::TranslateWith { choice: choice.clone(), account: None, only });
            assert_eq!(task(words), with(false), "{words:?}");
            let words = [words, &["--only"]].concat();
            assert_eq!(task(&words), with(true), "{words:?}");
        }
    }

    #[test]
    fn understands_which_claude_account_is_meant() {
        for (words, account, name) in [
            (&["me@work.example"][..], Some("me@work.example"), ""),
            (&["~/.claude-work", "sonnet"], Some("~/.claude-work"), "sonnet"),
            (&[r"C:\Users\me\.claude-work"], Some(r"C:\Users\me\.claude-work"), ""),
            (&["sonnet"], None, "sonnet"),
        ] {
            let words = [&["translator", "claude"], words].concat();
            let account = account.map(str::to_owned);
            let choice = Choice::new(By::Claude, model(name));
            assert_eq!(task(&words), Some(Task::TranslateWith { choice, account, only: false }), "{words:?}");
        }
        for wrong in [&["claude", "sonnet", "opus"][..], &["claude", "me@work.example", "sonnet", "opus"]] {
            assert_eq!(task(&[&["translator"], wrong].concat()), None, "{wrong:?}");
        }
        let words = ["translator", "ollama", "hf.co/somebody/model"];
        let choice = Choice::new(By::Ollama, model("hf.co/somebody/model"));
        assert_eq!(task(&words), Some(Task::TranslateWith { choice, account: None, only: false }));
    }

    #[test]
    fn understands_the_address_of_a_server() {
        let qwen = || Some(model("qwen3:32b"));
        for (words, model, has_key, only) in [
            (&["translator", "localhost:1234"][..], None, false, false),
            (&["translator", "http://localhost:1234/v1", "qwen3:32b"], qwen(), false, false),
            (&["translator", "localhost:1234", "--key"], None, true, false),
            (&["translator", "localhost:1234", "qwen3:32b", "--key"], qwen(), true, false),
            (&["translator", "localhost:1234", "--only"], None, false, true),
            (&["translator", "localhost:1234", "qwen3:32b", "--only", "--key"], qwen(), true, true),
        ] {
            let address = address("http://localhost:1234/v1");
            assert_eq!(task(words), Some(Task::UseServer { address, model, has_key, only }), "{words:?}");
        }
    }

    #[test]
    fn says_what_to_type_to_start_it_again() {
        let mac = "/Users/me/Library/Application Support/husub/bin/husub";
        let windows = r"C:\Users\Ann Lee\AppData\Local\husub\bin\husub.exe";
        for (system, program, expected) in [
            (System::Mac, mac, "'/Users/me/Library/Application Support/husub/bin/husub' check"),
            (System::Linux, "./husub", "./husub check"),
            (System::Linux, "/home/o'neill/husub", r"'/home/o'\''neill/husub' check"),
            // What PowerShell wants. It would only repeat the path otherwise.
            (System::Windows, windows, r#"& "C:\Users\Ann Lee\AppData\Local\husub\bin\husub.exe" check"#),
            (System::Windows, r"C:\husub\husub.exe", r"C:\husub\husub.exe check"),
        ] {
            assert_eq!(typed(system, Path::new(program), "check"), expected);
        }
    }

    #[test]
    fn does_not_take_a_slip_of_the_keyboard_for_a_server_or_a_model() {
        for wrong in [
            &["translator", "cluade"][..],
            &["translator", "server"],
            &["translator", "file:///etc/hosts"],
            &["translator", "codex", "--key"],
            &["translator", "codex", "--yolo"],
            &["translator", "ollama", "gemma4", "qwen3"],
            &["translator", "--key"],
            &["translator", "--only"],
            &["translator", "claude", "--Only"],
        ] {
            assert_eq!(task(wrong), None, "{wrong:?}");
        }
    }
}
