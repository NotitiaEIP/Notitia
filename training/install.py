"""Create .venv and install PyTorch for this machine (NVIDIA GPU or CPU only), then the rest."""

import re
import shutil
import subprocess
import sys
import venv
from pathlib import Path

ROOT = Path(__file__).resolve().parent
VENV = ROOT / ".venv"
PYTHON = VENV / "Scripts" / "python.exe" if sys.platform == "win32" else VENV / "bin" / "python"

# RTX 50 cards (Blackwell) need a CUDA 12.8+ build of PyTorch; 13.0 builds get the newest versions.
TORCH_BUILDS = [
    ((13, 0), "https://download.pytorch.org/whl/cu130", "torch"),
    ((12, 8), "https://download.pytorch.org/whl/cu128", "torch==2.11.0"),
]
CPU_BUILD = ("https://download.pytorch.org/whl/cpu", "torch")


def nvidia_cuda_version():
    """CUDA version the installed NVIDIA driver supports, or None without an NVIDIA GPU."""
    if not shutil.which("nvidia-smi"):
        return None
    try:
        out = subprocess.run(["nvidia-smi"], capture_output=True, text=True, timeout=30).stdout
    except (OSError, subprocess.TimeoutExpired):
        return None
    match = re.search(r"CUDA Version:\s*(\d+)\.(\d+)", out)
    return (int(match.group(1)), int(match.group(2))) if match else None


def pip(*args):
    subprocess.run([str(PYTHON), "-m", "pip", "install", "--retries", "10", "--timeout", "60", *args], check=True)


def main():
    if not (3, 10) <= sys.version_info[:2] <= (3, 13):
        sys.exit(f"Python {sys.version.split()[0]} détecté : il faut Python 3.10 à 3.13 (3.13 conseillé).")

    if not PYTHON.exists():
        print("Création de l'environnement .venv ...")
        venv.create(VENV, with_pip=True)
    pip("--upgrade", "pip")

    cuda = nvidia_cuda_version()
    if cuda is None:
        print("Pas de carte NVIDIA : installation de PyTorch pour processeur (test du code seulement).")
        index, torch_spec = CPU_BUILD
    else:
        build = next((b for b in TORCH_BUILDS if cuda >= b[0]), None)
        if build is None:
            sys.exit(f"Le pilote NVIDIA gère CUDA {cuda[0]}.{cuda[1]} : il faut au moins 12.8. "
                     "Mets à jour le pilote (NVIDIA App ou nvidia.com/drivers), puis relance install.bat.")
        _, index, torch_spec = build
        print(f"Carte NVIDIA détectée (CUDA {cuda[0]}.{cuda[1]}) : installation de PyTorch depuis {index}")

    pip(torch_spec, "--index-url", index)
    pip("-r", str(ROOT / "requirements.txt"))

    env_file = ROOT / ".env"
    if not env_file.exists():
        shutil.copy(ROOT / ".env.example", env_file)
        print("Fichier .env créé à partir de .env.example : remplis-le avant de générer des données.")

    print("\nVérification de l'installation :\n")
    subprocess.run([str(PYTHON), "-X", "utf8", "-m", "notitia_train", "check"], cwd=ROOT)


if __name__ == "__main__":
    main()
