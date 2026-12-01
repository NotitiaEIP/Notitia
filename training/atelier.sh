#!/usr/bin/env bash
# Linux counterpart of atelier.bat: installs the first time, checks the machine, then opens the workshop.
# On a server without a screen: ./atelier.sh --no-browser, and an SSH tunnel to port 8766.
set -uo pipefail
cd "$(dirname "$0")"

if [ ! -f .venv/bin/python ] && [ ! -f .venv/Scripts/python.exe ]; then
    echo "Première fois sur cette machine : installation, quelques minutes..."
    bash install.sh || { echo "L'installation n'a pas abouti : relis les messages au-dessus." >&2; exit 1; }
fi

echo "Vérification de la machine..."
bash run.sh check
echo
echo "Ouverture de l'atelier sur http://127.0.0.1:8766. Ctrl+C pour l'arrêter."
exec bash run.sh studio "$@"
