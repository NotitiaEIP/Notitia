#!/bin/sh
# Met le modèle de transcription et ses licences dans l'app, à chaque build d'Xcode. Sans modèle, l'app se construit
# quand même : elle transcrit alors avec le moteur d'Apple, et les réglages le disent.
set -eu

FROM="$SRCROOT/build/models"
RESOURCES="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH"

mkdir -p "$RESOURCES/models" "$RESOURCES/notices"
cp "$SRCROOT/../../desktop/src-tauri/notices/openai-whisper.txt" "$RESOURCES/notices/openai-whisper.txt"
cp "$SRCROOT/../../core/ggml/whisper.cpp/LICENSE" "$RESOURCES/notices/whisper.cpp.txt"

found=
for model in "$FROM"/ggml-*.bin; do
  [ -f "$model" ] || continue
  found=yes
  copy="$RESOURCES/models/$(basename "$model")"
  # 264 Mo : copiés une fois. Sur le même disque, `-c` ne prend pas de place en plus.
  if [ ! -f "$copy" ] || [ "$(stat -f %z "$model")" != "$(stat -f %z "$copy")" ]; then
    cp -c "$model" "$copy" 2>/dev/null || cp "$model" "$copy"
  fi
done
[ -n "$found" ] || echo "warning: Modèle de Notitia absent : lancez macos/apple/fetch-model.sh. En attendant, Apple transcrit."
