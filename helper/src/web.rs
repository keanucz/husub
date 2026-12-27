//! Asking servers something, with curl. macOS, Windows and nearly every Linux bring it along, it trusts the same
//! certificates as the rest of the computer, and it ends together with husub like every other program husub runs.

use std::{
    io::{self, Read},
    process::ChildStdout,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};

use crate::{
    programs::{Programs, TookTooLong},
    settings::Address,
};

/// How long a server may take to pick up, in seconds.
const PICK_UP: &str = "5";
/// curl keeps the time itself and explains what took so long. This is only for when that goes wrong.
const SPARE: Duration = Duration::from_secs(5);
/// Far more than the answer to any question of ours, also if it comes one word at a time.
const LONGEST_REPLY: u64 = 16 * 1024 * 1024;
/// How curl's complaint starts when no program is listening at the address.
const NOBODY_THERE: &str = "curl: (7";
/// And when the one that does cannot agree on an encryption with us. Most have none at all.
const NOT_ENCRYPTED: &str = "curl: (35";
/// And when it had to stop waiting, either for somebody to pick up or for the rest of the answer.
const STOPPED_WAITING: &str = "curl: (28";

pub struct Web {
    programs: Arc<Programs>,
}

/// How long a server may take.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// Until it has said everything.
    pub whole: Duration,
    /// Until it says the next bit, in whole seconds. curl notices this a few seconds late.
    pub silence: Duration,
}

impl From<Duration> for Patience {
    fn from(limit: Duration) -> Self {
        Self { whole: limit, silence: limit }
    }
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

impl Web {
    pub fn new(programs: Arc<Programs>) -> Self {
        Self { programs }
    }

    /// Asks for the page at `address` + `page`, or sends `body` there if there is one.
    pub fn ask(
        &self,
        to: &Address,
        page: &str,
        key: &str,
        body: Option<&str>,
        patience: impl Into<Patience>,
    ) -> Result<Reply> {
        let Patience { whole, silence } = patience.into();
        let mut command = self.programs.command("curl")?;
        // The user's own curl settings stay out of it, which only works if -q comes first.
        command.args(["-q", "--silent", "--show-error", "--globoff", "--proto", "=http,https"]);
        command.args(["--connect-timeout", PICK_UP, "--max-time", &whole.as_secs_f64().to_string()]);
        command.args(["--speed-limit", "1", "--speed-time", &silence.as_secs().max(1).to_string()]);
        command.args(["--write-out", "\\n%{http_code}", "--config", "-"]);
        // A proxy can belong to anybody, and what we ask at home is not even encrypted.
        if to.is_near() {
            command.args(["--noproxy", "*"]);
        }
        let start = Instant::now();
        let done = self.programs.run(command, &settings(to, page, key, body), whole + SPARE, read)?;
        if !done.ok {
            let ((number, reason), place) = (reason(&done.errors), to.place());
            match number {
                STOPPED_WAITING if start.elapsed() >= whole.min(silence) => bail!(TookTooLong(place.into())),
                NOBODY_THERE => bail!("Nothing answers at {place}."),
                NOT_ENCRYPTED => {
                    bail!(
                        "{place} cannot be reached: {reason}. If it has no encryption, begin its address with http://"
                    )
                }
                _ => bail!("{place} cannot be reached: {reason}"),
            }
        }
        let (body, status) = done.output.rsplit_once('\n').context("curl did not say how it went")?;
        Ok(Reply { status: status.parse().context("curl did not say how it went")?, body: body.to_owned() })
    }
}

/// What curl complained about, with the number it gives that kind of problem in front. Sometimes it goes on to explain
/// what that means.
pub fn reason(errors: &str) -> (&str, &str) {
    let mut lines = errors.trim().lines().rev();
    let said = lines.clone().find(|line| line.starts_with("curl: (")).or(lines.next()).unwrap_or("curl gave no reason");
    said.split_once(") ").unwrap_or(("", said))
}

/// What curl should do, in its own language. This goes in through its input, because everybody on this computer can see
/// the words that a program was started with.
fn settings(to: &Address, page: &str, key: &str, body: Option<&str>) -> String {
    let mut lines = vec![("url", format!("{}{page}", to.as_str()))];
    if !key.is_empty() {
        lines.push(("header", format!("Authorization: Bearer {key}")));
    }
    if let Some(body) = body {
        lines.push(("header", "Content-Type: application/json".into()));
        // Old versions of curl would wait a second for permission to send a longer question.
        lines.push(("header", "Expect:".into()));
        lines.push(("data-raw", body.into()));
    }
    lines.into_iter().map(|(name, value)| format!("{name} = \"{}\"\n", escaped(&value))).collect()
}

fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
}

fn read(output: ChildStdout) -> io::Result<String> {
    let mut bytes = Vec::new();
    output.take(LONGEST_REPLY).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
        time::Instant,
    };

    use super::*;
    use crate::pretend::{self, Server};

    const LONG: Duration = Duration::from_secs(20);

    fn web() -> Web {
        let nowhere = std::path::Path::new("/nowhere");
        Web::new(Arc::new(Programs::new(pretend::path(nowhere))))
    }

    fn address(text: &str) -> Address {
        Address::try_from(text.to_owned()).unwrap()
    }

    #[test]
    fn sends_everything_exactly_as_it_is() {
        let server = Server::start(|asked| (200, asked.body.clone()));
        let body = "{\"text\": \"Szia \\\"Péter\\\"! \\\\ @/etc/hosts %41 [1-3] {a,b} \\n 日本 🙂\"}\t\r\n$HOME";
        // curl would take the end of this address for two of them.
        let server_1_or_2 = address(&format!("{}/[1-2]", server.address));
        let reply = web().ask(&server_1_or_2, "/chat/completions", "secret\"key", Some(body), LONG).unwrap();
        assert_eq!(reply, Reply { status: 200, body: body.into() });
        let [asked] = &server.asked()[..] else { panic!("asked more than once") };
        assert_eq!(asked.what, "POST /[1-2]/chat/completions");
        assert!(asked.headers.contains("content-type: application/json\r\n"), "{}", asked.headers);
        assert!(asked.headers.contains("authorization: bearer secret\"key\r\n"), "{}", asked.headers);
    }

    #[test]
    fn asks_for_a_page_without_a_key_if_there_is_none() {
        let server = Server::start(|_| (404, "no\nsuch page\n".into()));
        let reply = web().ask(&address(&server.address), "/models", "", None, LONG).unwrap();
        assert_eq!(reply, Reply { status: 404, body: "no\nsuch page\n".into() });
        let asked = &server.asked()[0];
        assert_eq!((asked.what.as_str(), asked.body.as_str()), ("GET /v1/models", ""));
        assert!(!asked.headers.contains("authorization"), "{}", asked.headers);
    }

    #[test]
    fn says_what_is_wrong_when_nobody_answers() {
        let error = web().ask(&address("http://127.0.0.1:1"), "/models", "", None, LONG).unwrap_err().to_string();
        assert_eq!(error, "Nothing answers at 127.0.0.1:1.");
        let error = web().ask(&address("http://no.such.host.invalid"), "/models", "", None, LONG).unwrap_err();
        let error = error.to_string();
        assert!(error.starts_with("no.such.host.invalid cannot be reached: ") && !error.contains("curl"), "{error}");
    }

    #[test]
    fn says_what_to_do_about_a_server_without_encryption() {
        let server = Server::start(|_| (200, String::new()));
        let place = server.address.replace("http://", "https://");
        let error = web().ask(&address(&place), "/models", "", None, LONG).unwrap_err().to_string();
        assert!(error.contains("cannot be reached: ") && error.contains("begin its address with http://"), "{error}");
    }

    #[test]
    fn does_not_wait_for_ever() {
        let server = Server::start(|_| {
            thread::sleep(LONG);
            (200, String::new())
        });
        let start = Instant::now();
        let limit = Duration::from_secs(1);
        let error = web().ask(&address(&server.address), "/models", "", None, limit).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(error.is::<TookTooLong>(), "{error}");
        assert_eq!(error.to_string(), format!("{} took too long", address(&server.address).place()));
    }

    /// A server that says something every half a second, and then nothing more without hanging up.
    fn slow_server(bits: usize, hangs_up: bool) -> Address {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let place = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            // Hanging up on a question that nobody has read would look like an accident.
            BufReader::new(&stream).lines().map_while(Result::ok).find(String::is_empty);
            stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").unwrap();
            for _ in 0..bits {
                stream.write_all(b"ha\n").unwrap();
                thread::sleep(Duration::from_millis(500));
            }
            thread::sleep(if hangs_up { Duration::ZERO } else { LONG });
        });
        address(&format!("http://{place}"))
    }

    #[test]
    fn waits_for_as_long_as_a_server_keeps_talking() {
        // curl notices a silence a few seconds late.
        let patience = Patience { whole: LONG, silence: Duration::from_secs(1) };
        let ((busy, _), (stuck, waited)) = thread::scope(|both| {
            let ask = |server: Address| {
                let start = Instant::now();
                (web().ask(&server, "/models", "", None, patience), start.elapsed())
            };
            let busy = both.spawn(move || ask(slow_server(20, true)));
            let stuck = both.spawn(move || ask(slow_server(2, false)));
            (busy.join().unwrap(), stuck.join().unwrap())
        });
        assert_eq!(busy.unwrap(), Reply { status: 200, body: "ha\n".repeat(20) });
        assert!(stuck.unwrap_err().is::<TookTooLong>());
        assert!(waited < LONG * 3 / 4, "{waited:?}");
    }

    #[test]
    fn does_not_take_in_everything_that_a_server_says() {
        let server = Server::start(|_| (200, "x".repeat(LONGEST_REPLY as usize + 1)));
        assert!(web().ask(&address(&server.address), "/models", "", None, LONG).is_err());
    }

    #[test]
    fn a_computer_that_is_switched_off_is_not_only_slow() {
        let folder = tempfile::tempdir().unwrap();
        let script =
            "echo 'curl: (28) Failed to connect to attic port 1234 after 5002 ms: Timeout was reached' >&2; exit 28";
        pretend::program(folder.path(), "curl", script);
        let web = Web::new(Arc::new(Programs::new(pretend::path(folder.path()))));
        let error = web.ask(&address("http://attic:1234"), "/models", "", None, LONG).unwrap_err();
        assert!(!error.is::<TookTooLong>() && error.to_string().contains("Failed to connect to attic"), "{error}");
    }

    #[test]
    fn finds_the_reason_in_what_curl_says() {
        let certificate = "curl: (60) SSL certificate problem: self-signed certificate\nMore details here: \
            https://curl.se/docs/sslcerts.html\n\ncurl failed to verify the legitimacy of the server.\n";
        for (said, reason) in [
            (certificate, ("curl: (60", "SSL certificate problem: self-signed certificate")),
            ("Warning: x\ncurl: (7) Failed to connect\n", ("curl: (7", "Failed to connect")),
            ("dyld: broken", ("", "dyld: broken")),
            ("", ("", "curl gave no reason")),
        ] {
            assert_eq!(super::reason(said), reason);
        }
    }

    #[test]
    fn the_key_and_the_question_do_not_show_up_in_the_list_of_programs() {
        let folder = tempfile::tempdir().unwrap();
        pretend::program(
            folder.path(),
            "curl",
            "printf '%s ' \"$@\" > \"$here/args\"; cat > \"$here/input\"; printf 'ok\\n200'",
        );
        let web = Web::new(Arc::new(Programs::new(pretend::path(folder.path()))));
        let reply = web.ask(&address("localhost:1"), "/x", "secret", Some("question"), LONG).unwrap();
        assert_eq!(reply, Reply { status: 200, body: "ok".into() });
        let (args, input) = (pretend::read(folder.path(), "args"), pretend::read(folder.path(), "input"));
        assert!(!args.contains("secret") && !args.contains("question"), "{args}");
        assert!(input.contains("secret") && input.contains("question"), "{input}");
        assert!(args.starts_with("-q "), "the user's own curl settings stay out of it: {args}");
        assert!(args.contains("--proto =http,https "), "curl can also read files, for instance: {args}");
    }

    #[test]
    fn a_long_question_goes_out_at_once() {
        let server = Server::start(|asked| (200, asked.body.len().to_string()));
        let body = "x".repeat(1_500_000);
        let reply = web().ask(&address(&server.address), "/chat/completions", "", Some(&body), LONG).unwrap();
        assert_eq!(reply.body, "1500000");
        // Otherwise curl waits a second for a permission that most servers never give.
        assert!(!server.asked()[0].headers.contains("expect: "), "{}", server.asked()[0].headers);
    }

    #[test]
    fn a_proxy_is_only_for_servers_elsewhere() {
        let folder = tempfile::tempdir().unwrap();
        pretend::program(folder.path(), "curl", "(printf '%s ' \"$@\"; echo) >> \"$here/args\"; printf '\\n200'");
        let web = Web::new(Arc::new(Programs::new(pretend::path(folder.path()))));
        for place in ["localhost:1", "https://example.org", "attic.lan:1234", "https://192.168.1.20"] {
            web.ask(&address(place), "/models", "", None, LONG).unwrap();
        }
        let args = pretend::read(folder.path(), "args");
        let is_direct: Vec<_> = args.lines().map(|line| line.contains("--noproxy")).collect();
        assert_eq!(is_direct, [true, false, true, true], "{args}");
    }
}
