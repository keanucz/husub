//! The line to the browser is this program's ordinary output. It is kept for our messages alone: anything else that gets
//! printed, by the speech library for instance, goes to the log, because a single stray word would garble them.

use std::fs::File;

use anyhow::{Context, Result};

const NOWHERE: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

/// The line to the browser. From here on, whatever is printed ends up in the log, or nowhere if there is none.
pub fn take(log: Option<&File>) -> Result<File> {
    let line = system::line().context("could not get hold of the line to the browser")?;
    let done = match log {
        Some(log) => system::redirect(log, &[system::OUTPUT, system::ERRORS]),
        // The errors still go to the browser, which may have a log of its own.
        None => {
            File::options().write(true).open(NOWHERE).and_then(|nowhere| system::redirect(&nowhere, &[system::OUTPUT]))
        }
    };
    done.context("could not keep the line to the browser free")?;
    Ok(line)
}

#[cfg(unix)]
mod system {
    use std::{
        fs::File,
        io,
        os::fd::{AsFd, AsRawFd},
    };

    pub const OUTPUT: libc::c_int = libc::STDOUT_FILENO;
    pub const ERRORS: libc::c_int = libc::STDERR_FILENO;

    pub fn line() -> io::Result<File> {
        Ok(io::stdout().as_fd().try_clone_to_owned()?.into())
    }

    pub fn redirect(to: &File, streams: &[libc::c_int]) -> io::Result<()> {
        for &stream in streams {
            // SAFETY: both are open files of this program, and nothing has been started yet that could be using them.
            if unsafe { libc::dup2(to.as_raw_fd(), stream) } < 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
mod system {
    use std::{
        fs::File,
        io,
        os::windows::io::{AsHandle, IntoRawHandle},
    };

    use windows_sys::Win32::System::Console::{STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};

    /// C keeps its own numbers for open files, so both it and Windows have to be told.
    type Stream = (libc::c_int, STD_HANDLE);
    pub const OUTPUT: Stream = (1, STD_OUTPUT_HANDLE);
    pub const ERRORS: Stream = (2, STD_ERROR_HANDLE);

    pub fn line() -> io::Result<File> {
        Ok(io::stdout().as_handle().try_clone_to_owned()?.into())
    }

    pub fn redirect(to: &File, streams: &[Stream]) -> io::Result<()> {
        let handle = to.try_clone()?.into_raw_handle();
        // SAFETY: the handle is open, and from here on it belongs to the number. Nobody closes that.
        let number = unsafe { libc::open_osfhandle(handle as libc::intptr_t, libc::O_APPEND) };
        for &(stream, name) in streams {
            // SAFETY: `number` and `handle` stay open until the program ends, and nothing has been started yet that
            // could be using the old ones.
            let is_done = number >= 0 && unsafe { libc::dup2(number, stream) == 0 && SetStdHandle(name, handle) != 0 };
            if !is_done {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}
