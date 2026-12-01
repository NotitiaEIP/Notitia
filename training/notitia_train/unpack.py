"""Install a checkpoint zipped by a colleague with « run pack », ready for « run train --resume »."""

import argparse
import re
import zipfile
from pathlib import Path

from .config import ROOT, load_config
from .hub import checkpoint_step


def main(argv):
    parser = argparse.ArgumentParser(prog="run unpack", description=__doc__)
    parser.add_argument("archive", help="le fichier .zip reçu")
    parser.add_argument("--config", default="configs/prototype.toml")
    parser.add_argument("--smoke", action="store_true", help="pour reprendre le test --smoke")
    args = parser.parse_args(argv)

    run_name = load_config(args.config)["run"]["name"] + ("-smoke" if args.smoke else "")
    checkpoints_dir = ROOT / "outputs" / run_name / "checkpoints"
    with zipfile.ZipFile(args.archive) as z:
        names = z.namelist()
        top = {name.split("/")[0] for name in names}
        # One checkpoint folder and nothing else: a crafted zip could otherwise write anywhere.
        if len(top) != 1 or not re.fullmatch(r"checkpoint-\d+", next(iter(top))) \
                or any(".." in Path(name).parts for name in names):
            raise SystemExit("Ce fichier ne vient pas de « run pack ».")
        z.extractall(checkpoints_dir)

    folder = checkpoints_dir / next(iter(top))
    print(f"Point de sauvegarde de l'étape {checkpoint_step(folder)} installé dans {folder.relative_to(ROOT)}.")
    print(f"Lance maintenant « run train --resume{' --smoke' if args.smoke else ''} ».")
