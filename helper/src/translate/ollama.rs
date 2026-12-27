//! Ollama, which runs language models on this computer. If it is not running yet, husub starts it, and ends it again
//! when the subtitles are finished.

use std::{
    fs,
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, bail};

use super::{Question, server};
use crate::{
    config::Config,
    programs::{Programs, Service},
    settings::{By, Model, Server},
    web::Web,
};

/// How long it may take to start. It took 6 seconds the first time after the computer was switched on.
const PATIENCE: Duration = Duration::from_secs(20);
const LOOK_EVERY: Duration = Duration::from_millis(100);
const PICK_UP: Duration = Duration::from_millis(500);
const LOOK_LIMIT: Duration = Duration::from_secs(2);

pub struct Ollama {
    programs: Arc<Programs>,
    server: Server,
    /// Where it keeps its models.
    models: PathBuf,
    /// Only if it was us who started it.
    started: Option<Service>,
    patience: Duration,
}

impl Ollama {
    pub fn new(config: &Config, programs: Arc<Programs>) -> Self {
        let server = Server { address: config.ollama.clone(), key: String::new() };
        Self { programs, server, models: config.ollama_models.clone(), started: None, patience: PATIENCE }
    }

    pub(super) fn ask(&mut self, web: &Web, question: &Question) -> Result<String> {
        self.wake()?;
        server::ask(web, By::Ollama.name(), &self.server, question)
    }

    fn wake(&mut self) -> Result<()> {
        if self.is_awake() {
            return Ok(());
        }
        let mut command = self.programs.command("ollama")?;
        command.arg("serve").env("OLLAMA_HOST", self.server.address.place());
        self.started = Some(self.programs.keep(command)?);
        let start = Instant::now();
        while !self.is_awake() {
            if start.elapsed() > self.patience {
                self.rest();
                bail!("Ollama does not start. Try it in a terminal: ollama serve");
            }
            thread::sleep(LOOK_EVERY);
        }
        Ok(())
    }

    fn is_awake(&self) -> bool {
        let places = self.server.address.place().to_socket_addrs();
        places.is_ok_and(|mut places| places.any(|place| TcpStream::connect_timeout(&place, PICK_UP).is_ok()))
    }

    /// Ends it if it was only started for us, which also gives the memory of the model back.
    pub fn rest(&mut self) {
        self.started = None;
    }

    /// The names of the models it has, or None if there is no Ollama here. It does not have to be running.
    pub fn models(&self, web: &Web) -> Option<Vec<Model>> {
        if self.is_awake()
            && let Ok(models) = server::models(web, By::Ollama.name(), &self.server, LOOK_LIMIT)
        {
            return Some(models);
        }
        self.programs.find("ollama").map(|_| saved(&self.models))
    }
}

/// The names of the models in Ollama's folder. Each has a file at <list>/<shop>/<owner>/<model>/<version>. The list is
/// called "manifests", and since version 0.40 "manifests-v2".
fn saved(folder: &Path) -> Vec<Model> {
    let lists = inside(folder).into_iter().filter(|name| name.starts_with("manifests"));
    let mut places: Vec<_> = lists.map(|list| vec![list]).collect();
    for _ in 0..4 {
        let deeper = |place: &Vec<String>| {
            let names = inside(&folder.join(place.iter().collect::<PathBuf>()));
            names.into_iter().map(|name| [place.as_slice(), &[name]].concat()).collect::<Vec<_>>()
        };
        places = places.iter().flat_map(deeper).collect();
    }
    let mut models: Vec<_> = places.iter().filter_map(|place| name(place)).collect();
    models.sort_by(|one, other| one.as_str().cmp(other.as_str()));
    models.dedup();
    models
}

/// The name that Ollama itself uses. It leaves out its own shop, and "library", where the well-known models are.
fn name(place: &[String]) -> Option<Model> {
    let [_, shop, owner, model, version] = place else { return None };
    let model = match (shop.as_str(), owner.as_str()) {
        ("registry.ollama.ai" | "ollama.com", "library") => model.clone(),
        ("registry.ollama.ai" | "ollama.com", _) => format!("{owner}/{model}"),
        _ => format!("{shop}/{owner}/{model}"),
    };
    server::language_model(&format!("{model}:{version}"))
}

fn inside(folder: &Path) -> Vec<String> {
    let names =
        fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|file| file.file_name().into_string().ok());
    names.filter(|name| !name.starts_with('.')).collect()
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        net::{TcpListener, TcpStream},
        thread,
        time::Instant,
    };

    use serde_json::json;

    use super::*;
    use crate::{
        pretend::{self, is_running, wait_until, who},
        translate::desk::{Desk, names},
    };

    fn hi() -> (u16, String) {
        (200, json!({"choices": [{"message": {"content": "{\"lines\": [\"Hi\"]}"}}]}).to_string())
    }

    /// Writes down which process it is, and then does nothing more.
    fn serves(rest: &str) -> String {
        format!("echo \"$* $OLLAMA_HOST\" >> \"$here/started\"\n{} > \"$here/process\"\n{rest}", who("$$"))
    }

    #[test]
    fn uses_the_ollama_that_is_already_running_and_leaves_it_alone() {
        let server = pretend::Server::start(|_| hi());
        let mut desk = Desk::with_ollama("gemma4", &server.address);
        desk.program("ollama", &serves("sleep 60"));
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
        desk.translator.rest();
        assert_eq!(desk.read("started"), "");
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
        let asked = server.asked();
        assert!(asked[0].what == "POST /v1/chat/completions" && asked[0].body.contains("gemma4"));
        assert!(!asked[0].headers.contains("authorization"));
    }

    #[test]
    fn starts_ollama_and_ends_it_afterwards() {
        // A free place that nobody listens at yet.
        let place = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let mut desk = Desk::with_ollama("gemma4", &format!("http://{place}"));
        desk.program("ollama", &serves("sleep 60"));
        let home = desk.home().to_owned();
        let server = thread::spawn(move || {
            wait_until("ollama is started", || pretend::read(&home, "process").ends_with('\n'));
            thread::sleep(Duration::from_millis(200));
            pretend::Server::on(TcpListener::bind(place).unwrap(), |_| hi())
        });
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
        assert_eq!(desk.translate(&["Szia"]).unwrap(), ["Hi"]);
        assert_eq!(desk.read("started"), format!("serve {place}\n"), "once is enough");
        assert_eq!(server.join().unwrap().asked().iter().filter(|asked| asked.what.contains("chat")).count(), 2);
        let process = desk.read("process");
        assert!(is_running(&process));
        desk.translator.rest();
        assert!(!is_running(&process));
    }

    #[test]
    fn does_not_wait_for_ever_for_an_ollama_that_does_not_start() {
        let mut desk = Desk::with_ollama("gemma4", "http://127.0.0.1:1");
        desk.translator.ollama.patience = Duration::from_millis(500);
        desk.program("ollama", &serves("sleep 60"));
        let start = Instant::now();
        let error = desk.translate(&["Szia"]).unwrap_err().to_string();
        assert_eq!(error, "Ollama does not start. Try it in a terminal: ollama serve");
        assert!(start.elapsed() < Duration::from_secs(5));
        // On a busy computer, even the stand-in can take longer than that to start.
        while desk.read("process").is_empty() {
            desk.translator.ollama.patience *= 2;
            desk.translate(&["Szia"]).unwrap_err();
        }
        assert!(!is_running(&desk.read("process")), "it does not stay behind either");
        let missing = Desk::with_ollama("gemma4", "http://127.0.0.1:1").translate(&["Szia"]).unwrap_err();
        assert_eq!(missing.to_string(), "ollama is not installed");
    }

    #[test]
    fn knows_its_models_also_when_it_is_not_running() {
        let desk = Desk::with_ollama("gemma4", "http://127.0.0.1:1");
        let web = Web::new(desk.translator.ollama.programs.clone());
        assert_eq!(desk.translator.ollama.models(&web), None, "it is not installed");
        desk.program("ollama", "");
        assert_eq!(desk.translator.ollama.models(&web), Some(vec![]));
        for file in [
            "manifests/registry.ollama.ai/library/gemma4/12b-mlx",
            "manifests/registry.ollama.ai/library/nomic-embed-text/latest",
            "manifests/hf.co/someone/Model-GGUF/Q4_K_M",
            // Since version 0.40. What was there before is in both.
            "manifests-v2/ollama.com/library/gemma4/12b-mlx",
            "manifests-v2/ollama.com/someone/Qwen3.8-27B/q6_K",
            "blobs/sha256-1/2/3/4",
        ] {
            let file = desk.home().join(".ollama/models").join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "{}").unwrap();
        }
        fs::write(desk.home().join(".ollama/models/manifests/.DS_Store"), "").unwrap();
        let models = ["gemma4:12b-mlx", "hf.co/someone/Model-GGUF:Q4_K_M", "someone/Qwen3.8-27B:q6_K"];
        assert_eq!(names(&desk.translator.ollama.models(&web).unwrap()), models);
        assert!(TcpStream::connect("127.0.0.1:1").is_err(), "nothing was started only to look");
    }

    #[test]
    fn asks_a_running_ollama_which_models_it_has() {
        let server = pretend::Server::start(|_| (200, r#"{"data": [{"id": "gemma4:12b"}]}"#.into()));
        let desk = Desk::with_ollama("", &server.address);
        let web = Web::new(desk.translator.ollama.programs.clone());
        let models = desk.translator.ollama.models(&web).unwrap();
        assert_eq!(names(&models), ["gemma4:12b"], "it may run without our finding it");
        assert_eq!(By::Ollama, desk.choice().by);
    }
}
