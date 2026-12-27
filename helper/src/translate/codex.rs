//! Codex, with the ChatGPT account that it is signed in to.

use anyhow::{Result, bail};

use super::{Commands, Question, REPLY, TASK, complaint};

/// What gives Codex its tools, some of which reach far outside this computer. The words it translates come from
/// strangers' videos, so it must not be able to do anything but answer.
const TOOLS: &[&str] = &[
    "apps",
    "browser_use",
    "browser_use_external",
    "code_mode",
    "computer_use",
    "goals",
    "hooks",
    "image_generation",
    "in_app_browser",
    "memories",
    "multi_agent",
    "multi_agent_v2",
    "plugins",
    "shell_tool",
    "sleep_tool",
    "tool_suggest",
    "unified_exec",
    "view_image",
];

/// What Codex would tell its model besides the question: which skills the user has, in which folder it runs (and so what
/// the user is called) and what it may do there. Only the user's own AGENTS.md cannot be left out.
const QUIET: [&str; 4] = [
    "agents.enabled=false",
    "skills.include_instructions=false",
    "include_environment_context=false",
    "include_permissions_instructions=false",
];

pub fn ask(commands: &Commands, question: &Question) -> Result<String> {
    let mut command = commands.command("codex")?;
    command.args(["exec", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check"]);
    command.args(["--sandbox", "read-only", "--color", "never", "--web-search", "disabled"]);
    command.args(switches(commands)?);
    // Thinking longer did not make the lines any better (tested in December 2026).
    command.args(["--effort", "low"]);
    if !question.model.is_empty() {
        command.args(["--model", question.model]);
    }
    command.arg("-");
    let done = commands.run(command, &format!("{TASK} {REPLY}\n\n{}", question.text), question.patience.silence)?;
    if !done.ok {
        bail!("Codex says: {}", complaint(&done.errors));
    }
    Ok(done.output)
}

/// What to say so that Codex has no tools and keeps quiet about the user. It would not start at all if it was told about
/// a tool or a setting that this version of it does not know, so it is asked first.
fn switches(commands: &Commands) -> Result<Vec<&'static str>> {
    let quiet = QUIET.map(|setting| ["-c", setting]).concat();
    let features = |quiet: &[&str]| {
        let mut command = commands.command("codex")?;
        command.args(["features", "list"]).args(quiet);
        commands.run(command, "", Commands::SMALL_TASK)
    };
    let (done, quiet) = match features(&quiet)? {
        done if done.ok => (done, quiet),
        _ => (features(&[])?, Vec::new()),
    };
    if !done.ok {
        bail!("Codex says: {}", complaint(&done.errors));
    }
    let known: Vec<_> = done.output.lines().filter_map(|line| line.split_whitespace().next()).collect();
    let tools = TOOLS.iter().filter(|name| known.contains(name)).flat_map(|&name| ["--disable", name]);
    Ok(quiet.into_iter().chain(tools).collect())
}

#[cfg(test)]
mod tests {
    use super::QUIET;
    use crate::{settings::By, translate::desk::Desk};

    /// A Codex that knows only some of the features we want off, and one we have never heard of.
    const FEATURES: &str =
        r"[ $1 = features ] && printf 'apps  stable  true\nshell_tool  stable  true\nnew  x  true\n' && exit";
    const WRITES_DOWN: &str = r#"pwd > "$here/where"; printf '%s\n' "$@" > "$here/args"; cat > "$here/input""#;

    #[test]
    fn asks_codex_without_its_settings_and_with_all_the_tools_off_that_it_has() {
        let mut desk = Desk::new(By::Codex, "");
        desk.program("codex", &format!("{FEATURES}\n{WRITES_DOWN}; echo thinking >&2; echo '[\"Hi\"]'"));
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
        let args = desk.read("args");
        assert!(args.starts_with("exec\n") && args.ends_with("\n-\n"), "{args}");
        for option in ["--ephemeral", "--ignore-user-config", "--ignore-rules", "--skip-git-repo-check"] {
            assert!(args.lines().any(|line| line == option), "{option}: {args}");
        }
        assert!(args.contains("--sandbox\nread-only\n") && args.contains("--web-search\ndisabled\n"), "{args}");
        let off: Vec<_> = args.lines().skip_while(|line| *line != "--disable").collect();
        assert!(off.contains(&"shell_tool") && off.contains(&"apps"), "{args}");
        assert!(!off.contains(&"new") && !off.contains(&"browser_use"), "it refuses names it does not know: {args}");
        assert!(!args.contains("--model"), "{args}");
        for setting in QUIET {
            assert!(args.contains(&format!("-c\n{setting}\n")), "{setting}: {args}");
        }
        let input = desk.read("input");
        assert!(input.contains("Szia") && input.contains("Reply with only a JSON array"), "{input}");
        assert!(!args.contains("Szia"), "speech only goes in as data");
        assert!(desk.read("where").trim().ends_with("/translators/codex"), "{}", desk.read("where"));
    }

    #[test]
    fn another_model_can_be_chosen() {
        let mut desk = Desk::new(By::Codex, "gpt-5.6");
        desk.program("codex", &format!("{FEATURES}\n{WRITES_DOWN}; echo '[\"Hi\"]'"));
        desk.translate(&["Szia"]).unwrap();
        assert!(desk.read("args").contains("--model\ngpt-5.6\n"));
    }

    #[test]
    fn an_older_codex_that_does_not_know_all_our_settings_is_asked_without_them() {
        let mut desk = Desk::new(By::Codex, "");
        let refuses =
            r#"for word; do [ "$word" = -c ] && echo 'Error: unknown configuration field' >&2 && exit 1; done"#;
        desk.program("codex", &format!("{refuses}\n{FEATURES}\n{WRITES_DOWN}; echo '[\"Hi\"]'"));
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
        assert!(desk.read("args").contains("--disable\nshell_tool\n"), "{}", desk.read("args"));
    }

    #[test]
    fn is_not_asked_at_all_if_its_tools_cannot_be_switched_off() {
        let mut desk = Desk::new(By::Codex, "");
        desk.program(
            "codex",
            "[ $1 = features ] && echo 'error: no such command' >&2 && exit 2; echo >> \"$here/asked\"",
        );
        let error = desk.translate(&["Szia"]).unwrap_err().to_string();
        assert_eq!((error.as_str(), desk.read("asked").as_str()), ("Codex says: no such command", ""));
    }

    #[test]
    fn passes_on_what_codex_complains_about() {
        let mut desk = Desk::new(By::Codex, "");
        let script =
            "echo 'OpenAI Codex' >&2; echo 'Error: Not logged in. Run `codex login`.' >&2; echo bye >&2; exit 1";
        desk.program("codex", &format!("{FEATURES}\n{script}"));
        let error = desk.translate(&["Szia"]).unwrap_err().to_string();
        assert_eq!(error, "Codex says: Not logged in. Run `codex login`.");
    }
}
