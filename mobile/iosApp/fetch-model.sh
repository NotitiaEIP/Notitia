#!/bin/sh
# Fetches the Whisper model the iPhone app carries, once, from the release models-v1 of this repo: build-core.sh then puts
# it into the app. Run by ./notitia ios, never by the app, which downloads nothing. The core names the file and checks
# its bytes (core/src/engine/known.rs).
set -eu

IOS_APP="$(cd "$(dirname "$0")" && pwd)"
MODELS="$IOS_APP/build/models"
PATH="$HOME/.cargo/bin:$PATH"

known() {
  (cd "$IOS_APP/../../core" && cargo run --quiet --locked --release --example known -- "$@")
}

FILE="$(known preferred)"
[ ! -f "$MODELS/$FILE" ] || exit 0

# Checked before it takes its place: a download cut short is never taken for the model.
PART="$MODELS/part"
mkdir -p "$PART"
trap 'rm -rf "$PART"' EXIT
echo "Téléchargement du modèle Whisper (264 Mo), une seule fois..."
curl --fail --location --progress-bar --output "$PART/$FILE" \
  "https://github.com/NotitiaEIP/Notitia/releases/download/models-v1/$FILE"
known check "$PART/$FILE"
mv "$PART/$FILE" "$MODELS/$FILE"
