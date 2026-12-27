#!/bin/bash
# One step of installing and using husub the way a person does, for trial.yml. Usage: trial.sh <step> [words]
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
WORK="${RUNNER_TEMP//\\//}/trial"
VIDEO=nAT2kdsI-w0
# Small enough for a computer without a graphics chip, and not good at Hungarian.
MODEL=gemma3:1b
if [[ "$RUNNER_OS" == Windows ]]; then
  WINDOWS=yes EXE=.exe
  LOCAL="$(cygpath "$LOCALAPPDATA")"
  DATA="$LOCAL/husub"
else
  WINDOWS='' EXE=''
  DATA="$HOME/.local/share/husub"
fi
HUSUB="$DATA/bin/husub$EXE"
PYTHON="$(command -v python3 || command -v python)"
mkdir -p "$WORK"

# Runs a command, however it ends, and fails if it does not say what it should. Also says how long that took.
says() {
  local expected="$1" start=$SECONDS said
  shift
  "$@" 2>&1 | tee "$WORK/said.txt" || true
  said="$(cat "$WORK/said.txt")"
  echo "== $((SECONDS - start)) s for ${*:2}"
  [[ "$said" == *"$expected"* ]] || { echo "It should have said: $expected"; return 1; }
}

# Does another step in the background. The next one waits for it.
start() {
  # shellcheck disable=SC2016 # The inner bash fills these in.
  nohup bash -c 'bash "$0" "$@" && echo "== done" || echo "== failed"' "$0" "$@" > "$WORK/$1.log" 2>&1 &
}

wait_for() {
  local log="$WORK/$1.log"
  for _ in {1..300}; do
    if grep -q "^== " "$log"; then break; fi
    sleep 2
  done
  grep -q "^== done" "$log" || { tail -n 30 "$WORK"/*.log; return 1; }
}

winget_install() {
  winget install --exact --id "$1" --accept-source-agreements --accept-package-agreements --disable-interactivity
}

is_ollama_awake() {
  curl --silent --fail --output "$WORK/ollama.json" http://127.0.0.1:11434/api/version
}

get_ollama() {
  local ollama=/usr/local/bin/ollama
  if [[ $WINDOWS ]]; then
    winget_install Ollama.Ollama
    ollama="$LOCAL/Programs/Ollama/ollama.exe"
  else
    curl --fail --silent --show-error --location https://ollama.com/install.sh | sh
    # Its service belongs to somebody else, who has their own models.
    sudo systemctl disable --now ollama
  fi
  is_ollama_awake || nohup "$ollama" serve > "$WORK/serve.log" 2>&1 &
  for _ in {1..60}; do is_ollama_awake && break; sleep 1; done
  # What has arrived stays when it breaks off.
  for _ in {1..3}; do
    if "$ollama" pull "$MODEL" > "$WORK/pull.log" 2>&1; then return; fi
  done
  return 1
}

get_programs() {
  echo "$(nproc) processors"
  if [[ $WINDOWS ]]; then
    winget_install yt-dlp.yt-dlp
    return
  fi
  sudo apt-get update --quiet=2
  sudo apt-get install --yes --quiet=2 ffmpeg
  curl --fail --silent --show-error --location --create-dirs --output ~/.local/bin/yt-dlp \
    https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux
  chmod +x ~/.local/bin/yt-dlp
  curl --fail --silent --show-error --location https://deno.land/install.sh | sh -s -- -y
}

# YouTube refuses GitHub's machines. So this puts something in front of the real yt-dlp that tells it about a recording
# in the public domain instead: a poem by Petőfi, read for LibriVox. Everything else is as husub wants it.
get_video() {
  local real ffmpeg=ffmpeg
  if [[ $WINDOWS ]]; then
    real="$(ls "$LOCAL"/Microsoft/WinGet/Packages/yt-dlp.yt-dlp_*/yt-dlp.exe)"
    ffmpeg="$(ls "$LOCAL"/Microsoft/WinGet/Packages/yt-dlp.FFmpeg_*/ffmpeg-*/bin/ffmpeg.exe)"
  else
    real="$WORK/yt-dlp"
    mv ~/.local/bin/yt-dlp "$real"
  fi
  mkdir -p "$WORK/web" ~/.local/bin
  curl --fail --silent --show-error --location --output "$WORK/whole.mp3" \
    https://archive.org/download/janos_vitez_dii_librivox/janosvitez_1_petofi_64kb.mp3
  "$ffmpeg" -y -loglevel error -ss 30 -t 25 -i "$WORK/whole.mp3" "$WORK/web/sound.mp3"
  nohup "$PYTHON" -m http.server 8123 --bind 127.0.0.1 --directory "$WORK/web" > "$WORK/web.log" 2>&1 &
  cat > "$WORK/info.json" << END
{"id": "$VIDEO", "title": "János vitéz", "duration": 25, "is_live": false, "live_status": "not_live",
 "webpage_url": "https://www.youtube.com/watch?v=$VIDEO", "extractor": "youtube", "extractor_key": "Youtube",
 "formats": [{"format_id": "1", "url": "http://127.0.0.1:8123/sound.mp3", "ext": "mp3", "vcodec": "none",
              "acodec": "mp3", "abr": 64, "protocol": "http"}]}
END
  if [[ $WINDOWS ]]; then
    printf '@"%s" --load-info-json "%s" %%*\r\n' "$(cygpath -w "$real")" "$(cygpath -w "$WORK/info.json")" \
      > ~/.local/bin/yt-dlp.cmd
  else
    printf '#!/bin/sh\nexec "%s" --load-info-json "%s" "$@"\n' "$real" "$WORK/info.json" > ~/.local/bin/yt-dlp
    chmod +x ~/.local/bin/yt-dlp
  fi
}

# As if somebody had just unpacked it. Nobody has signed in to anything here, so it cannot be content yet.
install() {
  # Chrome has never been started here, and husub only tells the browsers that somebody uses.
  [[ $WINDOWS ]] || mkdir -p ~/.config/google-chrome
  cp "$ROOT/helper/target/release/husub$EXE" "$WORK/new-husub$EXE"
  says "It is installed, though." "$WORK/new-husub$EXE" install
}

makers() {
  npm config set prefix "$([[ $WINDOWS ]] && cygpath -w "$APPDATA/npm" || echo ~/.local)"
  npm install --global --no-fund --no-audit @anthropic-ai/claude-code @openai/codex
  says "Claude says: Not logged in" "$HUSUB" translator claude
  says "Codex says: " "$HUSUB" translator codex
}

local_model() {
  wait_for get_ollama
  says "translation: ready" "$HUSUB" translator ollama "$MODEL"
  # From here on husub has to start Ollama itself.
  if [[ $WINDOWS ]]; then
    taskkill //F //IM "ollama app.exe" || true
    taskkill //F //IM ollama.exe || true
  else
    pkill -x ollama
  fi
  for _ in {1..30}; do is_ollama_awake || break; sleep 1; done
  says "translation: ready" "$HUSUB" check
}

subtitle() {
  says "subtitles.srt" "$HUSUB" sub "$VIDEO" -o "$WORK/subtitles.srt"
  cat "$WORK/subtitles.srt"
  [[ $(grep -c -- "-->" "$WORK/subtitles.srt") -ge 3 ]]
}

browser() {
  [[ -d "$WORK/extension" ]] || node "$ROOT/extension/build.mjs" "$WORK/extension"
  "$PYTHON" -m pip install --quiet --disable-pip-version-check selenium 2> "$WORK/pip.log" || cat "$WORK/pip.log"
  # Only the first one waits for a whole video. The others get the saved subtitles.
  [[ "$1" != firefox ]] || rm -r "$DATA/cache"
  PYTHONIOENCODING=utf-8 "$PYTHON" "$HERE/browsers.py" "$WORK/extension" "$1" "$VIDEO"
}

quiet() {
  sleep 3
  if [[ $WINDOWS ]]; then tasklist; else ps -eo args; fi > "$WORK/running.txt"
  if grep -iE 'husub|ollama|yt-dlp|ffmpeg|deno' "$WORK/running.txt" | grep -v trial.sh; then return 1; fi
}

remove() {
  # On Windows, this is on another drive than husub.
  export TMP="$RUNNER_TEMP" TEMP="$RUNNER_TEMP"
  says "husub is gone." "$HUSUB" remove
  # Only the subtitles stay, and Windows keeps the program that was running until somebody empties its temp folder.
  [[ "$(ls "$DATA")" == cache ]]
  [[ ! $WINDOWS ]] || ls "$LOCAL"/Temp/*-husub.exe
}

"$@"
