#!/bin/bash
# Builds husub from this folder and installs it, on macOS or Linux. Nothing is left running: the browser starts it when
# you ask for subtitles, and ends it afterwards.
# Usage: scripts/install.sh [options]   install or update, with options for cargo such as --features vulkan
#        scripts/install.sh remove      undo that, but keep the subtitles that were made
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# The same folder that husub itself uses, see helper/src/system.rs.
if [[ -n "${HUSUB_FOLDER:-}" ]]; then
  FOLDER="$HUSUB_FOLDER"
elif [[ "$(uname)" == Darwin ]]; then
  FOLDER="$HOME/Library/Application Support/husub"
elif [[ "${XDG_DATA_HOME:-}" == /* ]]; then
  FOLDER="$XDG_DATA_HOME/husub"
else
  FOLDER="$HOME/.local/share/husub"
fi
if [[ "${1:-}" == remove ]]; then
  exec "$FOLDER/bin/husub" remove
fi

# Homebrew's rustup does not put cargo on the PATH.
if ! command -v cargo > /dev/null && command -v rustup > /dev/null; then
  PATH="$(dirname "$(rustup which cargo)"):$PATH"
fi
missing=()
for program in cargo cmake node; do
  command -v "$program" > /dev/null || missing+=("$program")
done
if (( ${#missing[@]} )); then
  echo "Building husub needs these programs too: ${missing[*]}" >&2
  exit 1
fi

# Building takes 600 MB, so that happens in a folder that is deleted afterwards.
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
echo "Building husub (a minute or two)"
CARGO_HOME="$WORK/cargo" CARGO_TARGET_DIR="$WORK/target" \
  cargo build --release --locked --quiet --manifest-path "$ROOT/helper/Cargo.toml" "$@"
node "$ROOT/extension/build.mjs" "$FOLDER/extension"
"$WORK/target/release/husub" install
