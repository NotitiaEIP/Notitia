#!/bin/sh
# Builds the Rust core for the iPhone and generates the Swift that calls it. Xcode runs this script before it
# compiles. `./notitia ios` and the CI also run it once before Xcode: Xcode lists the Swift files of a build
# before any script runs, so the very first build would miss the generated file.
set -eu

IOS_APP="$(cd "$(dirname "$0")" && pwd)"
OUT="$IOS_APP/build/core"
GENERATED="$IOS_APP/iosApp/Generated"

# Xcode starts its scripts without the PATH of a terminal: Rust, then CMake from Homebrew or from its own app.
PATH="$HOME/.cargo/bin:$PATH:/opt/homebrew/bin:/usr/local/bin:/Applications/CMake.app/Contents/bin"
export PATH
if ! command -v cargo >/dev/null 2>&1; then
  echo "error: Rust introuvable. Installe-le depuis https://rustup.rs, puis relance le build." >&2
  exit 1
fi

if ! command -v cmake >/dev/null 2>&1; then
  echo "error: CMake introuvable : il compile Whisper. Installe-le (brew install cmake), puis relance le build." >&2
  exit 1
fi

# Xcode points SDKROOT at the iPhone SDK, which would break the build of the generator, a Mac program.
unset SDKROOT

case "${PLATFORM_NAME:-iphonesimulator}" in
  iphoneos) TARGET=aarch64-apple-ios ;;
  *) TARGET=aarch64-apple-ios-sim ;;
esac

# Set by Xcode alone: read from its project for the CI and ./notitia ios, so that both build the same library.
if [ -z "${IPHONEOS_DEPLOYMENT_TARGET:-}" ]; then
  IPHONEOS_DEPLOYMENT_TARGET="$(sed -n 's/.*IPHONEOS_DEPLOYMENT_TARGET = \(.*\);/\1/p' "$IOS_APP/iosApp.xcodeproj/project.pbxproj" | head -1)"
fi
export IPHONEOS_DEPLOYMENT_TARGET

cd "$IOS_APP/../../core"

if ! bash ggml/fetch.sh; then
  echo "error: whisper.cpp n'a pas pu être récupéré : vérifie la connexion, puis relance le build." >&2
  exit 1
fi

# The static library alone: next to a dynamic one, the linker would pick the dynamic one, which the app does not embed.
cargo rustc -p notitia-ffi --features whisper --release --target "$TARGET" --crate-type staticlib

mkdir -p "$OUT" "$GENERATED"
cp "target/$TARGET/release/libnotitia_core.a" "$OUT/libnotitia_core.a"
# Without `--metadata-no-deps`, the generator downloads the crates of every platform, Windows included, and on a slow
# network the build hangs without a word. The bridge only needs the crates of the repo.
cargo run -p uniffi-bindgen -- generate "$OUT/libnotitia_core.a" --language swift --no-format --metadata-no-deps --out-dir "$OUT"

# Only when it changed, so Xcode does not recompile the app at every build.
if ! cmp -s "$OUT/notitia_core.swift" "$GENERATED/notitia_core.swift"; then
  cp "$OUT/notitia_core.swift" "$GENERATED/notitia_core.swift"
fi

# The model fetch-model.sh left there goes into the app, before Xcode signs it. Without it, the app builds all the same
# and hears with Apple's model. Its time is kept: the core knows a model by it, and it is not copied again.
if [ -n "${TARGET_BUILD_DIR:-}" ] && [ -n "${UNLOCALIZED_RESOURCES_FOLDER_PATH:-}" ]; then
  MODELS="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/models"
  for MODEL in "$IOS_APP"/build/models/*.bin; do
    if [ ! -f "$MODEL" ]; then
      echo "warning: Aucun modèle Whisper : l'app transcrira avec celui d'Apple. Lance mobile/iosApp/fetch-model.sh, puis relance le build."
    elif [ ! -f "$MODELS/${MODEL##*/}" ] || [ "$MODEL" -nt "$MODELS/${MODEL##*/}" ]; then
      mkdir -p "$MODELS"
      cp -p "$MODEL" "$MODELS/"
    fi
  done
  # Their licenses ask for their notices beside them.
  NOTICES="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/notices"
  mkdir -p "$NOTICES"
  cp ggml/whisper.cpp/LICENSE "$NOTICES/whisper.cpp.txt"
  cp ../desktop/src-tauri/notices/openai-whisper.txt "$NOTICES/"
fi
