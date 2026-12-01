"""Training choices live in configs/*.toml, secrets in .env."""

import json
import os
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# The Flutter app's gateway settings (MVP_Notitia, cloned next to this repo), so the machine that already runs the app
# needs no copy.
APP_GATEWAY_FILE = ROOT.parent.parent / "MVP_Notitia" / "env" / "ai.json"

os.environ.setdefault("HF_HUB_DISABLE_SYMLINKS_WARNING", "1")
# Xet downloads stalled for good on the team's home connections; plain HTTP resumes fine.
os.environ.setdefault("HF_HUB_DISABLE_XET", "1")


def load_env(path=ROOT / ".env"):
    if not path.exists():
        return
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        value = value.strip().strip('"').strip("'")
        if value:
            os.environ.setdefault(key.strip(), value)


def load_config(path):
    path = Path(path)
    if not path.is_absolute():
        path = ROOT / path
    with open(path, "rb") as f:
        return tomllib.load(f)


REFERENCES = ["gateway:notitia-smart", "gateway:notitia-fast"]


def evaluation_settings(cfg):
    """How a recipe's modules are judged; recipes written before the [evaluation] section get the defaults."""
    found = cfg.get("evaluation") or {}
    return {"references": list(found.get("references", REFERENCES)),
            "after_training": bool(found.get("after_training", True)),
            "sizes": dict(found.get("sizes") or {})}


def gateway_settings():
    """The app's own gateway: what « run serve » forwards to, as the app would."""
    url, key = os.environ.get("AI_BASE_URL"), os.environ.get("AI_API_KEY")
    if (not url or not key) and APP_GATEWAY_FILE.exists():
        data = json.loads(APP_GATEWAY_FILE.read_text(encoding="utf-8"))
        url = url or data.get("AI_BASE_URL")
        key = key or data.get("AI_API_KEY")
    return url, key


TRAINING_URL = "https://api.deepinfra.com/v1/openai"
# The models behind the gateway's names, at DeepInfra: recipes and marks keep the names of the kit.
TRAINING_MODELS = {"notitia-smart": "deepseek-ai/DeepSeek-V4-Flash",
                   "notitia-fast": "mistralai/Mistral-Small-3.2-24B-Instruct-2506"}


def api_settings():
    """Where the big models answer for training (teacher, readers, references): the team's own key at DeepInfra
    when .env has one, the app's gateway otherwise, whose small monthly budget is the app's."""
    key = os.environ.get("AI_API_KEY_TRAINING")
    if key:
        return {"name": "DeepInfra", "url": os.environ.get("AI_BASE_URL_TRAINING") or TRAINING_URL, "key": key,
                "models": dict(TRAINING_MODELS)}
    url, key = gateway_settings()
    return {"name": "passerelle Notitia", "url": url and url.rstrip("/") + "/v1", "key": key, "models": {}}


def hub_settings():
    return os.environ.get("HF_REPO") or None, os.environ.get("HF_TOKEN") or None


load_env()
