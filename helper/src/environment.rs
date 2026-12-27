//! What husub is told by whoever starts it.

use std::{env, ffi::OsString};

/// An environment variable. Terminals and browsers that are already running do not hear of it when somebody installs
/// something on Windows that adds to PATH, so husub also looks where Windows itself keeps that one.
pub fn variable(name: &str) -> Option<OsString> {
    let value = env::var_os(name);
    #[cfg(windows)]
    if name == "PATH" {
        let folders = value.iter().flat_map(env::split_paths).chain(registry::path());
        return env::join_paths(folders).ok().or(value);
    }
    value
}

#[cfg(windows)]
mod registry {
    use std::{env, path::PathBuf};

    use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

    const COMPUTER: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    const USER: &str = "Environment";

    /// The folders that a new terminal would look in.
    pub fn path() -> Vec<PathBuf> {
        let read = |(root, place): (&Key, &str)| root.open(place).and_then(|key| key.get_string("Path")).ok();
        let halves = [(LOCAL_MACHINE, COMPUTER), (CURRENT_USER, USER)].into_iter().filter_map(read);
        let halves: Vec<_> = halves.map(|half| super::expand(&half, &|name| env::var(name).ok())).collect();
        halves.iter().flat_map(env::split_paths).collect()
    }
}

/// Puts in the variables that stand between percent signs, as in "%SystemRoot%\system32".
#[cfg(any(windows, test))]
fn expand(text: &str, variable: &impl Fn(&str) -> Option<String>) -> String {
    let Some((before, rest)) = text.split_once('%') else { return text.to_owned() };
    let found = rest.split_once('%').and_then(|(name, after)| Some((variable(name)?, after)));
    match found {
        Some((value, after)) => format!("{before}{value}{}", expand(after, variable)),
        None => format!("{before}%{}", expand(rest, variable)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_in_the_variables() {
        let variable = |name: &str| (name == "SystemRoot").then(|| r"C:\Windows".to_owned());
        for (text, expected) in [
            (r"%SystemRoot%\system32;C:\tools", r"C:\Windows\system32;C:\tools"),
            (r"C:\100% good;%SystemRoot%", r"C:\100% good;C:\Windows"),
            (r"%nobody%\bin", r"%nobody%\bin"),
            ("", ""),
        ] {
            assert_eq!(expand(text, &variable), expected);
        }
    }

    #[test]
    fn passes_on_what_it_was_told() {
        assert_eq!(variable("CARGO_PKG_NAME"), env::var_os("CARGO_PKG_NAME"));
        assert_eq!(variable("HUSUB_NOBODY_SETS_THIS"), None);
    }

    #[cfg(windows)]
    #[test]
    fn knows_the_folders_that_a_new_terminal_would_look_in() {
        // Every Windows has curl, in a folder that is on PATH with a variable in its name.
        assert!(registry::path().iter().any(|folder| folder.join("curl.exe").is_file()));
        let all: Vec<_> = env::split_paths(&variable("PATH").unwrap()).collect();
        assert!(registry::path().iter().all(|folder| all.contains(folder)), "{all:?}");
    }
}
