//! What the browser and this program say to each other. Every message is JSON with its length in front, which is how
//! browsers talk to local programs ("native messaging").

use std::io::{Read, Write};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    cues::Cue,
    settings::{Address, Choice},
    translate::Overview,
    video::VideoId,
};

/// Browsers may send far more, but no request of ours comes near this.
const LONGEST_REQUEST: u32 = 64 * 1024;

#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Request {
    /// Subtitles were switched on, or the browser lost touch and wants to carry on.
    Watch { video: VideoId, position: f64 },
    /// Where the viewer is now, so that part is made first.
    Position { video: VideoId, position: f64 },
    /// Nobody has subtitles on for this video any more.
    Stop { video: VideoId },
}

/// What the popup wants to know or change.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum PopupRequest {
    /// Who can translate?
    Translators,
    /// This one should translate from now on.
    TranslateWith {
        #[serde(flatten)]
        choice: Choice,
        /// The server that the menu showed, if this is one of its models.
        server: Option<Address>,
    },
    /// This server should translate from now on, if it answers.
    UseServer { address: String, key: Option<String> },
    /// Whether others may take over if the chosen one cannot translate.
    TakeOver {
        allowed: bool,
        /// Who that is in the menu.
        #[serde(flatten)]
        shown: Choice,
    },
}

/// Anything the browser may say.
#[derive(Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Message {
    Page(Request),
    Popup(PopupRequest),
}

/// Every request of the popup gets exactly one of these.
#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum PopupAnswer {
    Translators(Overview),
    Chosen,
    /// It could not be done.
    Problem {
        message: String,
        /// Whether it might work with a key, or with another one.
        wants_key: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Downloading,
    Working,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Update {
    Progress {
        video: VideoId,
        status: Status,
        /// Pieces finished, and pieces in all. Both are 0 until the sound is here.
        done: usize,
        total: usize,
        /// For the viewer: why it failed, or what is not quite right.
        message: String,
    },
    /// A finished stretch of the video, in seconds, with the subtitles in it (there may be none).
    Lines { video: VideoId, from: f64, to: f64, lines: Vec<Cue> },
}

/// The next message, or None when the browser has closed the connection.
pub fn read(input: &mut impl Read) -> Result<Option<Vec<u8>>> {
    let mut first = [0; 1];
    if input.read(&mut first).context("could not listen to the browser")? == 0 {
        return Ok(None);
    }
    let mut rest = [0; 3];
    input.read_exact(&mut rest).context("the browser stopped in the middle of a message")?;
    let length = u32::from_ne_bytes([first[0], rest[0], rest[1], rest[2]]);
    ensure!(length <= LONGEST_REQUEST, "the browser sent a message of {length} bytes");
    let mut body = vec![0; length as usize];
    input.read_exact(&mut body).context("the browser stopped in the middle of a message")?;
    Ok(Some(body))
}

pub fn write(output: &mut impl Write, message: &impl Serialize) -> Result<()> {
    let body = serde_json::to_vec(message)?;
    let length = u32::try_from(body.len()).context("the message is too long")?;
    output.write_all(&length.to_ne_bytes())?;
    output.write_all(&body)?;
    output.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::env;

    use serde_json::{Value, json};

    use super::*;
    use crate::{
        settings::{AccountFolder, By, Model},
        translate::{Account, Offer},
    };

    fn framed(body: &str) -> Vec<u8> {
        [&(body.len() as u32).to_ne_bytes(), body.as_bytes()].concat()
    }

    fn video() -> VideoId {
        VideoId::find("abcDEF12_-x").unwrap()
    }

    #[test]
    fn reads_messages_one_by_one_until_the_browser_hangs_up() {
        let bytes = [framed("{\"a\":1}"), framed("{}")].concat();
        let mut input = bytes.as_slice();
        assert_eq!(read(&mut input).unwrap().as_deref(), Some(&b"{\"a\":1}"[..]));
        assert_eq!(read(&mut input).unwrap().as_deref(), Some(&b"{}"[..]));
        assert_eq!(read(&mut input).unwrap(), None);
    }

    #[test]
    fn refuses_a_message_that_is_cut_off_or_absurdly_long() {
        assert!(read(&mut &framed("{\"a\":1}")[..6]).is_err());
        assert!(read(&mut &u32::MAX.to_ne_bytes()[..]).is_err());
    }

    #[test]
    fn understands_what_the_extension_sends() {
        let parse = |text: &str| serde_json::from_str::<Request>(text);
        assert_eq!(
            parse(r#"{"type":"watch","video":"abcDEF12_-x","position":12.5}"#).unwrap(),
            Request::Watch { video: video(), position: 12.5 }
        );
        assert_eq!(
            parse(r#"{"type":"position","video":"abcDEF12_-x","position":70}"#).unwrap(),
            Request::Position { video: video(), position: 70.0 }
        );
        assert_eq!(parse(r#"{"type":"stop","video":"abcDEF12_-x"}"#).unwrap(), Request::Stop { video: video() });
        assert!(parse(r#"{"type":"watch","video":"../../etc/pw","position":0}"#).is_err());
        assert!(parse(r#"{"type":"format-disk"}"#).is_err());
    }

    #[test]
    fn understands_what_the_popup_sends() {
        let parse = |text: &str| serde_json::from_str::<Message>(text);
        let with = |by, server: Option<&str>| PopupRequest::TranslateWith {
            choice: Choice::new(by, Model::try_from("gemma4:12b".to_owned()).unwrap()),
            server: server.map(|address| Address::try_from(address.to_owned()).unwrap()),
        };
        let work = env::temp_dir().join("work");
        let account = Some(AccountFolder::try_from(work.clone()).unwrap());
        let at_work = Choice { account, ..Choice::new(By::Claude, Model::try_from("gemma4:12b".to_owned()).unwrap()) };
        for (text, meant) in [
            (r#"{"type":"translators"}"#, PopupRequest::Translators),
            (r#"{"type":"translate-with","by":"ollama","model":"gemma4:12b"}"#, with(By::Ollama, None)),
            (
                r#"{"type":"translate-with","by":"server","model":"gemma4:12b","server":"http://attic:1/v1"}"#,
                with(By::Server, Some("http://attic:1")),
            ),
            (
                &json!({"type": "translate-with", "by": "claude", "model": "gemma4:12b", "account": work}).to_string(),
                PopupRequest::TranslateWith { choice: at_work, server: None },
            ),
            (
                r#"{"type":"take-over","allowed":false,"by":"codex","model":"","account":""}"#,
                PopupRequest::TakeOver {
                    allowed: false,
                    shown: Choice {
                        account: Some(AccountFolder::default()),
                        ..Choice::new(By::Codex, Model::default())
                    },
                },
            ),
            (
                r#"{"type":"use-server","address":"localhost:1234"}"#,
                PopupRequest::UseServer { address: "localhost:1234".into(), key: None },
            ),
        ] {
            assert_eq!(parse(text).unwrap(), Message::Popup(meant));
        }
        let stop = parse(r#"{"type":"stop","video":"abcDEF12_-x"}"#).unwrap();
        assert_eq!(stop, Message::Page(Request::Stop { video: video() }));
        assert!(parse(r#"{"type":"translate-with","by":"somebody"}"#).is_err());
        assert!(parse(r#"{"type":"translate-with","by":"claude","model":"","account":"work"}"#).is_err());
        assert!(parse(r#"{"type":"format-disk"}"#).is_err());
    }

    #[test]
    fn answers_the_popup_in_the_way_it_expects() {
        let as_json = |answer: PopupAnswer| serde_json::to_value(answer).unwrap();
        let problem = PopupAnswer::Problem { message: "No.".into(), wants_key: true };
        assert_eq!(as_json(problem), json!({"type": "problem", "message": "No.", "wants_key": true}));
        assert_eq!(as_json(PopupAnswer::Chosen), json!({"type": "chosen"}));
        let work = AccountFolder::try_from(env::temp_dir().join("work")).unwrap();
        let account = Account { folder: work.clone(), name: "me@work.example".into(), ..Account::default() };
        let at_work = Choice { account: Some(work.clone()), ..Choice::default() };
        let overview = Overview {
            chosen: Some(Choice::default()),
            offers: vec![
                Offer { by: By::Claude, models: vec![], accounts: vec![account], problem: "" },
                Offer { by: By::Codex, models: vec![], accounts: vec![], problem: "not installed" },
            ],
            server: None,
            others: vec![at_work],
            only: false,
            sign_in: "claude auth login".into(),
            problem: String::new(),
        };
        assert_eq!(
            as_json(PopupAnswer::Translators(overview)),
            json!({"type": "translators", "chosen": {"by": "claude", "model": ""}, "server": null, "problem": "",
                   "others": [{"by": "claude", "model": "", "account": work}], "only": false,
                   "sign_in": "claude auth login",
                   "offers": [{"by": "claude", "models": [], "problem": "",
                               "accounts": [{"folder": work, "name": "me@work.example", "problem": ""}]},
                              {"by": "codex", "models": [], "problem": "not installed"}]})
        );
    }

    #[test]
    fn writes_what_the_extension_expects() {
        let mut output = Vec::new();
        let progress =
            Update::Progress { video: video(), status: Status::Working, done: 1, total: 9, message: String::new() };
        let cue = Cue { start: 1.004, end: 2.5, text: "Hi".into(), source: "Szia".into() };
        let lines = Update::Lines { video: video(), from: 0.0, to: 60.0, lines: vec![cue] };
        write(&mut output, &progress).unwrap();
        write(&mut output, &lines).unwrap();

        let mut input = output.as_slice();
        let mut next = || -> Value { serde_json::from_slice(&read(&mut input).unwrap().unwrap()).unwrap() };
        assert_eq!(
            next(),
            json!({"type": "progress", "video": "abcDEF12_-x", "status": "working",
                   "done": 1, "total": 9, "message": ""})
        );
        assert_eq!(
            next(),
            json!({"type": "lines", "video": "abcDEF12_-x", "from": 0.0, "to": 60.0,
                   "lines": [{"s": 1.0, "e": 2.5, "t": "Hi", "o": "Szia"}]})
        );
    }
}
