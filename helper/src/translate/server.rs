//! Servers with language models that speak the same language as OpenAI's. That is nearly all of them: Ollama, LM Studio,
//! llama.cpp, vLLM, Jan and so on at home, and most companies on the internet.

use std::{error::Error, fmt, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Deserializer, Value, json};

use super::{Question, TASK, shortened};
use crate::{
    programs::TookTooLong,
    settings::{Model, Server},
    web::{Reply, Web},
};

/// Some companies have hundreds of them. Browsers end husub if a message is longer than 1 MB.
const MOST_MODELS: usize = 1000;
/// Most servers can only hold a model to an object, and not to a bare list.
const REPLY: &str = r#"Reply with only JSON, like {"lines": ["first translation", "second translation"]}."#;

/// Where a server takes questions.
const QUESTIONS: &str = "/chat/completions";
/// How much a model may write, in tokens (short words, or parts of long ones). Some think before they answer. One that
/// has got stuck would go on for ever.
const MOST_TOKENS: u32 = 6000;
/// How freely a model may choose its words when its first answer was of no use. 0 always gives the same answer.
const FREER: f32 = 0.5;

/// The server does not let us in without a key, or not with this one.
#[derive(Debug)]
pub struct WantsKey {
    has_key: bool,
}

impl fmt::Display for WantsKey {
    fn fmt(&self, text: &mut fmt::Formatter) -> fmt::Result {
        text.write_str(if self.has_key { "This server does not know this key." } else { "This server wants a key." })
    }
}

impl Error for WantsKey {}

/// `name` is what the viewer knows the server by.
pub fn ask(web: &Web, name: &str, server: &Server, question: &Question) -> Result<String> {
    let ask = |body: &Value| {
        let reply = web.ask(&server.address, QUESTIONS, &server.key, Some(&body.to_string()), question.patience);
        reply.map_err(|error| match error.is::<TookTooLong>() {
            true => error.context(format!("{name} took too long. A smaller model may be fast enough.")),
            false => error,
        })
    };
    let [full, strict, plain] = &bodies(question);
    let mut reply = ask(full)?;
    for simpler in [strict, plain] {
        // This is how a server says that it does not understand something in the question.
        if matches!(reply.status, 400 | 422) {
            reply = ask(simpler)?;
        }
    }
    let said = &understood(name, server, &reply)?["choices"][0];
    let text = |part: &str| said["message"][part].as_str().filter(|text| !text.is_empty());
    let answer = text("content")
        .with_context(|| format!("{name} says: {}", reason(server, text("refusal").unwrap_or("nothing at all"))))?;
    // It had to stop when it had written too much. What it was thinking at that moment can look like an answer.
    let is_whole = said["finish_reason"] != "length" || serde_json::from_str::<Value>(answer).is_ok();
    ensure!(is_whole, "{name} was cut off in the middle of an answer.");
    Ok(answer.to_owned())
}

/// The same question in three ways. The first holds the model to one text per line, without which small ones forget
/// quotes or lines, and lets it answer without thinking first. The answer to the first two comes bit by bit, so that we
/// notice whether the model is only slow or has got stuck. Not every server knows all of that.
fn bodies(question: &Question) -> [Value; 3] {
    let text = format!("{TASK} {REPLY}\n\n{}", question.text);
    let plain = json!({"model": question.model, "messages": [{"role": "user", "content": text}]});
    let count = question.lines.len();
    let lines = json!({"type": "array", "items": {"type": "string"}, "minItems": count, "maxItems": count});
    let schema = json!({"type": "object", "properties": {"lines": lines}, "required": ["lines"],
        "additionalProperties": false});
    let format = json!({"type": "json_schema",
        "json_schema": {"name": "translation", "strict": true, "schema": schema}});
    let strict = with(&plain, json!({"response_format": format, "stream": true}));
    let calm = json!({"temperature": if question.is_second { FREER } else { 0.0 }, "max_tokens": MOST_TOKENS,
        "reasoning_effort": "none", "chat_template_kwargs": {"enable_thinking": false}});
    [with(&strict, calm), strict, plain]
}

/// The same object with more in it.
fn with(object: &Value, more: Value) -> Value {
    let parts = [object.clone(), more].into_iter().filter_map(|part| part.as_object().cloned()).flatten();
    Value::Object(parts.collect())
}

/// The names of the language models it has.
pub fn models(web: &Web, name: &str, server: &Server, limit: Duration) -> Result<Vec<Model>> {
    let reply = web.ask(&server.address, "/models", &server.key, None, limit)?;
    lets_us_in(server, &reply)?;
    let said = understood(name, server, &reply)?;
    let list = said["data"].as_array().with_context(|| format!("{name} does not say which models it has."))?;
    Ok(list.iter().filter_map(|model| language_model(model["id"].as_str()?)).take(MOST_MODELS).collect())
}

/// Some servers show their models to everybody and only want a key for the questions. This asks one that is empty, so
/// that it costs nothing. Whatever else the server says to that does not matter.
pub fn knock(web: &Web, server: &Server, limit: Duration) -> Result<()> {
    let reply = web.ask(&server.address, QUESTIONS, &server.key, Some("{}"), limit);
    reply.map_or(Ok(()), |reply| lets_us_in(server, &reply))
}

/// An error if the server wants a key, or another one. Some say 403 for that, but with a key it can also mean something
/// else.
fn lets_us_in(server: &Server, reply: &Reply) -> Result<()> {
    let has_key = !server.key.is_empty();
    ensure!(reply.status != 401 && (reply.status != 403 || has_key), WantsKey { has_key });
    Ok(())
}

/// Servers also have models that only turn text into numbers.
pub fn language_model(name: &str) -> Option<Model> {
    let can_translate = !name.trim().is_empty() && !name.to_lowercase().contains("embed");
    Model::try_from(name.to_owned()).ok().filter(|_| can_translate)
}

/// What a server says, also if it came bit by bit. None if a bit cannot be read, because a word could be missing then.
fn in_one_piece(body: &str) -> Option<Value> {
    if let Ok(said) = serde_json::from_str(body) {
        return Some(said);
    }
    let body = body.replace("\r\n", "\n");
    let bits = body.split("\n\n").map(objects).collect::<Option<Vec<_>>>()?.concat();
    if let Some(error) = bits.iter().find(|bit| !bit["error"].is_null()) {
        return Some(error.clone());
    }
    let bits: Vec<_> = bits.iter().map(|bit| &bit["choices"][0]).collect();
    let all = |part: &str| bits.iter().filter_map(|bit| bit["delta"][part].as_str()).collect::<String>();
    let reason = bits.iter().map(|bit| &bit["finish_reason"]).rfind(|reason| reason.is_string());
    let message = json!({"content": all("content"), "refusal": all("refusal")});
    Some(json!({"choices": [{"message": message, "finish_reason": reason}]}))
}

/// The JSON in one bit. That can have several lines, which start with "data:" and belong together. Some servers put more
/// than one object into it, or leave out the "data:" when something goes wrong.
fn objects(bit: &str) -> Option<Vec<Value>> {
    // Lines such as "event: message" or ": still busy" do not matter.
    let is_other = |line: &str| {
        let name = line.split(':').next().unwrap_or_default();
        name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    };
    let lines = bit.lines().filter_map(|line| line.strip_prefix("data:").or((!is_other(line)).then_some(line)));
    let text = lines.collect::<Vec<_>>().join("\n");
    let mut found = Deserializer::from_str(&text).into_iter();
    let objects = found.by_ref().map_while(Result::ok).filter(Value::is_object).collect();
    // What comes after them may be "[DONE]", but not half an object.
    (!text[found.byte_offset()..].contains('{')).then_some(objects)
}

/// What the server says, or an error with its own reason. Every kind of server puts that somewhere else, and some say
/// only in the answer itself that there is none.
fn understood(name: &str, server: &Server, reply: &Reply) -> Result<Value> {
    let said = in_one_piece(&reply.body);
    let is_fine = reply.status == 200;
    ensure!(!is_fine || said.is_some(), "{name} gave an answer that cannot be read.");
    let said = said.unwrap_or_default();
    let error = said.get("error").filter(|error| !error.is_null());
    if is_fine && error.is_none() {
        return Ok(said);
    }
    if !server.key.is_empty() {
        // Some repeat a part of the key if they do not know it.
        lets_us_in(server, reply)?;
    }
    let places = ["/error/message", "/error", "/detail", "/message"];
    let known = places.iter().find_map(|&place| said.pointer(place)?.as_str());
    let other = error.filter(|_| is_fine).map(Value::to_string);
    let other = other.unwrap_or_else(|| format!("HTTP error {}", reply.status));
    bail!("{name} says: {}", reason(server, known.unwrap_or(&other)))
}

/// What a server gives as its reason. It ends up above the video and in the log, and some servers repeat the key.
fn reason(server: &Server, said: &str) -> String {
    match server.key.as_str() {
        "" => shortened(said),
        key => shortened(&said.replace(key, "***")),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Value, json};

    use super::*;
    use crate::{
        pretend::{self, Asked},
        programs::Programs,
        settings::{Address, By},
        translate::desk::{Desk, names},
        web::Patience,
    };

    fn reply(content: &str) -> (u16, String) {
        (200, json!({"choices": [{"message": {"role": "assistant", "content": content}}]}).to_string())
    }

    /// A desk with a server that answers like this.
    fn desk(answer: impl Fn(&Value) -> (u16, String) + Send + 'static) -> (Desk, pretend::Server) {
        let server = pretend::Server::start(move |asked: &Asked| answer(&serde_json::from_str(&asked.body).unwrap()));
        let desk = Desk::new(By::Server, "some-model");
        desk.use_server(&server.address, "secret");
        (desk, server)
    }

    #[test]
    fn asks_for_one_translation_per_line_without_any_thinking() {
        let (mut desk, server) = desk(|_| reply(r#"{"lines": ["Hi!", "Good day"]}"#));
        assert_eq!(desk.translate(&["Szia!", "Jó napot"]).unwrap(), ["Hi!", "Good day"]);
        let [asked] = &server.asked()[..] else { panic!("asked more than once") };
        assert_eq!(asked.what, "POST /v1/chat/completions");
        assert!(asked.headers.contains("authorization: bearer secret\r\n"), "{}", asked.headers);
        let body: Value = serde_json::from_str(&asked.body).unwrap();
        assert_eq!((&body["model"], &body["stream"]), (&json!("some-model"), &json!(true)));
        assert_eq!((body["temperature"].as_f64(), &body["reasoning_effort"]), (Some(0.0), &json!("none")));
        assert!(
            body["max_tokens"].as_u64().is_some_and(|most| most > 1000),
            "a model that is stuck has to stop: {body}"
        );
        assert_eq!(body["messages"].as_array().unwrap().len(), 1, "some models know no other kind of message");
        let text = body["messages"][0]["content"].as_str().unwrap();
        assert!(text.contains("You translate video subtitles") && text.contains(r#"["Szia!","Jó napot"]"#), "{text}");
        let lines = &body["response_format"]["json_schema"]["schema"]["properties"]["lines"];
        assert_eq!((&lines["minItems"], &lines["maxItems"]), (&json!(2), &json!(2)));
    }

    #[test]
    fn asks_more_simply_if_the_server_does_not_understand_everything() {
        for (status, hard) in [(400, "reasoning_effort"), (422, "response_format"), (400, "stream")] {
            let (mut desk, server) = desk(move |body| match body.get(hard) {
                Some(_) => (status, json!({"error": {"message": format!("Unknown parameter: {hard}")}}).to_string()),
                None => reply("Of course!\n```json\n[\"Hi\"]\n```"),
            });
            assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
            let last: Value = serde_json::from_str(&server.asked().last().unwrap().body).unwrap();
            assert_eq!(last.get("response_format").is_some(), hard == "reasoning_effort", "only as simple as needed");
        }
    }

    /// What servers send when they show that they are still busy.
    fn bits(bits: &[Value]) -> (u16, String) {
        let lines: Vec<_> = bits.iter().map(|bit| format!("data: {bit}\r\n\r\n")).collect();
        (200, format!(": getting ready\r\n\r\n{}data: [DONE]\r\n\r\n", lines.concat()))
    }

    fn bit(text: &str) -> Value {
        json!({"object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {"content": text}}]})
    }

    #[test]
    fn an_answer_can_come_bit_by_bit() {
        let first = json!({"choices": [{"delta": {"role": "assistant", "content": null, "reasoning": "[No]"}}]});
        let last = json!({"choices": [], "usage": {"total_tokens": 9}, "error": null});
        let all = [first, bit("{\"lines\": "), bit("[\"Hi, \\\"Pé"), bit("ter\\\"\"]}"), last];
        let (mut desk, _server) = desk(move |_| bits(&all));
        assert_eq!(desk.translate(&["Szia, \"Péter\""]).unwrap(), ["Hi, \"Péter\""]);
    }

    #[test]
    fn a_bit_can_have_several_lines() {
        let (start, end) = (bit("{\"lines\": [\"I do ").to_string(), bit("agree\"]}").to_string());
        let not =
            "event: message\nx-trace: abc\ndata: {\"choices\": [\ndata: {\"delta\": {\"content\": \"not \"}}]}\n\n";
        let whole = format!("data: {start}\n\n{not}data: {end}\n\ndata: [DONE]\n\n");
        // Not every server leaves a line free between two bits.
        let close = format!("data: {start}\n{}data: {end}\ndata: [DONE]\n", not.trim_end().to_owned() + "\n");
        for body in [whole, close] {
            let (mut desk, _server) = desk(move |_| (200, body.clone()));
            assert_eq!(desk.translate(&["Nem értek egyet"]).unwrap(), ["I do not agree"]);
        }
        let broken = "data: {\"error\":\ndata: {\"message\": \"out of memory\"}}\n\n";
        let body = format!("data: {}\n\n{broken}", bit("[\"Hi\"]"));
        let (mut desk, _server) = desk(move |_| (200, body.clone()));
        assert_eq!(desk.translate(&["Szia"]).unwrap_err().to_string(), "The server says: out of memory");
    }

    #[test]
    fn a_bit_that_cannot_be_read_is_not_simply_left_out() {
        let bits =
            [bit("[\"I do ").to_string(), "{\"choices\": [{\"delta\": \"not".into(), bit("agree\"]").to_string()];
        let body = bits.map(|bit| format!("data: {bit}\n\n")).concat();
        let (mut desk, _server) = desk(move |_| (200, body.clone()));
        let error = desk.translate(&["Nem értek egyet"]).unwrap_err().to_string();
        assert_eq!(error, "The server gave an answer that cannot be read.");
    }

    /// The same as if everything had come at once, together with the reason why the model stopped.
    fn stopped(text: &str, reason: &str) -> [(u16, String); 2] {
        let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": reason}]});
        let whole = json!({"choices": [{"message": {"content": text}, "finish_reason": reason}]});
        [bits(&[bit(text), end]), (200, whole.to_string())]
    }

    #[test]
    fn half_an_answer_is_none() {
        let thinking = "<think>The line is [\"Szia\"], so";
        for (text, reason, expected) in [
            (r#"{"lines": ["Hi"]} "#, "length", None),
            (r#"["Hi"] is what I would say, but"#, "stop", None),
            (r#"["Hi"] is what I would say, but"#, "length", Some("was cut off in the middle of an answer.")),
            (thinking, "length", Some("was cut off in the middle of an answer.")),
            (thinking, "stop", Some("did not reply with a list.")),
        ] {
            for reply in stopped(text, reason) {
                let (mut desk, _server) = desk(move |_| reply.clone());
                let outcome = desk.translate(&["Szia"]);
                match expected {
                    None => assert_eq!(outcome.unwrap(), ["Hi"], "{text}"),
                    Some(problem) => {
                        assert_eq!(outcome.unwrap_err().to_string(), format!("The server {problem}"), "{text}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_model_can_refuse() {
        // Some servers repeat the key.
        let refusal = json!({"choices": [{"message": {"content": null, "refusal": "Not for secret."}}]}).to_string();
        let half = |text: &str| json!({"choices": [{"delta": {"refusal": text}}]});
        for reply in [(200, refusal), bits(&[half("Not for sec"), half("ret.")])] {
            let (mut desk, _server) = desk(move |_| reply.clone());
            assert_eq!(desk.translate(&["Szia"]).unwrap_err().to_string(), "The server says: Not for ***.");
        }
    }

    #[test]
    fn something_can_go_wrong_in_the_middle_of_an_answer() {
        let half = || bits(&[bit("{\"lines\": [\"Hi\"")]).1;
        for (body, expected) in [
            (bits(&[bit("{\"lin"), json!({"error": {"message": "out of memory"}})]).1, "out of memory"),
            (half() + "{\"error\": \"the model has crashed\"}\n", "the model has crashed"),
            (bits(&[]).1, "nothing at all"),
        ] {
            let (mut desk, _server) = desk(move |_| (200, body.clone()));
            let error = desk.translate(&["Szia"]).unwrap_err().to_string();
            assert_eq!(error, format!("The server says: {expected}"));
        }
        let (mut desk, _server) = desk(move |_| (200, half()));
        assert_eq!(desk.translate(&["Szia"]).unwrap_err().to_string(), "The server did not reply with a list.");
    }

    #[test]
    fn the_second_question_is_a_little_different_because_the_same_one_gets_the_same_answer() {
        let (mut desk, server) = desk(|body| reply(if body["temperature"] == 0.0 { "[]" } else { r#"["Hi"]"# }));
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
        assert_eq!(server.asked().len(), 2);
    }

    #[test]
    fn what_a_model_thinks_aloud_does_not_count() {
        let (mut desk, _server) = desk(|_| reply("<think>[1, 2]? No, [\"Hello\"].</think>{\"lines\": [\"Hi\"]}"));
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
    }

    #[test]
    fn passes_on_what_the_server_complains_about() {
        for (status, body, expected) in [
            (404, r#"{"error": {"message": "model 'some-model' not found"}}"#, "model 'some-model' not found"),
            (500, r#"{"error": "out of memory"}"#, "out of memory"),
            (403, r#"{"detail": "Not for\n secret."}"#, "Not for ***."),
            (400, r#"{"object": "error", "message": "too long"}"#, "too long"),
            (502, "<html>\n<h1>Bad gateway</h1>", "HTTP error 502"),
            (502, "<style>h1 {color: red}</style>\n<h1>Bad gateway</h1>", "HTTP error 502"),
            (200, r#"{"choices": []}"#, "nothing at all"),
            // Some say in the answer itself that there is none.
            (200, r#"{"error": {"message": "overloaded", "code": 502}, "choices": []}"#, "overloaded"),
            (200, r#"{"error": {"code": 502}}"#, r#"{"code":502}"#),
        ] {
            let (mut desk, _server) = desk(move |_| (status, body.into()));
            let error = desk.translate(&["Szia"]).unwrap_err().to_string();
            assert_eq!(error, format!("The server says: {expected}"));
        }
    }

    #[test]
    fn nobody_gets_to_read_a_key_that_the_server_does_not_know() {
        // OpenAI repeats half of it.
        let (mut desk, _server) = desk(|_| (401, r#"{"error": {"message": "Incorrect API key: sec***"}}"#.into()));
        let error = desk.translate(&["Szia"]).unwrap_err();
        assert_eq!(error.to_string(), "This server does not know this key.");
        assert!(error.is::<WantsKey>());
    }

    #[test]
    fn an_answer_that_mentions_that_there_was_no_error_is_fine() {
        let body = json!({"error": null, "choices": [{"message": {"content": "[\"Hi\"]"}}]}).to_string();
        let (mut desk, _server) = desk(move |_| (200, body.clone()));
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
    }

    #[test]
    fn a_model_that_was_too_slow_gets_a_second_chance_but_not_if_it_would_take_for_ever() {
        for (silence, runs) in [(Duration::from_secs(60), "\n\n"), (Duration::from_millis(100), "\n")] {
            let mut desk = Desk::new(By::Server, "some-model");
            desk.use_server("http://127.0.0.1:1", "");
            let script = "echo >> \"$here/runs\"; sleep 1; echo 'curl: (28) Operation timed out' >&2; exit 28";
            desk.program("curl", script);
            desk.translator.at_home = Patience { whole: Duration::from_secs(1), silence };
            let error = desk.translate(&["Szia"]).unwrap_err().to_string();
            assert_eq!(error, "The server took too long. A smaller model may be fast enough.");
            assert_eq!(desk.read("runs"), runs, "{silence:?}");
        }
    }

    #[test]
    fn says_so_when_there_is_no_server() {
        let desk = Desk::new(By::Server, "some-model");
        desk.use_server("http://127.0.0.1:1", "");
        let mut desk = desk;
        let error = desk.translate(&["Szia"]).unwrap_err().to_string();
        assert_eq!(error, "Nothing answers at 127.0.0.1:1.");
        let error = Desk::new(By::Server, "some-model").translate(&["Szia"]).unwrap_err().to_string();
        assert_eq!(error, "The address of the server is not known.");
    }

    #[test]
    fn knows_the_models_that_can_translate() {
        let list = r#"{"object": "list", "data": [{"id": "qwen3:32b"}, {"id": "nomic-embed-text"}, {"id": " "},
            {"id": ""}, {"id": 7}, {"id": "gemma4"}]}"#;
        let server = pretend::Server::start(|_| (200, list.into()));
        let nowhere = std::path::Path::new("/nowhere");
        let web = Web::new(Arc::new(Programs::new(pretend::path(nowhere))));
        let ask = |address: &str| {
            let address = Address::try_from(address.to_owned()).unwrap();
            models(&web, "The server", &Server { address, key: String::new() }, Duration::from_secs(20))
        };
        assert_eq!(names(&ask(&server.address).unwrap()), ["qwen3:32b", "gemma4"]);
        assert_eq!(server.asked()[0].what, "GET /v1/models");
        let shop = pretend::Server::start(|_| (200, "<html>Welcome to our shop".into()));
        assert_eq!(ask(&shop.address).unwrap_err().to_string(), "The server does not say which models it has.");
        let endless = pretend::Server::start(|_| {
            let models: Vec<_> = (0..5000).map(|number| json!({"id": format!("model-{number}")})).collect();
            (200, json!({"data": models}).to_string())
        });
        assert_eq!(ask(&endless.address).unwrap().len(), MOST_MODELS, "browsers hang up when a message is too long");
    }
}
