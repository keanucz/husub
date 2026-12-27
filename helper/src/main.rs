//! husub: English subtitles for YouTube videos, made on your own computer.

mod check;
mod claim;
mod command_line;
mod config;
mod cues;
mod environment;
mod folders;
mod host;
mod install;
mod log;
mod messages;
mod output;
mod pieces;
mod programs;
mod settings;
mod speech;
mod store;
mod subtitle;
mod system;
mod this_computer;
mod translate;
mod video;
mod web;
mod worker;
mod youtube;

#[cfg(test)]
#[path = "../tests/pretend/mod.rs"]
mod pretend;

use std::{
    env,
    io::{self, IsTerminal},
    process::ExitCode,
    sync::Arc,
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use check::{check, try_translator};
use command_line::{CHOOSING, HELP, Task, task};
use config::Config;
use environment::variable;
use install::{install, remove};
use log::{note, say};
use programs::Programs;
use subtitle::subtitle;
use system::{System, private_folder};
use translate::{Chooser, WantsKey};

fn main() -> ExitCode {
    let words: Vec<String> = env::args_os().skip(1).map(|word| word.to_string_lossy().into_owned()).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match run(&words) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            note(format_args!("{error:#}"));
            ExitCode::FAILURE
        }
    }
}

fn run(words: &[&str]) -> Result<()> {
    let Some(task) = task(words) else { bail!(HELP) };
    let config = Config::load(System::HERE, variable)?;
    let programs = Arc::new(Programs::new(config.everywhere()));
    programs.leave_when_told()?;
    // It shows which videos somebody has watched.
    if let Err(error) = private_folder(&config.folder) {
        note(format_args!("could not keep {} to yourself: {error}", config.folder.display()));
    }
    if task != Task::Serve
        && let Err(error) = folders::remember(&config, &programs)
    {
        note(format_args!("{error:#}"));
    }
    let chooser = Chooser::new(&config, &programs);
    match task {
        Task::Serve => host::run(&config, &programs, &chooser),
        Task::Subtitle { video, file } => return subtitle(&config, &programs, video, &file),
        Task::Check => return check(&config, &programs),
        Task::Install => return install(&config, &programs),
        Task::Remove => return remove(&config),
        Task::Translators => {
            let overview = chooser.overview();
            say(format_args!("{overview}\n{CHOOSING}"));
            if !overview.sign_in.is_empty() {
                say(format_args!("\nTo add a Claude account: {}", overview.sign_in));
            }
            ensure!(overview.problem.is_empty(), overview.problem);
            return Ok(());
        }
        Task::TranslateWith { choice, account: Some(account), only } => {
            chooser.choose_account(choice, &account, only)?;
        }
        Task::TranslateWith { choice, account: None, only } => chooser.choose(choice, None, Some(only))?,
        Task::UseServer { address, model, has_key, only } => {
            let key = has_key.then(ask_for_key).transpose()?;
            chooser.use_server(address, key, model, Some(only)).map_err(|error| match error.is::<WantsKey>() {
                true => anyhow!("{error} Add --key to the end to type one in."),
                false => error,
            })?;
        }
    }
    say(try_translator(&config, &programs)?);
    Ok(())
}

fn ask_for_key() -> Result<String> {
    note("Type or paste the key, and press Enter. It does not show up here.");
    let key = if io::stdin().is_terminal() {
        rpassword::read_password()
    } else {
        io::stdin().lines().next().transpose().map(Option::unwrap_or_default)
    };
    key.context("could not read the key")
}
