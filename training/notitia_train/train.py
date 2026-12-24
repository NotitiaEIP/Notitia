"""LoRA fine-tuning on the app's tasks, one module for all of them, resumable from any machine of the team."""

import argparse
import json
import subprocess
import time

from . import store, tasks
from .config import ROOT, hub_settings, load_config
from .hub import resume_point, set_aside
from .jobs import history, report
from .local import cached_first, render


def commit():
    try:
        return subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True,
                              timeout=10).stdout.strip() or None
    except (OSError, subprocess.TimeoutExpired):
        return None


def progress_point(step, total, logs, memory=None):
    """One point of the curve the workshop draws while training; `memory` is (used, total) in GB on the GPU."""
    used, size = memory or (None, None)
    return {"step": step, "total": total, "loss": round(logs["loss"], 4) if "loss" in logs else None,
            "epoch": round(logs["epoch"], 2) if "epoch" in logs else None, "learning_rate": logs.get("learning_rate"),
            "memory_used": round(used, 1) if used is not None else None,
            "memory_total": round(size, 1) if size is not None else None}


def training_pairs(tokenizer, task, examples):
    pairs = []
    for example in examples:
        prompt, ending = render(tokenizer, tasks.messages(task, example))
        pairs.append({"prompt": prompt, "completion": task.target_text(example["target"]) + ending})
    return pairs


def main(argv):
    parser = argparse.ArgumentParser(prog="run train", description=__doc__)
    parser.add_argument("--config", default="configs/prototype.toml")
    parser.add_argument("--smoke", action="store_true",
                        help="petit modèle, 3 étapes, exemples écrits à la main : vérifie le code en quelques minutes, même sans GPU")
    parser.add_argument("--resume", action="store_true",
                        help="reprend au point de sauvegarde le plus avancé, ici ou sur Hugging Face")
    parser.add_argument("--max-steps", type=int, help="arrête après ce nombre d'étapes")
    parser.add_argument("--no-hub", action="store_true", help="n'envoie rien sur Hugging Face")
    parser.add_argument("--cpu", action="store_true", help="autorise un vrai entraînement sans GPU (très lent)")
    args = parser.parse_args(argv)

    import torch
    from datasets import Dataset
    from peft import LoraConfig
    from transformers import AutoModelForCausalLM, AutoTokenizer, BitsAndBytesConfig, TrainerCallback
    from trl import SFTConfig, SFTTrainer

    cfg = load_config(args.config)
    cuda = torch.cuda.is_available()
    if not cuda and not (args.smoke or args.cpu):
        raise SystemExit("Pas de GPU NVIDIA utilisable. Lance « run train --smoke » pour vérifier le code, "
                         "et entraîne sur un portable RTX ou une machine louée.")

    profile = {**cfg["model"], **(cfg["smoke"] if args.smoke else {})}
    base = profile["base"]
    run_name = cfg["run"]["name"] + ("-smoke" if args.smoke else "")
    run_dir = ROOT / "outputs" / run_name
    checkpoints_dir = run_dir / "checkpoints"
    repo_id, token = hub_settings()
    # The smoke model differs from the real one: its checkpoints must never land in the team repo.
    if args.smoke or args.no_hub:
        repo_id = None

    tokenizer = cached_first(AutoTokenizer.from_pretrained, base)
    pairs, data = [], {}
    for name in cfg["run"]["tasks"]:
        task = tasks.get(name)
        found = store.examples(name, sample=args.smoke)
        if not found:
            raise SystemExit(f"Aucun exemple sûr pour « {task.TITLE} » : lance d'abord « run generate --task {name} ».")
        train, test = store.split(found, cfg["data"]["test_ratio"])
        written = training_pairs(tokenizer, task, train)
        # Past max_length the trainer cuts the end, which is the answer itself: drop those examples instead.
        fitting = [p for p in written
                   if len(tokenizer(p["prompt"] + p["completion"], add_special_tokens=False)["input_ids"])
                   <= profile["max_length"]]
        if len(fitting) < len(written):
            print(f"{task.TITLE} : {len(written) - len(fitting)} exemples plus longs que max_length={profile['max_length']} écartés.")
        print(f"{task.TITLE} : {len(fitting)} exemples d'entraînement, {len(test)} gardés pour l'évaluation.")
        pairs += fitting
        data[name] = {"train": len(fitting), "test": len(test), "fingerprint": store.fingerprint(train)}
    if not pairs:
        raise SystemExit("Aucun exemple ne tient dans max_length : augmente-le dans le fichier de réglages.")
    train_set = Dataset.from_list(pairs)
    if not args.resume:
        set_aside(checkpoints_dir, run_dir / "hub")

    quantization = BitsAndBytesConfig(
        load_in_4bit=True,
        bnb_4bit_quant_type="nf4",
        bnb_4bit_use_double_quant=True,
        bnb_4bit_compute_dtype=torch.bfloat16,
    ) if cuda else None
    model = cached_first(AutoModelForCausalLM.from_pretrained, base, dtype=torch.bfloat16,
                         quantization_config=quantization, device_map={"": 0} if cuda else None)

    class Progress(TrainerCallback):
        def on_log(self, _args, state, control, logs=None, **kwargs):
            if logs and "loss" in logs:
                report(state.global_step, state.max_steps, loss=round(logs["loss"], 4), epoch=round(state.epoch or 0, 2))
                # Reserved, not allocated: what the card really holds back, the figure that runs out first.
                card = torch.cuda.get_device_properties(0).total_memory if cuda else 0
                memory = (torch.cuda.memory_reserved() / 1e9, card / 1e9) if cuda else None
                history(**progress_point(state.global_step, state.max_steps, {"epoch": state.epoch or 0, **logs}, memory))

    train = cfg["train"]
    lora = cfg["lora"]
    trainer = SFTTrainer(
        model=model,
        processing_class=tokenizer,
        train_dataset=train_set,
        peft_config=LoraConfig(r=lora["r"], lora_alpha=lora["alpha"], lora_dropout=lora["dropout"],
                               target_modules="all-linear", task_type="CAUSAL_LM"),
        callbacks=[Progress()],
        args=SFTConfig(
            output_dir=str(checkpoints_dir),
            num_train_epochs=train["epochs"],
            max_steps=args.max_steps or profile.get("max_steps", -1),
            per_device_train_batch_size=train["batch_size"],
            gradient_accumulation_steps=1 if args.smoke else train["grad_accum"],
            learning_rate=train["learning_rate"],
            lr_scheduler_type="cosine",
            # Transformers 5 reads a float below 1 as a share of the total steps.
            warmup_steps=train["warmup_ratio"],
            logging_steps=1 if args.smoke else train["logging_steps"],
            # Saving every smoke step lets the smoke test exercise --resume too.
            save_steps=1 if args.smoke else train["save_steps"],
            save_total_limit=2,
            bf16=cuda,
            gradient_checkpointing=cuda,
            gradient_checkpointing_kwargs={"use_reentrant": False},
            max_length=profile["max_length"],
            completion_only_loss=True,
            seed=train["seed"],
            report_to="none",
            push_to_hub=bool(repo_id),
            hub_model_id=repo_id,
            hub_token=token,
            hub_strategy="checkpoint",
            hub_private_repo=True,
        ),
    )

    checkpoint = resume_point(checkpoints_dir, run_dir / "hub", repo_id, token) if args.resume else None
    trainer.train(resume_from_checkpoint=str(checkpoint) if checkpoint else None)

    final = run_dir / "final"
    trainer.save_model(str(final))
    tokenizer.save_pretrained(str(final))
    (final / "notitia_run.json").write_text(json.dumps(
        {"name": run_name, "base": base, "config": args.config, "tasks": cfg["run"]["tasks"], "data": data,
         "steps": trainer.state.global_step, "commit": commit(), "finished": time.strftime("%Y-%m-%d %H:%M"),
         "losses": [[log["step"], log["loss"]] for log in trainer.state.log_history if "loss" in log]},
        indent=2), encoding="utf-8")
    if repo_id:
        trainer.push_to_hub(commit_message=f"Adapter after step {trainer.state.global_step}")
    print(f"\nModule LoRA enregistré dans {final.relative_to(ROOT)}"
          + (f" et envoyé sur https://huggingface.co/{repo_id}" if repo_id else ""))
