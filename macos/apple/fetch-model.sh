#!/bin/bash
# Télécharge le modèle de transcription de Notitia (Whisper small, 264 Mo), une seule fois. Le build Xcode le met ensuite
# dans l'app, qui n'a elle-même aucun accès au réseau. Jamais commité : build/ est ignoré par Git.
# Relancé après une coupure, il reprend où il en était.
set -euo pipefail

APP="$(cd "$(dirname "$0")" && pwd)"
KNOWN="$APP/../../core/src/engine/known.rs"
MODELS="$APP/build/models"

# Le premier modèle que le cœur connaît est celui qu'il préfère : son nom et son empreinte ne s'écrivent que là-bas.
FILE="$(sed -n 's/^ *file: "\(ggml-.*\)",$/\1/p' "$KNOWN" | head -1)"
SHA="$(sed -n 's/^ *sha256: "\([0-9a-f]\{64\}\)",$/\1/p' "$KNOWN" | head -1)"
[ -n "$FILE" ] && [ -n "$SHA" ] || { echo "Modèle introuvable dans $KNOWN" >&2; exit 1; }

matches() { echo "$SHA  $1" | shasum -a 256 -c - >/dev/null 2>&1; }

mkdir -p "$MODELS"
if [ -f "$MODELS/$FILE" ] && matches "$MODELS/$FILE"; then
  echo "Le modèle est déjà là : $MODELS/$FILE"
  exit 0
fi

curl --fail --location --retry 5 --continue-at - --progress-bar --output "$MODELS/$FILE.part" \
  "https://github.com/NotitiaEIP/Notitia/releases/download/models-v1/$FILE"
if ! matches "$MODELS/$FILE.part"; then
  rm -f "${MODELS:?}/${FILE:?}.part"
  echo "Le fichier reçu n'est pas le bon modèle. Relancez ce script." >&2
  exit 1
fi
mv "$MODELS/$FILE.part" "$MODELS/$FILE"
echo "Modèle prêt. Relancez le build dans Xcode."
