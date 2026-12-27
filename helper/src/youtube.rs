//! Getting the sound of a YouTube video, with yt-dlp and ffmpeg.

use std::{
    fs,
    io::{self, Read, read_to_string},
    path::{Path, PathBuf},
    process::ChildStdout,
    sync::Arc,
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use crate::{log::note, programs::Programs, video::VideoId};

/// Samples per second. The speech model was made for exactly this.
pub const RATE: usize = 16_000;
/// Longer videos are refused, in seconds: 4 hours.
const LONGEST: f64 = 4.0 * 3600.0;
/// Sound files left behind, by a crash for instance, are deleted after 3 days.
const KEEP: Duration = Duration::from_secs(3 * 24 * 3600);
const DOWNLOAD_LIMIT: Duration = Duration::from_secs(15 * 60);
const DECODE_LIMIT: Duration = Duration::from_secs(5 * 60);
/// The smallest sound that is good enough for speech. Never yt-dlp's "worstaudio", which can be a dubbed version.
const SMALLEST: &[&str] = &["-f", "bestaudio[abr>=40]/bestaudio/best", "-S", "lang,+abr"];
const BEST: &[&str] = &["-f", "bestaudio/best"];
/// What to ask for, in turn, as long as YouTube refuses. It refuses the smallest file about one time in four, at random.
/// It has not refused the best one yet, but that one takes 6 seconds longer if the video has adverts.
const TRIES: [&[&str]; 3] = [SMALLEST, SMALLEST, BEST];
/// Whatever people have in their own settings for yt-dlp counts here too, because some cannot do without it. These undo
/// what would leave us without the sound, with the wrong part of it or with other files next to it. Filters add up, and
/// one of them that lets a video through is enough.
const NOT_FOR_US: [&str; 8] = [
    "--no-match-filters",
    "--no-download-archive",
    "--no-mtime",
    "--no-sponsorblock",
    "--no-remove-chapters",
    "--no-split-chapters",
    "--no-write-thumbnail",
    "--no-write-description",
];
/// How yt-dlp says that YouTube refused.
const REFUSED: &str = "unable to download video data";

pub struct Youtube {
    programs: Arc<Programs>,
    folder: PathBuf,
}

pub struct Sound {
    /// Empty when the sound was still here from an earlier time.
    pub title: String,
    pub samples: Vec<i16>,
}

#[derive(Debug, PartialEq)]
pub struct Download {
    pub title: String,
    pub file: PathBuf,
}

/// What yt-dlp says about a video.
#[derive(Deserialize)]
struct Details {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    is_live: Option<bool>,
}

impl Youtube {
    pub fn new(programs: Arc<Programs>, folder: PathBuf) -> Self {
        Self { programs, folder }
    }

    /// The sound of a video, downloaded only if it has to be.
    pub fn fetch(&self, video: &VideoId, first_time: bool) -> Result<Sound> {
        let kept = if first_time { None } else { self.kept(video) };
        let Download { title, file } = match kept {
            Some(file) => Download { title: String::new(), file },
            None => self.download(video)?,
        };
        // A damaged file would fail again every time, so the next try has to start with a new one.
        let samples = self.decode(&file).inspect_err(|_| self.delete(video))?;
        Ok(Sound { title, samples })
    }

    /// Downloads the sound. The errors are written for the viewer.
    pub fn download(&self, video: &VideoId) -> Result<Download> {
        fs::create_dir_all(&self.folder).context("Could not make a folder for the sound.")?;
        let ask = |choice| self.programs.run(self.download_command(video, choice)?, "", DOWNLOAD_LIMIT, read_to_string);
        let [first, others @ ..] = TRIES;
        let mut done = ask(first)?;
        for choice in others {
            if done.errors.contains(REFUSED) {
                done = ask(choice)?;
            }
        }
        if !done.ok {
            bail!("Could not get the sound: {}", reason(&done.errors, video));
        }
        let mut lines = done.output.lines();
        let details: Details = lines
            .next()
            .and_then(|line| serde_json::from_str(line).ok())
            .context("Could not get the sound: YouTube gave no details of this video.")?;
        ensure!(details.is_live != Some(true), "Live streams are not supported.");
        let duration = details.duration.filter(|&seconds| seconds > 0.0).context("This video has no known length.")?;
        ensure!(duration <= LONGEST, "Videos over 4 hours are not supported.");
        let file =
            lines.next().and_then(|line| serde_json::from_str(line).ok()).filter(|file: &PathBuf| file.is_file());
        let file = file.with_context(|| format!("Could not get the sound: {}", reason(&done.errors, video)))?;
        Ok(Download { title: details.title.unwrap_or_default(), file })
    }

    /// One run prints the details and downloads the sound, unless the filter says the video is not for us.
    fn download_command(&self, video: &VideoId, choice: &[&str]) -> Result<std::process::Command> {
        let mut command = self.programs.command("yt-dlp")?;
        // What is left of an earlier try can be the start of a different file, so it always starts from the beginning.
        command.args(["--no-playlist", "--no-simulate", "--no-progress", "--no-continue"]);
        command.args(NOT_FOR_US);
        command.args(choice);
        command.args(["--match-filters", &format!("!is_live & duration<={LONGEST}")]);
        // As JSON both are plain letters, whatever language the computer is set to.
        command.args(["--print", "pre_process:%(.{title,duration,is_live})j", "--print", "after_move:%(filepath)j"]);
        // A percent sign in the name of a folder has to be there twice.
        let folder = PathBuf::from(self.folder.to_string_lossy().replace('%', "%%"));
        command.arg("-o").arg(folder.join("%(id)s.%(ext)s"));
        command.args(["--", &video.url()]);
        Ok(command)
    }

    /// The sound file, if it is still here from an earlier time. Half-finished ones have more after the first dot.
    pub fn kept(&self, video: &VideoId) -> Option<PathBuf> {
        self.files().find(|file| file.file_stem().is_some_and(|name| name == video.as_str()))
    }

    fn files(&self) -> impl Iterator<Item = PathBuf> {
        fs::read_dir(&self.folder).into_iter().flatten().flatten().map(|entry| entry.path())
    }

    /// The whole sound as numbers, in mono.
    pub fn decode(&self, file: &Path) -> Result<Vec<i16>> {
        let mut command = self.programs.command("ffmpeg")?;
        command.args(["-nostdin", "-loglevel", "error", "-i"]).arg(file);
        command.args(["-vn", "-ac", "1", "-ar", &RATE.to_string(), "-f", "s16le", "-"]);
        let done = self.programs.run(command, "", DECODE_LIMIT, read_samples)?;
        if !done.ok {
            bail!(
                "Could not read the sound: {}",
                done.errors.trim().lines().last().unwrap_or("ffmpeg gave no reason.")
            );
        }
        Ok(done.output)
    }

    pub fn delete(&self, video: &VideoId) {
        self.files().filter(|file| belongs_to(file, video)).for_each(|file| delete(&file));
    }

    /// Deletes sound files that nobody came back for.
    pub fn delete_old(&self, now: SystemTime) {
        let age = |file: &PathBuf| now.duration_since(file.metadata().ok()?.modified().ok()?).ok();
        self.files().filter(|file| age(file).is_some_and(|age| age > KEEP)).for_each(|file| delete(&file));
    }
}

fn belongs_to(file: &Path, video: &VideoId) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    name.strip_prefix(video.as_str()).is_some_and(|rest| rest.starts_with('.'))
}

fn delete(file: &Path) {
    if let Err(error) = fs::remove_file(file) {
        note(format_args!("could not delete {}: {error}", file.display()));
    }
}

/// The last thing yt-dlp complained about, without the parts that mean nothing to a viewer.
fn reason<'a>(errors: &'a str, video: &VideoId) -> &'a str {
    let last = errors.trim().lines().last().unwrap_or("yt-dlp gave no reason.");
    let last = last.strip_prefix("ERROR: ").unwrap_or(last);
    last.split_once(&format!("{}: ", video.as_str())).map_or(last, |(_, rest)| rest)
}

/// Turns the sound into numbers while it comes in: an hour of it is 115 MB.
fn read_samples(mut from: ChildStdout) -> io::Result<Vec<i16>> {
    let mut samples = Vec::new();
    let mut buffer = [0; 1 << 16];
    let mut held = 0;
    loop {
        let count = from.read(&mut buffer[held..])?;
        if count == 0 {
            return Ok(samples);
        }
        let (pairs, odd) = buffer[..held + count].as_chunks::<2>();
        samples.extend(pairs.iter().map(|&pair| i16::from_le_bytes(pair)));
        // A read can end in the middle of a number. Its first half waits at the front for the rest.
        held = odd.len();
        if let [half] = *odd {
            buffer[0] = half;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs};

    use super::*;
    use crate::pretend;

    const DETAILS: &str = r#"{"title": "Híradó", "duration": 90, "live_status": "not_live", "is_live": false}"#;

    fn video() -> VideoId {
        VideoId::find("abcDEF12_-x").unwrap()
    }

    /// A percent sign means something to yt-dlp.
    const SOUND: &str = "100% sound";

    /// A stand-in for yt-dlp, which knows the folder as $sound.
    fn youtube(script: &str) -> (tempfile::TempDir, Youtube) {
        let home = tempfile::tempdir().unwrap();
        pretend::program(home.path(), "yt-dlp", &format!("sound=\"$here/{SOUND}\"\n{script}"));
        // ffmpeg is the real one.
        let others = env::var_os("PATH").iter().flat_map(env::split_paths).collect();
        let programs = Programs::new([pretend::path(home.path()), others].concat());
        let sound = home.path().join(SOUND);
        (home, Youtube::new(Arc::new(programs), sound))
    }

    /// A piece of script that downloads a file, and says where it is the way yt-dlp does.
    fn downloads(name: &str) -> String {
        format!("touch \"$sound/{name}\"; printf '\"%s/{name}\"\\n' \"$sound\"")
    }

    fn says(script: &str) -> String {
        youtube(script).1.download(&video()).unwrap_err().to_string()
    }

    #[test]
    fn downloads_once_and_finds_the_file_again() {
        let file = downloads("abcDEF12_-x.webm");
        let (home, youtube) = youtube(&format!("printf '%s\\n' \"$@\" > \"$here/args\"\necho '{DETAILS}'\n{file}"));
        assert_eq!(youtube.kept(&video()), None);
        let download = youtube.download(&video()).unwrap();
        let expected = home.path().join(SOUND).join("abcDEF12_-x.webm");
        assert_eq!(download, Download { title: "Híradó".into(), file: expected.clone() });
        assert_eq!(youtube.kept(&video()), Some(expected));

        let args = fs::read_to_string(home.path().join("args")).unwrap();
        assert!(args.ends_with("--\nhttps://www.youtube.com/watch?v=abcDEF12_-x\n"), "{args}");
        assert!(args.contains("--no-playlist"), "{args}");
        assert!(args.contains("--no-continue"), "what is left of another download can be a different file: {args}");
        // What people have in their own settings.
        for theirs in ["download-archive", "mtime", "sponsorblock", "remove-chapters", "split-chapters"] {
            assert!(args.contains(&format!("--no-{theirs}\n")), "{theirs}: {args}");
        }
        assert!(args.contains("--no-write-thumbnail\n--no-write-description\n"), "not the sound: {args}");
        let [theirs, ours] = ["--no-match-filters\n", "--match-filters\n"].map(|word| args.find(word).unwrap());
        assert!(theirs < ours, "it would undo ours as well: {args}");
        let place = args.lines().skip_while(|&line| line != "-o").nth(1).unwrap();
        assert_eq!(Path::new(place), home.path().join("100%% sound").join("%(id)s.%(ext)s"));
    }

    #[test]
    fn finds_a_file_in_a_folder_with_letters_from_other_languages() {
        // Windows would turn such letters into something else on their way to us, so yt-dlp spells them out.
        let file = r#"touch "$sound/abcDEF12_-x.webm"; printf '"%s/100%% s\\u006fund/abcDEF12_-x.webm"\n' "$here""#;
        let (home, youtube) = youtube(&format!("echo '{DETAILS}'\n{file}"));
        let expected = home.path().join(SOUND).join("abcDEF12_-x.webm");
        assert_eq!(youtube.download(&video()).unwrap().file, expected);
    }

    const REFUSAL: &str = "echo 'ERROR: unable to download video data: HTTP Error 403: Forbidden' >&2; exit 1";

    #[test]
    fn asks_again_when_youtube_refuses_and_takes_the_slow_file_in_the_end() {
        let file = downloads("abcDEF12_-x.m4a");
        let runs = "echo \"$*\" >> \"$here/runs\"";
        let script = format!("{runs}\necho '{DETAILS}'\ncase \"$*\" in *+abr*) {REFUSAL};; *) {file};; esac");
        let (home, youtube) = youtube(&script);
        assert_eq!(youtube.download(&video()).unwrap().file, home.path().join(SOUND).join("abcDEF12_-x.m4a"));
        let runs = fs::read_to_string(home.path().join("runs")).unwrap();
        assert_eq!(runs.lines().filter(|run| run.contains("-S lang,+abr")).count(), 2);
        assert_eq!(runs.lines().count(), 3);
        // Never the worst sound: YouTube counts dubbed versions as worse than the original.
        assert!(runs.lines().all(|run| run.contains("-f bestaudio")), "{runs}");
    }

    #[test]
    fn does_not_ask_twice_for_a_video_that_cannot_be_had() {
        let (home, youtube) = youtube("echo >> \"$here/runs\"; echo 'ERROR: [youtube] x: Private video' >&2; exit 1");
        assert!(youtube.download(&video()).is_err());
        assert_eq!(fs::read_to_string(home.path().join("runs")).unwrap(), "\n");
    }

    #[test]
    fn half_a_download_does_not_count() {
        let (home, youtube) = youtube("");
        let sound = home.path().join(SOUND);
        fs::create_dir(&sound).unwrap();
        // What yt-dlp leaves behind when it is stopped while downloading, or while repairing the file afterwards.
        for half in ["webm.part", "webm.ytdl", "webm.part-Frag3", "webm.part-Frag3.part", "temp.m4a"] {
            fs::write(sound.join(format!("abcDEF12_-x.{half}")), "").unwrap();
            assert_eq!(youtube.kept(&video()), None, "{half}");
        }
        fs::write(sound.join("abcDEF12_-x.m4a"), "").unwrap();
        assert_eq!(youtube.kept(&video()), Some(sound.join("abcDEF12_-x.m4a")));
    }

    #[test]
    fn explains_why_a_video_cannot_be_done() {
        let live = r#"echo '{"title": "x", "live_status": "is_live", "is_live": true}'"#;
        assert_eq!(says(live), "Live streams are not supported.");
        assert_eq!(says(r#"echo '{"title": "x", "duration": 14401}'"#), "Videos over 4 hours are not supported.");
        assert_eq!(says(r#"echo '{"title": "x"}'"#), "This video has no known length.");
        assert_eq!(says("echo nonsense"), "Could not get the sound: YouTube gave no details of this video.");
        let private = "echo 'WARNING: x' >&2; echo 'ERROR: [youtube] abcDEF12_-x: Private video. Sign in' >&2; exit 1";
        assert_eq!(says(private), "Could not get the sound: Private video. Sign in");
        assert_eq!(says(&format!("echo '{DETAILS}'")), "Could not get the sound: yt-dlp gave no reason.");
        let refused = "Could not get the sound: unable to download video data: HTTP Error 403: Forbidden";
        assert_eq!(says(REFUSAL), refused);
    }

    #[test]
    fn decodes_sound_to_the_same_numbers() {
        let (home, youtube) = youtube("");
        let samples: Vec<i16> = (0..RATE as i32).map(|step| (step % 2000 - 1000) as i16).collect();
        let file = home.path().join("sound.wav");
        fs::write(&file, wav(&samples)).unwrap();
        assert_eq!(youtube.decode(&file).unwrap(), samples);

        fs::write(&file, "not sound").unwrap();
        let error = youtube.decode(&file).unwrap_err().to_string();
        assert!(error.starts_with("Could not read the sound:"), "{error}");
    }

    #[test]
    fn fetches_the_sound_and_uses_it_again_unless_it_is_damaged() {
        let download = r#"echo >> "$here/runs"; cp "$here/good.wav" "$sound/abcDEF12_-x.wav""#;
        let script = format!("{download}; echo '{DETAILS}'; {}", downloads("abcDEF12_-x.wav"));
        let (home, youtube) = youtube(&script);
        fs::write(home.path().join("good.wav"), wav(&[1, -2, 3])).unwrap();
        let runs = || fs::read_to_string(home.path().join("runs")).unwrap().len();

        let sound = youtube.fetch(&video(), true).unwrap();
        assert_eq!((sound.title.as_str(), sound.samples.as_slice(), runs()), ("Híradó", &[1, -2, 3][..], 1));
        assert_eq!((youtube.fetch(&video(), false).unwrap().samples, runs()), (vec![1, -2, 3], 1));
        assert_eq!((youtube.fetch(&video(), true).unwrap().title.as_str(), runs()), ("Híradó", 2));

        fs::write(youtube.kept(&video()).unwrap(), "damaged").unwrap();
        assert!(youtube.fetch(&video(), false).is_err());
        assert_eq!((youtube.fetch(&video(), false).unwrap().samples, runs()), (vec![1, -2, 3], 3));
    }

    fn wav(samples: &[i16]) -> Vec<u8> {
        let data: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
        let (size, rate) = (data.len() as u32, RATE as u32);
        let mut file = Vec::new();
        file.extend(b"RIFF");
        file.extend((36 + size).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16u32.to_le_bytes());
        file.extend([1, 0, 1, 0]);
        file.extend(rate.to_le_bytes());
        file.extend((rate * 2).to_le_bytes());
        file.extend([2, 0, 16, 0]);
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        file.extend(data);
        file
    }

    #[test]
    fn deletes_the_sound_of_one_video_or_whatever_is_old() {
        let (home, youtube) = youtube("");
        let sound = home.path().join(SOUND);
        fs::create_dir(&sound).unwrap();
        for name in ["abcDEF12_-x.webm", "abcDEF12_-x.webm.part", "other123456.webm"] {
            fs::write(sound.join(name), "").unwrap();
        }
        let left = || fs::read_dir(&sound).unwrap().map(|file| file.unwrap().file_name()).collect::<Vec<_>>();
        youtube.delete(&video());
        assert_eq!(left(), ["other123456.webm"]);
        youtube.delete_old(SystemTime::now() + KEEP - Duration::from_secs(60));
        assert_eq!(left(), ["other123456.webm"]);
        youtube.delete_old(SystemTime::now() + KEEP + Duration::from_secs(60));
        assert!(left().is_empty());
    }
}
