#!/bin/sh
# Compile le cœur Rust pour le Mac et génère le Swift qui l'appelle, dans build/core/. La cible NotitiaCore du projet
# Xcode lance ce script avant de compiler : rien à lancer à la main.
set -eu

APP="$(cd "$(dirname "$0")" && pwd)"
OUT="$APP/build/core"

# Xcode lance ses scripts sans le PATH d'un terminal.
PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/Applications/CMake.app/Contents/bin:$PATH"
if ! command -v cargo >/dev/null 2>&1; then
  echo "error: Rust introuvable. Installez-le depuis https://rustup.rs, puis relancez le build." >&2
  exit 1
fi

# Whisper, l'IA de Notitia qui transcrit, est en C++ (docs/adr/0019).
if ! command -v cmake >/dev/null 2>&1; then
  echo "error: CMake introuvable. Installez-le avec « brew install cmake », ou depuis https://cmake.org/download, puis relancez le build." >&2
  exit 1
fi
bash "$APP/../../core/ggml/fetch.sh"

cd "$APP/../../core"
mkdir -p "$OUT/new"

# Xcode dit pour quelles puces il construit : celle du Mac pendant le développement, les deux pour une version publiée.
set --
for arch in ${ARCHS:-$(uname -m)}; do
  case "$arch" in
    arm64) target=aarch64-apple-darwin ;;
    *) target=x86_64-apple-darwin ;;
  esac
  if command -v rustup >/dev/null 2>&1 && ! rustup target list --installed | grep -qx "$target"; then
    rustup target add "$target"
  fi
  # La bibliothèque statique seule : l'app n'embarque pas la dynamique, que l'éditeur de liens préférerait.
  cargo rustc -p notitia-ffi --release --features whisper --target "$target" --crate-type staticlib
  set -- "$@" "target/$target/release/libnotitia_core.a"
done

if [ "$#" -eq 1 ]; then
  cp "$1" "$OUT/new/libnotitia_core.a"
else
  lipo -create "$@" -output "$OUT/new/libnotitia_core.a"
fi
# Sans `--metadata-no-deps`, le générateur télécharge les crates de toutes les plateformes, Windows compris, et le build
# reste figé sans rien dire si le réseau ne suit pas. Le pont n'a besoin que des crates du repo.
cargo run -p uniffi-bindgen -- generate "$1" --language swift --no-format --metadata-no-deps --out-dir "$OUT/new"
mv "$OUT/new/notitia_coreFFI.modulemap" "$OUT/new/module.modulemap"

# Seulement ce qui a changé, pour qu'Xcode ne recompile pas l'app à chaque build.
for file in libnotitia_core.a notitia_core.swift notitia_coreFFI.h module.modulemap; do
  cmp -s "$OUT/new/$file" "$OUT/$file" || cp "$OUT/new/$file" "$OUT/$file"
done
