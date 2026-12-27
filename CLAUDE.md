# husub: notes for agents

Read `README.md` first for what this is, how to set it up and how to build it. This file holds what the code does not
show. People are welcome to read it too.

## Working on it

- Write the failing test first. In `helper/`: `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt`.
  Homebrew's rustup does not put cargo on the PATH, `rustup which cargo` says where it is. In `extension/`:
  `node --test 'tests/*.test.mjs'`, and `npx web-ext lint -s <built firefox folder>` before signing.
- The helper has to work on macOS, Windows and Linux. Where things are is in `system.rs` and chosen while it runs, so
  the tests can try all three on any computer. Only what talks to the system itself is behind `#[cfg]`:
  `programs/unix.rs`, `programs/windows.rs`, `environment.rs` and the end of `install/browsers.rs`.
- `.github/workflows/check.yml` runs every test on all three, for pull requests and for `main`. To try Linux on another
  computer, a container does (`rust:1-trixie` with `cmake` and `ffmpeg`). YouTube itself works in there as well, with
  Debian's Firefox and Chromium, and with yt-dlp and Deno from their makers.
- `.github/workflows/release.yml` is started by hand. It builds the files for the three systems and leaves a draft
  release with them, which somebody has to publish. The release has the version of the helper. The extension only gets a
  new one when it changes, because Mozilla has to sign it every time.
- `.github/workflows/trial.yml` is started by hand too. It installs husub the way a person does, on Windows and Linux,
  and has Firefox, Chrome and Edge make subtitles with it, in about half an hour. YouTube refuses GitHub's machines, so
  it uses another sound file.
- `.cargo/config.toml` has to stay in the root of the repository, and cargo has to be started inside it. Otherwise the
  speech recognition is built for the newest macOS only.
- If the speech recognition is built badly, it is many times slower, and nothing says so. ggml leaves AVX2 out when it
  is cross-compiled or when `SOURCE_DATE_EPOCH` is set, and with Microsoft's compiler somebody has to ask for `/O2`.
  `release.yml` checks both. It and `trial.yml` have the same `TRANSCRIBE_CMAKE_ARGS`; change them together.
- Three tests need both real speech models and are ignored otherwise. An installed husub on a Mac has only one of them,
  so point `HUSUB_FOLDER` at a folder with both in `models/`, and add `--release -- --ignored with_the_models`.
- `HUSUB_FOLDER` makes the helper use another folder, so that a trial leaves the real one alone. It needs `models/` in
  it; a symlink will do. The tests also set `HUSUB_PROGRAMS` (the only folders to look for programs in), `HUSUB_OLLAMA`
  (its address) and `HUSUB_REGISTRY` (where Windows keeps what the browsers know).
- `extension/tests/pretend.mjs` is a pretend page. It cannot show how things look or what YouTube really does, so also
  try changes in a real browser. A windowless, muted Firefox with a throwaway profile does (`--headless --marionette`).
  Setting `XREUserNativeManifests` through `Services.dirsvc` points it at another helper.
- Chrome can be tried in the same way (`--headless=new`). `Extensions.loadUnpacked` over `--remote-debugging-pipe` loads
  the extension, and Chrome finds the helper through `NativeMessagingHosts` in the profile's folder.
- On a Mac, a helper that a browser starts must not be in the Documents folder. macOS then asks the user for permission
  first, and the helper hangs until somebody answers.
- In a signed-out browser YouTube stops the video after about a minute ("Something went wrong"), with or without husub.
  Adverts play in the same video element as the video.
- The logo is `docs/logo.svg`. The four PNG files in `extension/src/icons` are drawn from it, so draw them again when it
  changes.
- In the helper, write to the log with `note` and to a terminal with `say`. `eprintln!` and `println!` end the program
  when the disk is full or when nobody reads on.
- Helper and extension are updated separately, so each has to work with the other one from before.
- Keep Mozilla's signing keys, saved subtitles, sound files and logs out of the repository.

## Decisions, and why

- **A program that the browser starts, instead of a service.** The first version of husub was a service in Python with a
  Tampermonkey script, and was never published. With native messaging nothing runs until the button is pressed, there is
  no port and no key, and all memory comes back when the subtitles are finished.
- **Rust with transcribe.cpp instead of Python with MLX.** One file of 12 MB instead of a Python folder, and it needs
  less memory. The translation takes most of the time. An earlier version had whisper.cpp, which only runs Whisper and
  took 143 s for 56 minutes of speech instead of 88.
- **Without a fast graphics chip, Parakeet listens first,** or small PCs could not keep up. Four cores of an M5 Pro need
  5.5 s for a minute of speech with Parakeet and 33 s with Whisper. In 56 minutes of Hungarian Parakeet got 13.3% of the
  words wrong and Whisper 11.5%, so with a fast chip only Whisper listens.
- **Parakeet has to be sure of every passage, or Whisper listens again.** Parakeet makes words up in languages that it
  does not know, but it is not sure of them. The limits in `speech/mod.rs` come from two hours in 17 languages.
- **If Parakeet hears nothing at all, that is believed once the language is known.** Whisper would need long for parts
  with only music, and makes words up there. The price is that a passage in Korean stays empty in a Hungarian video.
- **ggml itself is asked which instructions of the processor it uses.** That depends on how it was built. A wrong guess
  would refuse a computer that can do it, or let the system end husub without a word.
- **If the chosen translator fails, somebody else takes over.** Otherwise the lines stay in the original language, which
  is what the switch in the popup and `--only` are for. First come the ones that were chosen before, then the makers'
  programs that are installed.
- **From a model of the user's own, no company takes over,** only somebody who is surely at home. Many have such a model
  to keep what is said to themselves. Settings that make no sense are an error for the same reason.
- **Opus translates, if it is Claude.** Haiku and Sonnet mixed up who said what in Hungarian. Codex, Antigravity and
  Gemma 4 12B got the same lines right.
- **husub runs the makers' own programs and never touches their sign-ins.** Their rules do not allow other programs to
  use those.
- **husub alone decides which Claude account counts.** Claude Code keeps each one in a folder, and `CLAUDE_CONFIG_DIR`
  says which. husub sets that itself and never passes on what a terminal has, or the browser and the terminal would use
  different accounts. What a terminal has only adds that account to the list.
- **No Claude account takes over for another one.** Whoever has one for work and one of their own keeps them apart for a
  reason. Choosing "claude" without saying which means the one that was chosen before.
- **Claude Code is only asked who is signed in where `.claude.json` is,** because it makes that file, and more, in any
  other folder. `claude auth status` needs no network and answers in a tenth of a second.
- **These programs can do as little as possible,** because the words come from strangers' videos. `claude -p` runs with
  settings, hooks, tools and saved sessions off (`--bare` looks simpler but answers "Not logged in"). Codex does not
  start if it is told to switch off a tool it does not know, so it is asked first which ones it has. It keeps one that
  runs JavaScript, and when it was told to, it could not read, write or fetch anything with it (0.180.0). Nothing stops
  it from sending the user's own `AGENTS.md` along. Antigravity gets an agent of its own without tools.
- **Antigravity saves every conversation, so husub deletes its own.** An empty file in `translators/agy/ours` stands for
  each one that is still there, so that none is left behind by a crash and the user's own are never touched.
- **No program runs in the folder that husub was started in,** and husub only looks for them in whole paths. yt-dlp
  takes settings from the folder it runs in, and that one can be full of downloads.
- **The usual folders count before the PATH,** and the PATH before what husub remembers from a terminal, so that a
  browser and a terminal find the same programs.
- **No "@" in what is sent to a translator** (see `quoted` in `translate/mod.rs`). `claude -p` puts a file into the
  question wherever it sees " @/some/file", even with all its tools off.
- **"Write names the way English-language news does."** With "Keep names as they are", Claude wrote "Orbán Viktor" and
  "Kovács néni".
- **A language model on the computer is held to JSON with one text per line, and does not think first.** Small ones
  forget quotes or lines otherwise. Servers that do not know these options get a simpler question.
- **A company may be silent for 90 seconds, and a model at home for five minutes,** because a big model on a slow
  computer can need that long. Everybody gets a second chance as long as there is time, but whoever was too slow only
  after the others.
- **Settings are changed under a lock and read again once it is held,** because the popup and a terminal can both change
  them. If somebody chooses something while a server is still answering, that choice counts and not the server.
- **husub's folder is only for the user** (0700). It shows what they have watched, and the key of their server is in it.
- **Everything on the web is asked with curl.** Every system has it, it trusts the same certificates as the rest of the
  computer, and it ends together with husub.
- **A server on the internet is asked with encryption, unless somebody types `http://` themselves.** Otherwise the key
  could be read on the way. Servers at home rarely have any encryption, so addresses in the own network get `http://`.
- **A key press opens the popup's menu instead of choosing something in it.** On Windows and Linux a closed menu would
  choose everybody that the arrows pass, and every choice counts at once.
- **The language is found out for every part, and English is the last choice.** One English intro used to decide it for
  the whole video. Lines that are taken for English are not translated, so a single sentence in another language is
  enough to have them all translated. Nobody tells Whisper which language to expect, because it writes nonsense if that
  is wrong.
- **The smallest sound file first, tried twice, and then the best one.** YouTube refuses the smallest about one time in
  four, at random; yt-dlp's `--check-formats` does not notice. The best one was never refused, but YouTube makes yt-dlp
  wait 6 seconds for it if the video has adverts.
- **The caption is redrawn by timers aimed at the next line change,** not on every video frame. In Firefox the page then
  wakes once or twice a second instead of 60 times, and lines were at most 40 ms off.
- **No subtitles in the miniplayer.** The address is that of another page there, and nothing on the page tells which
  video is playing after it goes on to the next one, so lines could end up over the wrong video.
- **The button copies YouTube's own:** its size, its 24 by 24 grid, an outline while off and solid while on, and the
  label 22 pixels above it. YouTube changes its player now and then; measure it again in a real browser if it looks off.
- **Not in the extension stores.** Google removes extensions that help to download YouTube videos, and can suspend the
  developer's whole account. Mozilla signs the one for Firefox without listing it.

## Not started

- An Android app. The helper only talks to a browser on the same computer, so an app would need its own way to reach it.
