//! Claude Code, with the Claude subscription that it is signed in to.

use std::{path::Path, process::Command};

use anyhow::{Result, bail, ensure};

use super::{Commands, Question, REPLY, TASK, complaint};

/// Smaller models mixed up who said what in Hungarian (tested in December 2026).
const USUAL_MODEL: &str = "opus";

/// Settings, hooks, tools and saved sessions are all switched off, or the user's own set-up would get mixed in.
pub fn ask(commands: &Commands, question: &Question) -> Result<String> {
    let model = if question.model.is_empty() { USUAL_MODEL } else { question.model };
    let mut command = command(commands, question.account)?;
    command.args(["-p", "--setting-sources", "", "--strict-mcp-config", "--disable-slash-commands"]);
    command.args(["--no-session-persistence", "--tools", "", "--model", model]);
    command.args(["--system-prompt", &format!("{TASK} {REPLY}")]);
    let done = commands.run(command, question.text, question.patience.silence)?;
    if !done.ok {
        let said = if done.output.trim().is_empty() { &done.errors } else { &done.output };
        bail!("Claude says: {}", complaint(said));
    }
    Ok(done.output)
}

/// Claude Code with the account in this folder, or with the usual one if it is "".
pub fn command(commands: &Commands, account: &Path) -> Result<Command> {
    let mut command = commands.command("claude")?;
    if account != Path::new("") {
        ensure!(account.is_dir(), "The folder of this Claude account is gone: {}", account.display());
        command.env("CLAUDE_CONFIG_DIR", account);
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use crate::{
        pretend::{claude, who_is},
        settings::By,
        translate::desk::Desk,
    };

    const WRITES_DOWN: &str = r#"pwd > "$here/where"; printf '%s\n' "$@" > "$here/args"; cat > "$here/input""#;

    #[test]
    fn asks_claude_with_its_own_settings_and_tools_switched_off() {
        let mut desk = Desk::new(By::Claude, "");
        desk.program("claude", &format!("{WRITES_DOWN}; echo '[\"Hi\"]'"));
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
        let args = desk.read("args");
        for option in ["-p", "--strict-mcp-config", "--disable-slash-commands", "--no-session-persistence"] {
            assert!(args.lines().any(|line| line == option), "{option}: {args}");
        }
        assert!(args.contains("--setting-sources\n\n") && args.contains("--tools\n\n"), "{args}");
        assert!(args.contains("--model\nopus\n") && args.contains("Reply with only a JSON array"), "{args}");
        assert!(desk.read("input").contains("Szia") && !args.contains("Szia"), "speech only goes in as data");
        assert!(desk.read("where").trim().ends_with("/translators/claude"), "{}", desk.read("where"));
    }

    #[test]
    fn another_model_can_be_chosen() {
        let mut desk = Desk::new(By::Claude, "sonnet");
        desk.program("claude", &format!("{WRITES_DOWN}; echo '[\"Hi\"]'"));
        desk.translate(&["Szia"]).unwrap();
        assert!(desk.read("args").contains("--model\nsonnet\n"));
    }

    #[test]
    fn uses_the_account_that_was_chosen() {
        let mut desk = Desk::new(By::Claude, "");
        desk.program("claude", r#"echo "in $CLAUDE_CONFIG_DIR." > "$here/account"; echo '["Hi"]'"#);
        desk.translate(&["Szia"]).unwrap();
        assert_eq!(desk.read("account"), "in .\n", "Claude Code knows best where its usual one is");
        let work = desk.home().join(".claude-work");
        std::fs::create_dir(&work).unwrap();
        desk.choose_account(&work);
        desk.translate(&["Szia"]).unwrap();
        assert_eq!(desk.read("account"), format!("in {}.\n", work.display()));
    }

    #[test]
    fn takes_over_with_the_account_that_was_chosen() {
        let mut desk = Desk::new(By::Claude, "");
        claude(desk.home(), &who_is("me@example.org", "Mine"));
        let work = desk.account(".claude-work", &who_is("me@work.example", "Work"));
        desk.program("codex", "exit 1");
        desk.choose_account(&work);
        desk.choose(By::Codex, "");
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Good evening!"]);
        assert_eq!(desk.read("asked"), format!("{}: -p\n", work.display()), "nobody else has seen the words");
    }

    /// Claude Code would make a new folder without any account in it.
    #[test]
    fn an_account_that_is_gone_is_not_made_anew() {
        let mut desk = Desk::new(By::Claude, "");
        desk.program("claude", r#"echo asked > "$here/asked"; echo '["Hi"]'"#);
        desk.choose_account(&desk.home().join(".claude-work"));
        let error = desk.translate(&["Szia"]).unwrap_err().to_string();
        assert!(
            error.starts_with("The folder of this Claude account is gone: ") && error.ends_with("-work"),
            "{error}"
        );
        assert_eq!(desk.read("asked"), "");
    }

    #[test]
    fn passes_on_what_claude_complains_about() {
        for (script, expected) in [
            ("echo 'Not logged in. Please run /login'; exit 1", "Claude says: Not logged in. Please run /login"),
            ("echo 'something broke' >&2; exit 1", "Claude says: something broke"),
        ] {
            let mut desk = Desk::new(By::Claude, "");
            desk.program("claude", script);
            assert_eq!(desk.translate(&["Szia"]).unwrap_err().to_string(), expected);
        }
        let error = Desk::new(By::Claude, "").translate(&["Szia"]).unwrap_err();
        assert_eq!(error.to_string(), "claude is not installed");
    }
}
