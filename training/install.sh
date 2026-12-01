#!/usr/bin/env bash
# Linux counterpart of install.bat: install.py creates .venv with the PyTorch build that fits this machine.
set -euo pipefail
cd "$(dirname "$0")"

for candidate in python3.13 python3.12 python3.11 python3.10 python3 python; do
    if command -v "$candidate" >/dev/null 2>&1; then
        exec "$candidate" install.py "$@"
    fi
done
echo "Python 3.10 à 3.13 est nécessaire : installe python3 et python3-venv, puis relance ./install.sh" >&2
exit 1
