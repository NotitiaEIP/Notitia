#!/usr/bin/env bash
# Linux counterpart of run.bat: « ./run.sh <commande> » runs a command of the workshop.
set -euo pipefail
cd "$(dirname "$0")"

python=.venv/bin/python
# Git Bash on Windows keeps the virtual environment in Scripts/.
[ -x "$python" ] || python=.venv/Scripts/python.exe
if [ ! -f "$python" ]; then
    echo "Lance d'abord ./install.sh" >&2
    exit 1
fi
exec "$python" -X utf8 -m notitia_train "$@"
