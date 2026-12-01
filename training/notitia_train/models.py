"""Naming the models one can test: the base, a training run, a module from elsewhere, a model of the gateway."""

import json
import math
import re
from pathlib import Path

from .config import ROOT, evaluation_settings, hub_settings
from .hub import trained_adapter

OUTPUTS = ROOT / "outputs"
# Folders of outputs/ that are not training runs.
NOT_RUNS = {"evals", "jobs", "packages"}


def short(base):
    return base.split("/")[-1]


def resolve(spec, cfg, smoke=False):
    """A model as the user names it -> what to load. SystemExit when it cannot be found.

    base | run | run:<name> | adapter:<folder or Hugging Face repo> | gateway:<alias>
    """
    base = (cfg["smoke"] if smoke else cfg["model"])["base"]
    kind, _, rest = spec.partition(":")
    if kind == "base":
        base = rest or base
        return {"spec": f"base:{base}", "kind": "base", "base": base, "adapter": None,
                "label": f"{short(base)} sans module"}
    if kind == "gateway" and rest:
        return {"spec": spec, "kind": "gateway", "alias": rest, "label": f"Passerelle {rest}"}
    if kind == "run":
        name = rest or cfg["run"]["name"] + ("-smoke" if smoke else "")
        repo_id, _ = hub_settings()
        # The team repo holds the run of the configuration, not any run.
        adapter = trained_adapter(OUTPUTS / name, repo_id if not rest and not smoke else None)
        if not adapter:
            raise SystemExit(f"Aucun module pour l'entraînement « {name} » : entraîne d'abord, ou lance « run unpack ».")
        return {"spec": f"run:{name}", "kind": "adapter", "base": adapter_base(adapter) or base, "adapter": adapter,
                "label": name}
    if kind == "adapter" and rest:
        return {"spec": spec, "kind": "adapter", "base": adapter_base(rest) or base, "adapter": rest,
                "label": rest.replace("\\", "/").rstrip("/").split("/")[-1]}
    raise SystemExit(f"Modèle inconnu : {spec}. Au choix : base, run, run:<nom>, adapter:<dossier>, gateway:<alias>.")


def completers(wanted, token=None):
    """Yields (model, complete) for each resolved model, where complete(system, user, max_new_tokens) gives its reply.

    Weights are loaded once: a base model rides on the module trained on it, switched off.
    """
    for model in (m for m in wanted if m["kind"] == "gateway"):
        from .gateway import Gateway
        gateway = Gateway()
        yield model, lambda system, user, limit, alias=model["alias"]: gateway.chat(
            alias, [{"role": "system", "content": system}, {"role": "user", "content": user}],
            temperature=0, max_tokens=limit)

    from .local import LocalModel
    bases = [m for m in wanted if m["kind"] == "base"]
    for model in (m for m in wanted if m["kind"] == "adapter"):
        loaded = LocalModel(model["base"], model["adapter"], token)
        yield model, loaded.complete
        for base in [b for b in bases if b["base"] == model["base"]]:
            bases.remove(base)
            yield base, lambda *args, loaded=loaded: loaded.complete(*args, adapter=False)
        del loaded
    for base in bases:
        loaded = LocalModel(base["base"])
        yield base, loaded.complete
        del loaded


def _weights_file(model, name):
    """A file of a model, from its folder or from the Hugging Face cache of this machine, never from the network."""
    folder = Path(model)
    if folder.is_dir():
        return folder / name if (folder / name).exists() else None
    try:
        from huggingface_hub import try_to_load_from_cache
        found = try_to_load_from_cache(model, name)
    except Exception:
        return None
    return Path(found) if isinstance(found, str) else None


def _parameters(base):
    index = _weights_file(base, "model.safetensors.index.json")
    if index:
        # Weights are stored in 16 bits: two bytes a parameter.
        return json.loads(index.read_text(encoding="utf-8"))["metadata"]["total_size"] // 2
    weights = _weights_file(base, "model.safetensors")
    if not weights:
        return None
    with open(weights, "rb") as f:
        header = json.loads(f.read(int.from_bytes(f.read(8), "little")))
    return sum(math.prod(tensor["shape"]) for name, tensor in header.items() if name != "__metadata__")


def size(model, cfg):
    """How big a model is, read from its files without loading it; None for what this machine cannot tell."""
    if model["kind"] == "gateway":
        billions = evaluation_settings(cfg)["sizes"].get(model["spec"])
        parameters = round(billions * 1e9) if billions else None
        module = None
    else:
        parameters = _parameters(model["base"])
        module = _weights_file(model["adapter"], "adapter_model.safetensors") if model.get("adapter") else None
    return {"parameters": parameters, "module_bytes": module.stat().st_size if module else None,
            # 4 bits a parameter once quantized for a phone, plus about a tenth for what stays in 16 bits.
            "quantized_bytes": round(parameters * 0.5 * 1.1) if parameters else None}


def adapter_base(adapter):
    """The base model a module was trained on, as PEFT wrote it down; None for a module that is not on this disk."""
    try:
        with open(f"{adapter}/adapter_config.json", encoding="utf-8") as f:
            return json.load(f).get("base_model_name_or_path")
    except (OSError, ValueError):
        return None


def runs():
    """The training runs found on this machine, finished or only started: [{name, finished, ...}]."""
    found = []
    for folder in sorted(OUTPUTS.glob("*")) if OUTPUTS.exists() else []:
        if not folder.is_dir() or folder.name in NOT_RUNS:
            continue
        adapter = trained_adapter(folder, None)
        if not adapter:
            continue
        details = {}
        if (folder / "final" / "notitia_run.json").exists():
            details = json.loads((folder / "final" / "notitia_run.json").read_text(encoding="utf-8"))
        found.append({"name": folder.name, "finished": (folder / "final").exists(), "base": adapter_base(adapter),
                      "adapter": str(adapter), "finished_on": details.get("finished"),
                      **{key: details.get(key) for key in ("tasks", "data", "steps", "losses")}})
    return found


def slug(spec):
    return re.sub(r"[^A-Za-z0-9._-]+", "-", spec).strip("-")
