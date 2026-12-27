//! Makes sure that only one program on this computer works on a video. Two browsers would mix up each other's files.

use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use same_file::Handle;

use crate::video::VideoId;

/// A husub that has just been let go of can need a moment to end.
const PATIENCE: Duration = Duration::from_secs(2);
const LOOK_EVERY: Duration = Duration::from_millis(50);

/// Nobody else can have the video for as long as this lives. It also ends when the program does, however that happens.
pub struct Claim {
    path: PathBuf,
    _lock: File,
}

impl Claim {
    pub fn on(video: &VideoId, folder: &Path) -> Result<Self> {
        let problem = || format!("could not write to {}", folder.display());
        fs::create_dir_all(folder).with_context(problem)?;
        // The dot hides it from the first version of husub, which takes any "<video>.*" for the sound.
        let path = folder.join(format!(".{}.lock", video.as_str()));
        let start = Instant::now();
        loop {
            let is_early = start.elapsed() < PATIENCE;
            match File::create(&path) {
                Ok(lock) => match lock.try_lock() {
                    Ok(()) if is_at(&lock, &path) => return Ok(Self { path, _lock: lock }),
                    Ok(()) | Err(TryLockError::WouldBlock) => {}
                    Err(TryLockError::Error(error)) => return Err(error).with_context(problem),
                },
                // Windows refuses while it is still deleting the file of the one before us.
                Err(error) if is_early && cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied => {}
                Err(error) => return Err(error).with_context(problem),
            }
            ensure!(is_early, "Something else on this computer is already making these subtitles.");
            thread::sleep(LOOK_EVERY);
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        // Still locked at this point, so nobody can be using it. If it stays behind, that does no harm.
        fs::remove_file(&self.path).ok();
    }
}

/// False if the file was deleted by the one before us just now. Others would not see a lock on it.
fn is_at(file: &File, path: &Path) -> bool {
    let ours = file.try_clone().and_then(Handle::from_file);
    ours.is_ok_and(|ours| Handle::from_path(path).is_ok_and(|theirs| ours == theirs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(id: &str) -> VideoId {
        VideoId::find(id).unwrap()
    }

    #[test]
    fn a_video_is_for_one_program_at_a_time() {
        let folder = tempfile::tempdir().unwrap();
        let claim = Claim::on(&video("abcDEF12_-x"), folder.path()).unwrap();
        let error = Claim::on(&video("abcDEF12_-x"), folder.path()).err().unwrap();
        assert_eq!(error.to_string(), "Something else on this computer is already making these subtitles.");
        assert!(Claim::on(&video("other123456"), folder.path()).is_ok());
        drop(claim);
        drop(Claim::on(&video("abcDEF12_-x"), folder.path()).unwrap());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0, "nothing is left behind");
    }

    #[test]
    fn waits_for_one_that_is_about_to_let_go() {
        let folder = tempfile::tempdir().unwrap();
        let claim = Claim::on(&video("abcDEF12_-x"), folder.path()).unwrap();
        let ending = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            drop(claim);
        });
        assert!(Claim::on(&video("abcDEF12_-x"), folder.path()).is_ok());
        ending.join().unwrap();
    }

    #[test]
    fn a_lock_on_a_file_that_is_gone_does_not_count() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("lock");
        let ours = File::create(&path).unwrap();
        assert!(is_at(&ours, &path));
        fs::remove_file(&path).unwrap();
        assert!(!is_at(&ours, &path));
        File::create(&path).unwrap();
        assert!(!is_at(&ours, &path), "this is somebody else's");
    }

    #[test]
    fn what_a_crash_left_behind_is_not_in_the_way() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(".abcDEF12_-x.lock"), "").unwrap();
        assert!(Claim::on(&video("abcDEF12_-x"), folder.path()).is_ok());
    }
}
