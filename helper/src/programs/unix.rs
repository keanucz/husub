//! Programs on macOS and Linux.

use std::{
    io,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
};

use anyhow::{Context, Result};
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM},
    iterator::Signals,
};

/// Without USER, claude does not find its own sign-in. On Linux, passwords can be kept by a program that is found with
/// the last two.
pub const PASSED_ON: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// Makes programs write in UTF-8, and in English. Every Mac knows this name for it, and every Linux the other one.
pub const LANGUAGE: &[(&str, &str)] = &[("LANG", if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" })];

pub fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    let file = folder.join(name);
    let is_program =
        |file: &Path| file.metadata().is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0);
    is_program(&file).then_some(file)
}

/// Starts a program that is ended when our side of its input closes, which happens in any case when husub ends, even if
/// it is killed. Otherwise a program that never ends by itself could be left behind. It gets 2 seconds to do as it is
/// told, and the shell has to outlive its own request for that.
const WATCH: &str = r#""$0" "$@" < /dev/null & read -r _; trap : TERM; kill 0; sleep 2; kill -9 0"#;

pub fn watched(command: Command) -> Command {
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", WATCH]).arg(command.get_program()).args(command.get_args()).env_clear();
    shell.envs(command.get_envs().filter_map(|(name, value)| Some((name, value?))));
    command.get_current_dir().map(|folder| shell.current_dir(folder));
    shell
}

/// A program with everything it starts.
pub struct Group(libc::pid_t);

impl Group {
    pub fn start(command: &mut Command) -> io::Result<(Child, Self)> {
        let child = command.process_group(0).spawn()?;
        let group = Self(child.id().cast_signed());
        Ok((child, group))
    }

    pub fn ask_to_end(&self) {
        self.send(libc::SIGTERM);
    }

    pub fn end(&self) {
        self.send(libc::SIGKILL);
    }

    pub fn is_over(&self) -> bool {
        // Signal 0 only finds out whether anybody is there.
        !self.send(0)
    }

    /// False if nobody was there to get it. The group may have just ended.
    fn send(&self, signal: libc::c_int) -> bool {
        // SAFETY: killpg takes two plain numbers and touches none of our memory. The group is one that `start` made.
        unsafe { libc::killpg(self.0, signal) == 0 }
    }
}

pub fn leave(code: i32) -> ! {
    // SAFETY: this only ends the program.
    unsafe { libc::_exit(code) }
}

/// Calls `leave` with the code to end with.
pub fn when_told_to_stop(leave: impl FnOnce(i32) + Send + 'static) -> Result<()> {
    let mut signals = Signals::new([SIGHUP, SIGINT, SIGTERM]).context("could not listen for signals")?;
    thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            // This is how a shell knows that a program was stopped by a signal.
            leave(128 + signal);
        }
    });
    Ok(())
}
