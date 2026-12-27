//! Programs on Windows.

use std::{
    io,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{self, Child, Command},
    ptr,
};

use anyhow::Result;
use windows_sys::Win32::System::{
    JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation, QueryInformationJobObject,
        SetInformationJobObject, TerminateJobObject,
    },
    Threading::{CREATE_NO_WINDOW, GetCurrentProcess, TerminateProcess},
};

/// Without most of these, programs do not even start, or do not find their own things. Capitals make no difference here.
pub const PASSED_ON: &[&str] = &[
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "USERNAME",
    "USERDOMAIN",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "PUBLIC",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
];

pub const LANGUAGE: &[(&str, &str)] = &[];

/// Commands that came with npm are small scripts.
const KINDS: [&str; 3] = ["exe", "cmd", "bat"];

pub fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    KINDS.iter().map(|kind| folder.join(format!("{name}.{kind}"))).find(|file| file.is_file())
}

/// Nothing to do here: Windows ends a group as soon as husub is gone.
pub fn watched(command: Command) -> Command {
    command
}

/// A program with everything it starts, in what Windows calls a job.
pub struct Group(OwnedHandle);

impl Group {
    pub fn start(command: &mut Command) -> io::Result<(Child, Self)> {
        let group = Self::new()?;
        let mut child = command.creation_flags(CREATE_NO_WINDOW).spawn()?;
        // SAFETY: both handles are open, and belong to `group` and `child`, which are still here afterwards.
        let is_in = unsafe { AssignProcessToJobObject(group.0.as_raw_handle(), child.as_raw_handle()) } != 0;
        let error = io::Error::last_os_error();
        // A program that has already ended cannot join any more, and does not have to.
        if !is_in && child.try_wait()?.is_none() {
            child.kill().ok();
            return Err(error);
        }
        Ok((child, group))
    }

    /// Everything in it ends when its handle is closed, which also happens when husub is killed.
    fn new() -> io::Result<Self> {
        // SAFETY: without a name and without special rights, there is nothing to point to.
        let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: it was made just now, and nobody else will close it.
        let job = unsafe { OwnedHandle::from_raw_handle(job) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&limits) as u32;
        // SAFETY: `limits` is what this kind of information looks like, and `size` is its true size.
        let is_set = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            )
        } != 0;
        if is_set { Ok(Self(job)) } else { Err(io::Error::last_os_error()) }
    }

    /// Windows has no way to ask a program without a window, so this ends it at once.
    pub fn ask_to_end(&self) {
        self.end();
    }

    pub fn end(&self) {
        // SAFETY: the handle is open for as long as `self` is here.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }

    pub fn is_over(&self) -> bool {
        let mut about = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let size = size_of_val(&about) as u32;
        // SAFETY: `about` is what this kind of information looks like, and `size` is its true size.
        let is_known = unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&raw mut about).cast(),
                size,
                ptr::null_mut(),
            )
        } != 0;
        is_known && about.ActiveProcesses == 0
    }
}

pub fn leave(code: i32) -> ! {
    // SAFETY: this only ends the program.
    unsafe { TerminateProcess(GetCurrentProcess(), code.cast_unsigned()) };
    process::abort()
}

/// Nothing to do here either: Windows ends husub by itself then, and with it all the groups.
pub fn when_told_to_stop(_leave: impl FnOnce(i32) + Send + 'static) -> Result<()> {
    Ok(())
}
