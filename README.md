<div align="center">
  <img src="docs/logo.svg" alt="" width="80" height="80">
  <h1>husub</h1>
  <p>English subtitles for any YouTube video, made on your own computer when you ask for them.</p>
  <p>
    <img src="https://img.shields.io/badge/macOS%2C_Windows_%26_Linux-2f8558" alt="macOS, Windows and Linux" height="20">
    <img src="https://img.shields.io/badge/Firefox_%26_Chrome-2f8558" alt="Firefox and Chrome" height="20">
    <img src="https://img.shields.io/badge/background_items-none-2f8558" alt="No background items" height="20">
    <img src="https://img.shields.io/badge/licence-MIT-2f8558" alt="MIT licence" height="20">
  </p>
  <p>
    <a href="#set-up">Set up</a> ·
    <a href="#who-translates">Who translates</a> ·
    <a href="#how-it-works">How it works</a> ·
    <a href="#limits">Limits</a> ·
    <a href="#updating-and-removing">Updating</a> ·
    <a href="#if-something-goes-wrong">Problems</a> ·
    <a href="#use-without-the-browser">Command line</a> ·
    <a href="#building-it-yourself">Building</a>
  </p>
</div>

<br>

Press the **EN** button in the YouTube player, or use husub's button in the browser's toolbar. husub downloads the
video's sound, turns the speech into text on your computer, and has the text translated by whoever you choose: Claude,
Codex, Antigravity, or a language model on your own computer. The subtitles appear over the video, starting with the
part you are watching. Finished videos are saved, so watching one again is instant.

<div align="center">
  <table>
    <tr>
      <td><img src="docs/button-off.png" alt="YouTube player controls with the husub EN button off" width="300"></td>
      <td><strong>Off</strong><br>Press EN in the player</td>
    </tr>
    <tr>
      <td><img src="docs/button-half.png" alt="YouTube player controls with the husub EN button half filled while parts are ready" width="300"></td>
      <td><strong>Working</strong><br>Fills in as parts finish</td>
    </tr>
    <tr>
      <td><img src="docs/button-on.png" alt="YouTube player controls with the husub EN button solid when finished" width="300"></td>
      <td><strong>Finished</strong><br>Saved for next time</td>
    </tr>
  </table>
</div>

## Set up

### 1. The programs husub needs

| System | What to install |
|---|---|
| **macOS** | `brew install yt-dlp deno ffmpeg`, with [Homebrew](https://brew.sh) |
| **Windows** | `winget install yt-dlp.yt-dlp` in PowerShell (it brings the other two) |
| **Linux** | `ffmpeg` and `curl` from your system, [yt-dlp](https://github.com/yt-dlp/yt-dlp/wiki/Installation) and [Deno](https://deno.com). YouTube often refuses the older yt-dlp that comes with the system. |

Somebody also has to translate. That is [Claude Code](https://code.claude.com/docs/en/setup), signed in, unless you
choose [somebody else](#who-translates) after step 2. Without Claude, that step ends with the news that husub cannot
work yet, which is right until you have chosen.

### 2. husub

This downloads husub, tells your browsers about it, downloads the speech models (874 MB on a Mac, 1.6 GB on Windows and
Linux) and checks that everything works. Choose your system:

<details>
<summary><strong>macOS</strong> (14 or newer, with Apple silicon)</summary>

```sh
curl -fL https://github.com/keanucz/husub/releases/latest/download/husub-macos-arm64.tar.gz | tar xz
husub-macos-arm64/husub install
```

</details>

<details>
<summary><strong>Windows</strong> (in PowerShell)</summary>

```powershell
curl.exe -fLO https://github.com/keanucz/husub/releases/latest/download/husub-windows-x64.zip
tar -xf husub-windows-x64.zip
.\husub-windows-x64\husub.exe install
```

</details>

<details>
<summary><strong>Linux</strong> (Ubuntu 22.04, Debian 12, Fedora 35 or newer)</summary>

```sh
curl -fL https://github.com/keanucz/husub/releases/latest/download/husub-linux-x64.tar.gz | tar xz
husub-linux-x64/husub install
```

</details>

husub puts a copy of itself in [its own folder](#use-without-the-browser), so you can delete what you downloaded. The
downloads for Windows and Linux need an Intel or AMD processor with AVX2, which most have had since 2015. husub says so
if yours does not have it. For such a computer, and for any other kind, [build it yourself](#building-it-yourself).

### 3. The extension

- **Firefox:** download
  [husub-firefox.xpi](https://github.com/keanucz/husub/releases/latest/download/husub-firefox.xpi). Open `about:addons`,
  press the gear, then "Install Add-on From File…", and choose that file.
- **Chrome, Edge and others like them:** unpack
  [husub-chrome.zip](https://github.com/keanucz/husub/releases/latest/download/husub-chrome.zip) somewhere where it can
  stay. Open `chrome://extensions`, switch on "Developer mode", press "Load unpacked" and choose the folder that has
  `manifest.json` in it.

Reload the YouTube pages that are open already.

> [!NOTE]
> On Linux, Firefox from the Snap store works, and may ask once whether husub may be started. Chromium from the Snap
> store and browsers from Flatpak cannot start husub.

## Who translates

Claude is used unless you choose another. Switch in the popup, or in a terminal with `husub translator` ([what to
type](#use-without-the-browser)).

<div align="center">
  <table>
    <tr>
      <td align="center">
        <picture>
          <source media="(prefers-color-scheme: dark)" srcset="docs/popup-dark.png">
          <source media="(prefers-color-scheme: light)" srcset="docs/popup-light.png">
          <img src="docs/popup-light.png" alt="husub toolbar popup with a switch for English subtitles, a menu that says who translates, a switch for whether others may take over, and three text sizes" width="360">
        </picture><br>
        <sub>husub's toolbar popup</sub>
      </td>
    </tr>
  </table>
</div>

| Translator | What you need | Who gets the text |
|---|---|---|
| **Claude** | [Claude Code](https://code.claude.com/docs/en/setup), signed in | Anthropic |
| **Codex** | [Codex CLI](https://developers.openai.com/codex/cli), signed in | OpenAI |
| **Antigravity** | [Antigravity CLI](https://antigravity.google/docs/cli), signed in | Google |
| **Ollama** | [Ollama](https://ollama.com) and a model, for example `ollama pull gemma4:12b` | nobody else |
| **Another server** | The address of [LM Studio](https://lmstudio.ai), [llama.cpp](https://github.com/ggml-org/llama.cpp), vLLM or anything else that offers OpenAI's chat completions, and its key if it has one | that server |

- husub runs the makers' own programs, as you would in a terminal, and they use the account you are signed in with. It
  never touches the sign-in itself.
- husub gives them the words that were spoken in the video, and nothing else about it or about you. The programs can
  add something themselves: Codex sends your own `AGENTS.md` along, if you have one.
- husub starts Ollama if it is not running, and stops it again afterwards. On Linux, Ollama's installer sets up a
  service that always runs and has its own models. Leave that on, because husub does not see those models without it.

### Several Claude accounts

If you use more than one Claude account, for instance one of your own and one for work, the menu shows each of them, and
you choose which one translates. "Another Claude account…" in the menu shows what to type in a terminal to sign in to
one more. husub only uses the account that you chose, also when Claude takes over for somebody else. If you have not
chosen any, that is the usual one in `~/.claude`. What husub remembers is the account's folder: if you sign in to a
different account there, that one translates.

### If the one you chose cannot do it

A limit can be reached, somebody can be signed out, and a server can be switched off. Then somebody else takes over, and
husub says above the video who, and why. First come the ones that you chose before, and then Claude, Codex and
Antigravity if they are installed, even if you never chose them. `husub translator` shows the order.

- **From a model of your own, nothing goes to a company.** If you chose Ollama or another server, only a model that is
  surely on your own computer or in your own network takes over. Ollama's cloud models do not count as your own.
- **If nobody should take over,** switch off "Others may take over" in the popup, or add `--only` when you choose in a
  terminal, as in `husub translator claude --only`. That stays so until you switch it on again, or choose in a terminal
  without `--only`.
- If nobody can do it, those lines are shown in the original language, and husub tries them again the next time.

## How it works

Nothing runs in the background. The browser starts a small program when you press the button, and ends it as soon as
the subtitles are finished.

```mermaid
flowchart LR
    A["Press EN"] --> B
    subgraph helper ["Helper on your computer"]
        B{"Saved?"} -- "No" --> C["Download sound"]
        C --> D["Turn speech into text"]
    end
    D --> E["Whoever you chose"]
    E --> F["Subtitles"]
    B -- "Yes" --> F
```

Two speech models do the listening. OpenAI's Whisper hears best and knows about a hundred languages, but it needs a fast
graphics chip, such as the one in every Mac with Apple silicon. The downloads for Windows and Linux do not use graphics
cards, so Parakeet listens first there. It is six times as fast, gets a few more words wrong, and knows 23 European
languages. Whisper listens again to everything that Parakeet is not sure of, which includes all other languages.

## Cost and speed

husub is free. What Claude, Codex and Antigravity translate counts towards the limits of your plan with them. A model on
your own computer costs nothing.

Measured on 27 December 2026 on an M5 Pro with 48 GB, with a video of 2 minutes and 23 seconds. Each is the middle one
of three tries:

| Translated by | First subtitles after | All of them after |
|---|---:|---:|
| Claude | 10 seconds | 18 seconds |
| Codex | 12 seconds | 28 seconds |
| Antigravity | 17 seconds | 32 seconds |
| Gemma 4 12B with Ollama, on the Mac itself | 10 seconds | 21 seconds |

husub itself needs between 1 and 1.5 GB of memory while it works. It ends when the subtitles are finished, and then
nothing of it is left in memory.

Windows and Linux keep up too, as long as Parakeet understands the language. On rented computers with only two cores, 25
seconds of video took between 12 and 28 seconds, with a small language model translating on the same two cores. Whatever
only Whisper understands can take several times as long as the video there: songs, Greek, and all languages that are not
in this list.

<details>
<summary>The 23 languages that Parakeet understands</summary>

Bulgarian, Croatian, Czech, Danish, Dutch, English, Estonian, Finnish, French, German, Hungarian, Italian, Latvian,
Lithuanian, Polish, Portuguese, Romanian, Russian, Slovak, Slovenian, Spanish, Swedish and Ukrainian.

</details>

## Limits

- **Live and long videos:** live streams are not supported, and videos over four hours are refused.
- **Shorts and miniplayer:** the button is on normal video pages, not in Shorts. In the miniplayer there are no
  subtitles. They come back when you return to the video's own page.
- **Timing:** subtitle lines follow the timing of the speech recognition, which can drift a little over music or people
  talking at once.
- **Two browsers or tabs:** one browser at a time can make the subtitles of a video. With two videos in two tabs, the
  last one goes first.
- **Refused downloads:** YouTube refuses some downloads at random. husub tries three times. If it still says so, press
  the button again.
- **YouTube's terms:** they only allow downloads with permission from YouTube or from whoever made the video. husub
  downloads the sound of the videos you ask for and deletes it when the subtitles are finished. Whether you may do that
  is for you to decide.

## Updating and removing

- **Updating:** download husub again and run `install` again. If the extension has a new version too, open the new file
  in Firefox, or put the new files into the same folder for Chrome and press the reload arrow on husub's card at
  `chrome://extensions`. Then reload the YouTube pages that are open.
- **Removing:** `husub remove` ([what to type](#use-without-the-browser)) takes everything away except the subtitles it
  made. Remove the extension in the browser itself.

## If something goes wrong

Run `check` to try out everything that husub needs, and see what is missing.

**macOS**

```sh
"$HOME/Library/Application Support/husub/bin/husub" check
```

**Windows (in PowerShell)**

```powershell
& "$env:LOCALAPPDATA\husub\bin\husub.exe" check
```

**Linux**

```sh
~/.local/share/husub/bin/husub check
```

What went wrong earlier is in `helper.log` in [husub's folder](#use-without-the-browser).

If it works in a terminal and not in the browser, look for `CODEX_HOME` or `OLLAMA_MODELS` in your shell's settings. A
browser does not read those, so such a variable has to be set for your whole account.

If husub does not find your Claude account, because you moved it with `CLAUDE_CONFIG_DIR`, run `husub translator` in a
terminal where that is set. The account is in the list then. Choose it there once, and the browser uses it too.

## Use without the browser

| System | husub's folder | What to type for `husub` |
|---|---|---|
| **macOS** | `~/Library/Application Support/husub` | `"$HOME/Library/Application Support/husub/bin/husub"` |
| **Windows** | `%LOCALAPPDATA%\husub` | `& "$env:LOCALAPPDATA\husub\bin\husub.exe"` in PowerShell |
| **Linux** | `~/.local/share/husub` | `~/.local/share/husub/bin/husub` |

husub is not on the PATH, so a terminal needs the whole path from the table in these commands:

```sh
husub sub "https://www.youtube.com/watch?v=VIDEOID" -o video.en.srt   # write the subtitles to a file
husub translator                                                      # see who can translate
husub translator codex                                                # choose one
husub translator claude you@work.example                              # choose one of several Claude accounts
husub translator ollama gemma4:12b                                    # choose one of Ollama's models
husub translator localhost:1234                                       # choose a server; add --key if it needs one
husub translator claude --only                                        # choose one, with nobody to take over
husub check                                                           # see whether everything works
```

The saved subtitles are in `cache` in husub's folder. Your choice of translator is in `settings.json`, together with
your server's key if it has one. Nobody else who uses the computer can read them, but programs that you start can.

husub asks servers on the internet with encryption. If you type an address that starts with `http://`, it does not, and
then others can read the key and the words on their way.

## Building it yourself

You need [Rust](https://rustup.rs), CMake, Node.js and a C++ compiler: Xcode's command line tools on a Mac,
`build-essential` on Debian and Ubuntu, and Visual Studio's C++ tools on Windows. Get the source first:

```sh
git clone https://github.com/keanucz/husub
cd husub
```

**macOS and Linux**

```sh
scripts/install.sh           # builds husub and the extension, and installs them
```

**Windows**

```powershell
cargo build --release --manifest-path helper\Cargo.toml
helper\target\release\husub.exe install
node extension\build.mjs
```

The extension is then in `extension` in husub's folder, or on Windows in `extension\dist`, next to its source. Chrome
loads the folder `chrome` from there, and needs a press on the reload arrow after every new build. Firefox only keeps
what Mozilla has signed: use the file from [step 3](#3-the-extension), or see "Signing for Firefox" below.

macOS uses the graphics chip by itself. On Windows and Linux, `--features vulkan` or `--features cuda` after the first
command should do the same for a graphics card, with the Vulkan SDK or NVIDIA's CUDA toolkit installed. Nobody has tried
those two yet.

| Part | What it does |
|---|---|
| `extension/` | The extension for Firefox and Chrome. `src/` is the same for both, and `build.mjs` adds what differs. |
| `helper/` | The program on your computer, in Rust. The browser starts it and talks to it directly, without a network port. |
| `scripts/` | `install.sh` as above, and `licences.mjs`, which lists the licences of everything inside the helper. |

### Tests

```sh
cargo test --manifest-path helper/Cargo.toml
node --test 'extension/tests/*.test.mjs'
```

<details>
<summary><strong>Signing for Firefox</strong></summary>

Firefox only keeps extensions that Mozilla has signed. To try a changed one without signing, until Firefox closes: open
`about:debugging#/runtime/this-firefox`, press "Load Temporary Add-on" and choose the `manifest.json` that was built for
Firefox.

To sign one of your own, first give it another id, because `husub@local` belongs to the Mozilla account that signs the
releases here. The id is in `extension/build.mjs` and in `helper/src/install/browsers.rs`, so build the helper again as
well. Then make keys at <https://addons.mozilla.org/developers/addon/api/key/>, and on macOS or Linux:

```sh
node extension/build.mjs dist
WEB_EXT_API_KEY=… WEB_EXT_API_SECRET=… npx web-ext sign --channel unlisted --source-dir dist/firefox --artifacts-dir .
```

"Unlisted" means that the extension does not appear in Mozilla's store. Every signing needs a new `version` in
`extension/src/manifest.json`.

</details>

<details>
<summary><strong>Making a release</strong></summary>

Give `helper/Cargo.toml` a new `version` and run the "Release" workflow on GitHub. It builds husub for the three systems
and puts everything into a draft with that version. Add the signed extension for Firefox to the draft as
`husub-firefox.xpi`, and publish the draft. If nothing in `extension/src` has changed since the last signing, the same
file will do.

</details>

## Licence

[MIT](LICENSE). husub is built on [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) and
[ggml](https://github.com/ggml-org/ggml). The speech models are OpenAI's [Whisper](https://github.com/openai/whisper)
and a [smaller version](https://huggingface.co/handy-computer/parakeet-ultra-gguf) of Moondream's [Parakeet
Ultra](https://huggingface.co/moondream/parakeet-ultra), which is made from [NVIDIA's
Parakeet](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) ([CC BY
4.0](https://creativecommons.org/licenses/by/4.0/)). husub runs [yt-dlp](https://github.com/yt-dlp/yt-dlp),
[ffmpeg](https://ffmpeg.org) and [Deno](https://deno.com), which you install yourself. It does not belong to YouTube,
Google, Anthropic, OpenAI, NVIDIA, Moondream or Mozilla.
