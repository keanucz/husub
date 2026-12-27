//! The browser's side of things. Firefox and Chrome start this program themselves when subtitles are switched on, and
//! close its input when they do not need it any more.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread,
};

use anyhow::{Context, Result, anyhow};
use serde::Serialize;

use crate::{
    config::Config,
    log::note,
    messages::{self, Message, PopupAnswer, PopupRequest, Request},
    output,
    programs::Programs,
    settings::Address,
    store::Store,
    this_computer::ThisComputer,
    translate::{Chooser, WantsKey},
    worker::{Tools, Worker, finished},
};

/// The log starts again when it gets longer than this.
const LONGEST_LOG: u64 = 1024 * 1024;

/// Works for the browser that started us, and ends as soon as it closes the connection, whatever is still going on.
/// Every finished piece is saved, so little is lost.
pub fn run(config: &Config, programs: &Arc<Programs>, chooser: &Chooser) -> ! {
    let log = open_log(&config.log());
    let result = output::take(log.as_ref().ok()).and_then(|output| {
        serve(io::stdin().lock(), output, Store::new(config.saved()), ThisComputer::new(config, programs), chooser)
    });
    if let Err(error) = &result {
        note(format_args!("{error:#}"));
    }
    programs.leave(result.is_err().into())
}

/// Answers the browser until it closes the connection.
pub fn serve<T: Tools + Send + 'static>(
    mut input: impl Read,
    output: impl Write + Send + 'static,
    store: Store,
    tools: T,
    chooser: &Chooser,
) -> Result<()> {
    let output = Arc::new(Mutex::new(output));
    let (requests, inbox) = mpsc::channel();
    let line = output.clone();
    let worker = Worker::new(tools, store.clone(), move |update| send(&line, &update));
    thread::spawn(move || worker.run(&inbox));
    while let Some(message) = messages::read(&mut input)? {
        let request = match serde_json::from_slice(&message) {
            Ok(Message::Page(request)) => request,
            Ok(Message::Popup(request)) => {
                send(&output, &answer(chooser, request));
                continue;
            }
            Err(error) => {
                note(format_args!("the browser said something unknown: {error}"));
                continue;
            }
        };
        // Done here, because the worker can be busy with another video for a while.
        if let Request::Watch { video, .. } = &request
            && let Some(saved) = store.load(video)
        {
            finished(video, &saved).iter().for_each(|update| send(&output, update));
        }
        requests.send(request).context("the worker has stopped")?;
    }
    Ok(())
}

fn send(output: &Mutex<impl Write>, message: &impl Serialize) {
    let mut output = output.lock().unwrap_or_else(PoisonError::into_inner);
    if let Err(error) = messages::write(&mut *output, message) {
        note(format_args!("could not answer the browser: {error:#}"));
    }
}

fn answer(chooser: &Chooser, request: PopupRequest) -> PopupAnswer {
    let result = match request {
        PopupRequest::Translators => Ok(PopupAnswer::Translators(chooser.overview())),
        PopupRequest::TranslateWith { choice, server } => {
            chooser.choose(choice, server.as_ref(), None).map(|()| PopupAnswer::Chosen)
        }
        PopupRequest::UseServer { address, key } => Address::try_from(address)
            .map_err(|_| anyhow!("That is not the address of a server."))
            .and_then(|address| chooser.use_server(address, key, None, None))
            .map(|()| PopupAnswer::Translators(chooser.overview())),
        PopupRequest::TakeOver { allowed, shown } => {
            chooser.allow_others(allowed, &shown).map(|()| PopupAnswer::Chosen)
        }
    };
    result.unwrap_or_else(|error| PopupAnswer::Problem {
        message: format!("{error:#}"),
        wants_key: error.is::<WantsKey>(),
    })
}

fn open_log(path: &Path) -> Result<File> {
    let problem = || format!("could not open {}", path.display());
    fs::create_dir_all(path.parent().unwrap_or(path)).with_context(problem)?;
    let is_long = path.metadata().is_ok_and(|about| about.len() > LONGEST_LOG);
    if is_long {
        fs::remove_file(path).with_context(problem)?;
    }
    File::options().create(true).append(true).open(path).with_context(problem)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        io::{self, PipeReader, PipeWriter},
        sync::mpsc,
        thread,
        time::Duration,
    };

    use serde_json::{Value, json};

    use super::*;
    use crate::{
        cues::Cue,
        messages, pretend,
        settings::By,
        speech::{Heard, Line},
        store::Saved,
        translate::{Translated, desk::Desk},
        video::VideoId,
        youtube::Sound,
    };

    struct OneLine;

    impl Tools for OneLine {
        fn fetch(&mut self, _: &VideoId, _: bool) -> Result<Sound> {
            Ok(Sound { title: "Híradó".into(), samples: vec![0; 16_000] })
        }
        fn listen(&mut self, _: &[i16], _: &str) -> Result<Heard> {
            Ok(Heard {
                lines: vec![Line { start: 0.0, end: 1.0, text: "Szia".into() }],
                language: "hu".into(),
                is_clear: true,
            })
        }
        fn translate(&mut self, _: &[String], _: &[Cue], _: &str) -> Result<Translated> {
            Ok(Translated { lines: vec!["Hi".into()], note: String::new() })
        }
        fn delete_sound(&mut self, _: &VideoId) {}
        fn rest(&mut self) {}
    }

    /// The browser's end of the connection.
    struct Browser {
        to: PipeWriter,
        /// What the other side has said.
        heard: mpsc::Receiver<Value>,
    }

    impl Browser {
        fn open(store: Store) -> (Self, thread::JoinHandle<Result<()>>) {
            Self::open_with(store, Desk::new(By::Claude, "").chooser())
        }

        fn open_with(store: Store, chooser: Chooser) -> (Self, thread::JoinHandle<Result<()>>) {
            let (input, to) = io::pipe().unwrap();
            let (from, output) = io::pipe().unwrap();
            let (tell, heard) = mpsc::channel();
            thread::spawn(move || listen(from, &tell));
            (Self { to, heard }, thread::spawn(move || serve(input, output, store, OneLine, &chooser)))
        }

        fn say(&mut self, message: &str) {
            self.to.write_all(&(message.len() as u32).to_ne_bytes()).unwrap();
            self.to.write_all(message.as_bytes()).unwrap();
        }

        fn hear(&mut self) -> Value {
            self.heard.recv_timeout(Duration::from_secs(10)).expect("husub says nothing")
        }

        fn hear_until(&mut self, status: &str) -> Vec<Value> {
            let mut heard = vec![self.hear()];
            while heard.last().unwrap()["status"] != status {
                heard.push(self.hear());
            }
            heard
        }
    }

    fn listen(mut from: PipeReader, tell: &mpsc::Sender<Value>) {
        while let Ok(Some(message)) = messages::read(&mut from) {
            tell.send(serde_json::from_slice(&message).unwrap()).ok();
        }
    }

    #[test]
    fn answers_the_browser_until_it_hangs_up() {
        let folder = tempfile::tempdir().unwrap();
        let (mut browser, server) = Browser::open(Store::new(folder.path().into()));
        browser.say(r#"{"type": "something newer"}"#);
        browser.say(r#"{"type": "watch", "video": "abcDEF12_-x", "position": 0}"#);
        let heard = browser.hear_until("done");
        let lines: Vec<_> = heard.iter().filter(|update| update["type"] == "lines").collect();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["lines"], json!([{"s": 0.0, "e": 1.0, "t": "Hi", "o": "Szia"}]));
        drop(browser);
        server.join().unwrap().unwrap();
    }

    #[test]
    fn sends_what_is_already_finished_first() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path().into());
        let mut saved = Saved::new("Híradó".into(), vec![0.0, 60.0, 61.0]);
        saved.pieces.insert(0, vec![Cue { start: 3.0, end: 4.0, text: "Old".into(), source: String::new() }]);
        store.save(&VideoId::find("abcDEF12_-x").unwrap(), &saved).unwrap();

        let (mut browser, _server) = Browser::open(store);
        browser.say(r#"{"type": "watch", "video": "abcDEF12_-x", "position": 0}"#);
        assert_eq!(browser.hear()["lines"][0]["t"], "Old");
        assert_eq!(browser.hear_until("done").last().unwrap()["done"], 2);
    }

    #[test]
    fn the_popup_sees_and_changes_who_translates() {
        let server = pretend::Server::start(|asked| match asked.headers.contains("bearer secret") {
            true => (200, r#"{"data": [{"id": "qwen3:32b"}]}"#.into()),
            false => (401, String::new()),
        });
        let desk = Desk::new(By::Claude, "");
        let (mut browser, _server) = Browser::open_with(Store::new(desk.home().into()), desk.chooser());
        let mut ask = |request: Value| {
            browser.say(&request.to_string());
            browser.hear()
        };
        assert_eq!(ask(json!({"type": "translators"}))["chosen"]["by"], "claude");
        assert_eq!(ask(json!({"type": "translate-with", "by": "codex", "model": ""})), json!({"type": "chosen"}));
        assert_eq!(desk.choice().by, By::Codex);

        let refused = ask(json!({"type": "use-server", "address": server.address}));
        assert_eq!((&refused["type"], &refused["wants_key"]), (&json!("problem"), &json!(true)));
        let wrong = ask(json!({"type": "use-server", "address": "nonsense://"}));
        assert_eq!(
            (&wrong["message"], &wrong["wants_key"]),
            (&json!("That is not the address of a server."), &json!(false))
        );
        assert_eq!(desk.choice().by, By::Codex);

        let answer = ask(json!({"type": "use-server", "address": server.address, "key": "secret"}));
        assert_eq!(answer["chosen"], json!({"by": "server", "model": "qwen3:32b"}));
        assert_eq!(answer["server"], format!("{}/v1", server.address));
        assert_eq!(desk.choice().by, By::Server);

        let small = |server| json!({"type": "translate-with", "by": "server", "model": "small", "server": server});
        assert_eq!(ask(small("https://elsewhere/v1".into()))["type"], "problem");
        assert_eq!(desk.choice().model.as_str(), "qwen3:32b");
        assert_eq!(ask(small(answer["server"].clone())), json!({"type": "chosen"}));
        assert_eq!(desk.choice().model.as_str(), "small");
    }

    #[test]
    fn the_popup_sees_and_changes_which_claude_account_it_is_and_whether_others_take_over() {
        let desk = Desk::new(By::Codex, "");
        pretend::claude(desk.home(), &pretend::who_is("me@example.org", "Mine"));
        desk.account(".claude-work", &pretend::who_is("me@work.example", "Work"));
        let (mut browser, _server) = Browser::open_with(Store::new(desk.home().into()), desk.chooser());
        let mut ask = |request: Value| {
            browser.say(&request.to_string());
            browser.hear()
        };
        let before = ask(json!({"type": "translators"}));
        let accounts = &before["offers"][0]["accounts"];
        assert_eq!((&accounts[0]["name"], &accounts[1]["name"]), (&json!("me@example.org"), &json!("me@work.example")));
        assert_eq!((&before["only"], &before["others"][0]["by"]), (&json!(false), &json!("claude")));
        let switch = |by| json!({"type": "take-over", "allowed": false, "by": by, "model": "", "account": ""});
        assert_eq!(ask(switch("claude"))["type"], "problem", "it is not the one who translates");
        assert_eq!(ask(switch("codex")), json!({"type": "chosen"}));
        let request = json!({"type": "translate-with", "by": "claude", "model": "", "account": accounts[1]["folder"]});
        assert_eq!(ask(request), json!({"type": "chosen"}));
        let after = ask(json!({"type": "translators"}));
        assert_eq!(after["chosen"]["account"], accounts[1]["folder"]);
        assert_eq!((&after["only"], &after["others"]), (&json!(true), &json!([])));
    }

    #[test]
    fn the_log_does_not_grow_for_ever() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new/helper.log");
        writeln!(open_log(&path).unwrap(), "one").unwrap();
        writeln!(open_log(&path).unwrap(), "two").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntwo\n");
        fs::write(&path, vec![b'x'; LONGEST_LOG as usize + 1]).unwrap();
        writeln!(open_log(&path).unwrap(), "three").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "three\n");
    }
}
