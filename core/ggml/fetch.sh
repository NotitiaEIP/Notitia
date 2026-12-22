#!/usr/bin/env bash
# Fetches whisper.cpp and llama.cpp, the submodules core/ggml/whisper.cpp and core/ggml/llama.cpp, at the commits this
# repo pins, without their history, and only what core/ggml/CMakeLists.txt builds: their AGENTS.md, their test models,
# their tools and their other backends never enter the tree (docs/adr/0019-whisper.md, docs/adr/0026-llama.md). Run by
# ./notitia and by the CI; does nothing once the right commits are there.
set -euo pipefail
# The bash of Git for Windows rewrites an argument that starts with / into a Windows path before git.exe reads it: the
# patterns below would match nothing, and the folder would stay empty.
export MSYS_NO_PATHCONV=1

root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

# The submodule at `path`, with what the patterns that follow name.
fetch() {
  local path="$1"
  shift
  local pinned url
  pinned="$(git ls-files --stage -- "$path" | awk '{print $2}')"
  [ -n "$pinned" ] || pinned="$(git ls-tree HEAD -- "$path" | awk '{print $3}')"
  [ -n "$pinned" ] || { echo "$path is not a submodule of this repo" >&2; exit 1; }
  url="$(git config --file .gitmodules "submodule.$path.url")"

  if [ ! -e "$path/.git" ]; then
    rm -rf "$path"
    git clone --quiet --no-checkout --filter=blob:none "$url" "$path"
    git submodule absorbgitdirs "$path" >/dev/null 2>&1
  fi
  git -C "$path" sparse-checkout set --no-cone "$@"
  if [ "$(git -C "$path" rev-parse HEAD 2>/dev/null)" != "$pinned" ]; then
    git -C "$path" fetch --quiet --depth 1 origin "$pinned"
    git -C "$path" checkout --quiet --detach "$pinned"
  fi
}

fetch core/ggml/whisper.cpp \
  '/CMakeLists.txt' '/LICENSE' '/cmake/' '/include/' '/src/*' '!/src/*/' '/src/aneforge/' \
  '/ggml/CMakeLists.txt' '/ggml/cmake/' '/ggml/include/' '/ggml/src/*' '!/ggml/src/ggml-*/' '/ggml/src/ggml-cpu/'
# Built on the ggml of whisper.cpp: of its own ggml/, only the helper its CMake includes by path, the same as
# whisper.cpp's. Its CMake adds the header-only libraries of vendor/ whatever it builds; cpp-httplib only for its tools.
fetch core/ggml/llama.cpp \
  '/CMakeLists.txt' '/LICENSE' '/cmake/' '/include/' '/src/' '/vendor/*' '!/vendor/cpp-httplib/' \
  '/ggml/cmake/common.cmake'
