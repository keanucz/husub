//! Antigravity, with the Google account that it is signed in to.

use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader},
    path::Path,
    process::ChildStdout,
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::json;

use super::{Commands, Question, REPLY, TASK, complaint};
use crate::log::note;

/// An agent of our own, because Antigravity's usual one brings long instructions for programming with it.
const AGENT: &str = "husub";
/// Everything its tools can do. The agent has none, but the words it translates come from strangers' videos.
const FORBIDDEN: [&str; 6] = ["command(*)", "read_file(*)", "write_file(*)", "read_url(*)", "execute_url(*)", "mcp(*)"];

/// Where we write down which conversations are ours, for as long as they are there. It has an empty file for each one.
const OURS: &str = "ours";
/// No question takes this long. What is older than this was left behind when husub was ended in the middle of one.
const LONG_AGO: Duration = Duration::from_secs(10 * 60);

/// One line of what it says. There are many more, about every step on the way.
#[derive(Deserialize)]
struct Event {
    event: String,
    /// Only the first one has it.
    #[serde(default)]
    conversation_id: String,
    #[serde(default)]
    result: Outcome,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Outcome {
    status: String,
    response: String,
    error: String,
}

pub fn ask(commands: &Commands, question: &Question) -> Result<String> {
    let ours = commands.folder.join("agy").join(OURS);
    clean_up_old(commands, &ours);
    introduce(&commands.folder.join("agy"))?;
    let permissions = json!({"allow": [], "ask": [], "deny": FORBIDDEN});
    let settings = json!({"permissions": permissions, "toolPermission": "strict", "agentMode": ""});
    let mut command = commands.command("agy")?;
    command.args(["--input-format", "stream-json", "--output-format", "stream-json", "--disable-slash-commands"]);
    command.args(["--no-server", "--agent", AGENT, "--effort", "low", "--settings", &settings.to_string()]);
    if !question.model.is_empty() {
        command.args(["--model", question.model]);
    }
    let message = json!({"event": "user", "message": {"content": question.text}});
    let mut id = None;
    let listen = |output| listen(output, &ours, &mut id);
    let done = commands.programs.run(command, &format!("{message}\n"), question.patience.silence, listen);
    match id {
        Some(id) => clean_up(commands, &ours, &id),
        None => note("Antigravity did not say which conversation was ours, so it may still be there"),
    }
    let done = done?;
    let outcome = done.output.unwrap_or_default();
    if outcome.status != "SUCCESS" {
        let error = outcome.error.lines().next().unwrap_or_default();
        bail!("Antigravity says: {}", complaint(if done.errors.trim().is_empty() { error } else { &done.errors }));
    }
    Ok(outcome.response)
}

/// Waits for the outcome, and writes down which conversation is ours as soon as Antigravity says so.
fn listen(output: ChildStdout, ours: &Path, id: &mut Option<String>) -> io::Result<Option<Outcome>> {
    let mut outcome = None;
    for line in BufReader::new(output).lines() {
        let Ok(event) = serde_json::from_str::<Event>(&line?) else { continue };
        if id.is_none() && is_id(&event.conversation_id) {
            if let Err(error) = fs::create_dir_all(ours).and_then(|()| File::create(ours.join(&event.conversation_id)))
            {
                note(format_args!("could not write down which conversation is ours: {error}"));
            }
            *id = Some(event.conversation_id);
        }
        if event.event == "result" {
            outcome = Some(event.result);
        }
    }
    Ok(outcome)
}

/// Writes down who our agent is, where Antigravity looks for it. It gets nothing of what the user has added to
/// Antigravity, such as other servers' tools.
fn introduce(folder: &Path) -> Result<()> {
    let about = "description: Translates subtitles\ntools: []\nexcludeDefaultComponents: true\ninheritMcp: false\n\
        inheritCustomizations: false\nmainAgent: true";
    let text = format!("---\nname: {AGENT}\n{about}\n---\n{TASK} {REPLY}\n");
    let folder = folder.join(".agents/agents");
    fs::create_dir_all(&folder)
        .and_then(|()| fs::write(folder.join(format!("{AGENT}.md")), text))
        .context("could not make a folder for agy")
}

/// Antigravity saves every conversation, and would fill up with ours. If this one cannot be deleted, it stays written
/// down.
fn clean_up(commands: &Commands, ours: &Path, id: &str) {
    match delete(commands, id) {
        // If this does not work, all that happens is that we look for the conversation once more.
        Ok(()) => drop(fs::remove_file(ours.join(id))),
        Err(error) => note(format_args!("could not delete our conversation with Antigravity: {error:#}")),
    }
}

/// Deletes what an earlier husub had no time for, and what Antigravity did not want to delete then.
fn clean_up_old(commands: &Commands, ours: &Path) {
    let age = |file: &fs::DirEntry| SystemTime::now().duration_since(file.metadata().ok()?.modified().ok()?).ok();
    for file in fs::read_dir(ours).into_iter().flatten().flatten() {
        let id = file.file_name().to_string_lossy().into_owned();
        if is_id(&id) && age(&file).is_some_and(|age| age > LONG_AGO) {
            // If it does not work this time either, there is no need to try again for every piece of the video.
            let touched = File::options().write(true).open(file.path());
            touched.and_then(|file| file.set_modified(SystemTime::now())).ok();
            clean_up(commands, ours, &id);
        }
    }
}

fn delete(commands: &Commands, id: &str) -> Result<()> {
    // Anything else could delete the user's own conversations too, and the folder below would be the wrong one.
    ensure!(is_id(id), "{id:?} is not the name of a conversation");
    let mut command = commands.command("agy")?;
    command.args(["conversations", "clean", "--yes", id]);
    let done = commands.run(command, "", Commands::SMALL_TASK)?;
    // This part is left behind by the command.
    let folder = commands.home.join(".gemini/antigravity-cli/brain").join(id);
    if folder.is_dir() {
        fs::remove_dir_all(folder).context("its folder is still there")?;
    }
    // The user may have deleted it already.
    ensure!(done.ok || done.errors.contains(&format!("{id}\" not found")), complaint(&done.errors));
    Ok(())
}

/// Whether this is a UUID, such as "b6373292-98d2-4cc1-888b-cea29914242d".
fn is_id(text: &str) -> bool {
    let parts: Vec<_> = text.split('-').collect();
    let is_hex = |part: &&str| part.bytes().all(|byte| byte.is_ascii_hexdigit());
    parts.iter().map(|part| part.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(is_hex)
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, File},
        path::Path,
        time::{Duration, SystemTime},
    };

    use serde_json::Value;

    use crate::{settings::By, translate::desk::Desk};

    const ID: &str = "b6373292-98d2-4cc1-888b-cea29914242d";
    /// Cleaning up is a run of its own.
    const CLEANS_UP: &str = r#"[ "$1" = conversations ] && echo "$*" >> "$here/cleaned" && exit"#;
    const WRITES_DOWN: &str = r#"pwd > "$here/where"; printf '%s\n' "$@" > "$here/args"; cat > "$here/input""#;

    /// What it says first. Only one of these lines knows which conversation it is.
    fn begins() -> String {
        let init = format!(r#"{{"event":"init","conversation_id":"{ID}","init":{{"tools":["x"]}}}}"#);
        format!(r#"printf '%s\n' 'Welcome!' '{{"event":"hello"}}' '{init}'"#)
    }

    /// What it says at the end, after a few steps on the way.
    fn says(result: &str) -> String {
        format!(
            "echo '{{\"event\":\"step_update\",\"step_update\":{{\"text_delta\":\"[\"}}}}'
            printf '%s\\n' '{{\"event\":\"result\",\"result\":{result}}}'"
        )
    }

    fn answers(id: &str) -> String {
        let result = r#"{"status":"SUCCESS","response":"[\"Hi\"]","conversation_id":"ID"}"#.replace("ID", id);
        format!("{CLEANS_UP}\n{WRITES_DOWN}\n{}\n{}", begins().replace(ID, id), says(&result))
    }

    #[test]
    fn asks_an_agent_of_our_own_that_has_no_tools() {
        let mut desk = Desk::new(By::Antigravity, "");
        desk.program("agy", &answers(ID));
        assert_eq!(desk.translate(&["Szia \"Péter\""]).unwrap(), ["Hi"]);
        let args = desk.read("args");
        assert!(args.contains("--agent\nhusub\n") && args.contains("--effort\nlow\n"), "{args}");
        assert!(args.contains("--no-server\n") && args.contains("--disable-slash-commands\n"), "{args}");
        assert!(!args.contains("--model") && !args.contains("Szia"), "{args}");
        let settings = args.lines().skip_while(|line| *line != "--settings").nth(1).unwrap();
        let settings: Value = serde_json::from_str(settings).unwrap();
        assert!(settings["permissions"]["deny"].as_array().unwrap().contains(&"command(*)".into()));
        assert_eq!(settings["permissions"]["allow"], Value::Array(vec![]));

        let place = desk.read("where");
        assert!(place.trim().ends_with("/translators/agy"), "{place}");
        let agent = desk.read("translators/agy/.agents/agents/husub.md");
        assert!(agent.starts_with("---\nname: husub\n") && agent.contains("\ntools: []\n"), "{agent}");
        for only_ours in ["excludeDefaultComponents: true", "inheritMcp: false", "inheritCustomizations: false"] {
            assert!(agent.contains(&format!("\n{only_ours}\n")), "{only_ours}: {agent}");
        }
        assert!(agent.contains("Reply with only a JSON array"), "{agent}");
        let input = desk.read("input");
        assert_eq!(input.matches('\n').count(), 1, "one message, on one line");
        let message: Value = serde_json::from_str(&input).unwrap();
        assert_eq!(message["event"], "user");
        assert!(message["message"]["content"].as_str().unwrap().contains(r#"["Szia \"Péter\""]"#), "{input}");
    }

    #[test]
    fn another_model_can_be_chosen() {
        let mut desk = Desk::new(By::Antigravity, "gemini-4-neon");
        desk.program("agy", &answers(ID));
        desk.translate(&["Szia"]).unwrap();
        assert!(desk.read("args").contains("--model\ngemini-4-neon\n"));
    }

    /// Makes the folder in which Antigravity keeps what belongs to a conversation.
    fn conversation(desk: &Desk, id: &str) -> std::path::PathBuf {
        let folder = desk.home().join(".gemini/antigravity-cli/brain").join(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("notes"), "").unwrap();
        folder
    }

    #[test]
    fn leaves_no_conversation_behind_and_touches_no_other() {
        let mut desk = Desk::new(By::Antigravity, "");
        let (ours, other) = (conversation(&desk, ID), conversation(&desk, "0a1b2c3d-98d2-4cc1-888b-cea29914242d"));
        desk.program("agy", &answers(ID));
        desk.translate(&["Szia"]).unwrap();
        assert_eq!(desk.read("cleaned"), format!("conversations clean --yes {ID}\n"));
        assert!(!ours.exists() && other.join("notes").exists());
    }

    #[test]
    fn leaves_no_conversation_behind_when_it_took_too_long() {
        let mut desk = Desk::new(By::Antigravity, "");
        desk.program("agy", &format!("{CLEANS_UP}\n{}\nsleep 60", begins()));
        assert_eq!(desk.translate_in_vain("cleaned"), "Antigravity took too long");
        let cleaned = desk.read("cleaned");
        assert!(cleaned.lines().all(|line| line == format!("conversations clean --yes {ID}")), "{cleaned}");
    }

    /// Browsers end husub as soon as nobody needs it any more, and then there is no time left to clean up.
    #[test]
    fn deletes_later_what_was_left_behind_when_husub_was_ended() {
        const LEFT: &str = "0a1b2c3d-98d2-4cc1-888b-cea29914242d";
        const BUSY: &str = "1a1b2c3d-98d2-4cc1-888b-cea29914242d";
        let mut desk = Desk::new(By::Antigravity, "");
        desk.program("agy", &answers(ID));
        let ours = desk.home().join("translators/agy/ours");
        fs::create_dir_all(&ours).unwrap();
        for (id, minutes) in [(LEFT, 60), (BUSY, 0), ("not-an-id", 60)] {
            let when = SystemTime::now() - Duration::from_secs(minutes * 60);
            File::create(ours.join(id)).unwrap().set_modified(when).unwrap();
        }
        for _ in 0..2 {
            desk.translate(&["Szia"]).unwrap();
        }
        let clean = |id: &str| format!("conversations clean --yes {id}\n");
        assert_eq!(desk.read("cleaned"), [clean(LEFT), clean(ID), clean(ID)].concat(), "another husub may be busy");
        assert!(ours.join(BUSY).exists() && !ours.join(LEFT).exists() && !ours.join(ID).exists());
    }

    #[test]
    fn tries_again_later_until_a_conversation_is_deleted() {
        const NEXT: &str = "0a1b2c3d-98d2-4cc1-888b-cea29914242d";
        let mut desk = Desk::new(By::Antigravity, "");
        let ours = desk.home().join("translators/agy/ours");
        let tries = |desk: &mut Desk, script: &str| {
            desk.program("agy", script);
            assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
            desk.read("cleaned").matches(ID).count()
        };
        let get_older = || {
            let when = SystemTime::now() - Duration::from_secs(60 * 60);
            File::options().write(true).open(ours.join(ID)).unwrap().set_modified(when).unwrap();
        };
        assert_eq!(tries(&mut desk, &answers(ID).replace("&& exit", "&& exit 1")), 1);
        let refuses = answers(NEXT).replace("&& exit", &format!("&& {{ [ \"$4\" = {ID} ] && exit 1; exit; }}"));
        assert_eq!(tries(&mut desk, &refuses), 1, "not for every piece of a video");
        for count in [2, 3] {
            get_older();
            assert_eq!(tries(&mut desk, &refuses), count);
            assert_eq!(tries(&mut desk, &refuses), count, "not for every piece of a video");
            assert!(ours.join(ID).exists());
        }
        get_older();
        assert_eq!(tries(&mut desk, &answers(NEXT)), 4);
        assert!(!ours.join(ID).exists());
    }

    #[test]
    fn a_conversation_that_somebody_else_has_deleted_is_done_with() {
        let mut desk = Desk::new(By::Antigravity, "");
        let is_gone = format!("&& {{ echo 'Error: conversation \"{ID}\" not found' >&2; exit 1; }}");
        desk.program("agy", &answers(ID).replace("&& exit", &is_gone));
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
        assert!(desk.read("cleaned").contains(ID));
        assert!(!desk.home().join("translators/agy/ours").join(ID).exists());
    }

    #[test]
    fn deletes_nothing_when_it_is_not_sure_which_conversation_was_ours() {
        // Without an id, Antigravity would delete all of them.
        for id in ["", "../../brain", "--older-than", "b6373292-98d2-4cc1-888b-cea29914242d x"] {
            let mut desk = Desk::new(By::Antigravity, "");
            let other = conversation(&desk, ID);
            desk.program("agy", &answers(id));
            assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"], "{id}");
            assert!(super::delete(&desk.translator.commands, id).is_err(), "{id}");
            assert_eq!(desk.read("cleaned"), "", "{id}");
            assert!(other.exists() && Path::new(&desk.home()).join(".gemini").exists(), "{id}");
        }
    }

    #[test]
    fn passes_on_what_antigravity_complains_about() {
        let failed = says(r#"{"status":"ERROR","error":"unknown model\nChoose one of:\na\nb"}"#);
        let signed_out = says(r#"{"status":"ERROR","error":"authentication failed or timed out"}"#);
        for (script, expected) in [
            (format!("{failed}; exit 1"), "Antigravity says: unknown model"),
            (
                format!("echo \"Error: authentication required. Run 'agy' to log in.\" >&2\n{signed_out}; exit 1"),
                "Antigravity says: authentication required. Run 'agy' to log in.",
            ),
            ("echo 'agy: broken' >&2; exit 1".into(), "Antigravity says: agy: broken"),
            ("echo nonsense".into(), "Antigravity says: nothing at all"),
        ] {
            let mut desk = Desk::new(By::Antigravity, "");
            desk.program("agy", &format!("{CLEANS_UP}\n{script}"));
            assert_eq!(desk.translate(&["Szia"]).unwrap_err().to_string(), expected);
        }
    }
}
