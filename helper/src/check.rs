//! Finding out whether husub can work, for people in a terminal.

use std::{env, io::read_to_string, path::Path, sync::Arc, time::Duration};

use anyhow::{Result, ensure};

use crate::{
    command_line::typed,
    config::Config,
    log::say,
    programs::Programs,
    settings::Settings,
    speech::Speech,
    system::System,
    translate::{Translator, short},
};

/// How long a program may take to say which version it is. The first time, a virus scanner may want to look at it.
const PATIENCE: Duration = Duration::from_secs(60);
const EXAMPLE: &str = "Jó estét kívánok!";

/// A program that the sound needs.
struct Needed {
    name: &'static str,
    /// What makes it say its version and nothing else.
    version: &'static str,
    winget: &'static str,
    /// Where people with Linux get it.
    linux: &'static str,
}

const NEEDED: [Needed; 3] = [
    Needed {
        name: "yt-dlp",
        version: "--version",
        winget: "yt-dlp.yt-dlp",
        linux: "https://github.com/yt-dlp/yt-dlp/wiki/Installation (YouTube often refuses the older one that comes with \
            the system)",
    },
    Needed {
        name: "ffmpeg",
        version: "-version",
        winget: "yt-dlp.FFmpeg",
        linux: "comes with the system, for instance: sudo apt install ffmpeg",
    },
    // For the riddles that YouTube gives to yt-dlp.
    Needed { name: "deno", version: "--version", winget: "DenoLand.Deno", linux: "https://deno.com" },
];

/// Says what is missing.
pub fn check(config: &Config, programs: &Arc<Programs>) -> Result<()> {
    let is_ready = NEEDED.map(|needed| tell(needed.try_out(programs)));
    say("speech model: trying it out, which can take a few minutes without a fast graphics chip");
    let speech = Speech::new(config.models()).try_out();
    let can_listen = tell(speech.map(|()| "speech model: ready".to_owned()));
    let can_translate = tell(try_translator(config, programs));
    let missing: Vec<_> =
        NEEDED.iter().map(|needed| needed.name).filter(|name| programs.find(name).is_none()).collect();
    if !can_translate {
        let husub = env::args_os().next().unwrap_or_else(|| "husub".into());
        let words = typed(config.account.system, Path::new(&husub), "translator");
        say(format_args!("\nTo see who else can translate: {words}"));
    }
    if !missing.is_empty() {
        say(format_args!("\n{}", advice(config.account.system, &missing)));
    }
    ensure!(can_listen && can_translate && !is_ready.contains(&false), "husub cannot work yet.");
    Ok(())
}

/// Tells how it went, and whether it went well.
fn tell(result: Result<String>) -> bool {
    match &result {
        Ok(news) => say(news),
        Err(error) => say(format_args!("{error:#}")),
    }
    result.is_ok()
}

impl Needed {
    fn try_out(&self, programs: &Programs) -> Result<String> {
        let mut command = programs.command(self.name)?;
        command.arg(self.version);
        let done = programs.run(command, "", PATIENCE, read_to_string)?;
        let reason = done.errors.trim().lines().next_back().unwrap_or("it gives no reason");
        ensure!(done.ok, "{} does not work: {reason}", self.name);
        Ok(format!("{}: ready", self.name))
    }
}

/// How people get what is missing on their kind of computer.
fn advice(system: System, missing: &[&str]) -> String {
    let missing = NEEDED.iter().filter(|needed| missing.contains(&needed.name));
    let list = |word: fn(&Needed) -> &str| missing.clone().map(word).collect::<Vec<_>>().join(" ");
    match system {
        System::Mac => format!("With Homebrew (https://brew.sh): brew install {}", list(|needed| needed.name)),
        System::Windows => format!("winget install {}", list(|needed| needed.winget)),
        System::Linux => {
            missing.map(|needed| format!("{}: {}", needed.name, needed.linux)).collect::<Vec<_>>().join("\n")
        }
    }
}

/// Has one short sentence translated. Only that shows whether somebody still has to sign in, for instance.
pub fn try_translator(config: &Config, programs: &Arc<Programs>) -> Result<String> {
    let (english, settings) = Translator::new(config, programs).try_out(EXAMPLE, "hu")?;
    let Settings { translator, server, .. } = &settings;
    let name = translator.by.word(server.as_ref().map(|server| &server.address));
    // Not its address, because people show others what this says.
    let account = match settings.account_of(translator.by) {
        usual if usual == Path::new("") => String::new(),
        folder => short(folder, &config.account.home),
    };
    let words = [name, &account, translator.model.as_str()];
    let who = words.into_iter().filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    Ok(format!("translation: ready (\"{EXAMPLE}\" is \"{english}\", says {who})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_to_get_what_is_missing() {
        let mac = advice(System::Mac, &["yt-dlp", "deno"]);
        assert!(mac.ends_with("brew install yt-dlp deno"), "{mac}");

        let windows = advice(System::Windows, &["yt-dlp", "ffmpeg"]);
        assert_eq!(windows, "winget install yt-dlp.yt-dlp yt-dlp.FFmpeg");

        let linux = advice(System::Linux, &["yt-dlp", "deno"]);
        assert!(linux.contains("yt-dlp/wiki") && linux.contains("deno.com") && !linux.contains("ffmpeg"), "{linux}");
    }
}
