#!/usr/bin/env bash
# Fetches whisper.cpp, the submodule core/ggml/whisper.cpp, at the commit this repo pins, without its history, and only
# what core/ggml/CMakeLists.txt builds: its AGENTS.md, its test models and its other backends never enter the tree
# (docs/adr/0019-whisper.md). Run by ./notitia and by the CI; does nothing once the right commit is there.
set -euo pipefail
# The bash of Git for Windows rewrites an argument that starts with / into a Windows path before git.exe reads it: the
# patterns below would match nothing, and the folder would stay empty.
export MSYS_NO_PATHCONV=1

root="$(cd "$(dirname "$0")/../.." && pwd)"
path=core/ggml/whisper.cpp
cd "$root"

pinned="$(git ls-files --stage -- "$path" | awk '{print $2}')"
[ -n "$pinned" ] || pinned="$(git ls-tree HEAD -- "$path" | awk '{print $3}')"
[ -n "$pinned" ] || { echo "core/ggml/whisper.cpp is not a submodule of this repo" >&2; exit 1; }
url="$(git config --file .gitmodules "submodule.$path.url")"

if [ ! -e "$path/.git" ]; then
  rm -rf "$path"
  git clone --quiet --no-checkout --filter=blob:none "$url" "$path"
  git submodule absorbgitdirs "$path" >/dev/null 2>&1
fi
git -C "$path" sparse-checkout set --no-cone \
  '/CMakeLists.txt' '/LICENSE' '/cmake/' '/include/' '/src/*' '!/src/*/' '/src/aneforge/' \
  '/ggml/CMakeLists.txt' '/ggml/cmake/' '/ggml/include/' '/ggml/src/*' '!/ggml/src/ggml-*/' '/ggml/src/ggml-cpu/'
if [ "$(git -C "$path" rev-parse HEAD 2>/dev/null)" != "$pinned" ]; then
  git -C "$path" fetch --quiet --depth 1 origin "$pinned"
  git -C "$path" checkout --quiet --detach "$pinned"
fi
