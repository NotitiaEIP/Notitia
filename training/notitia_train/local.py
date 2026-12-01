"""A model that runs on this machine: the base alone, or with a trained module on top."""

SENTINEL = "⁣NOTITIA_ANSWER⁣"


def cached_first(load, name, **options):
    """Loads from the disk without asking Hugging Face, and goes online only for what is missing.

    A model already downloaded then loads at once, even where Hugging Face is slow or out of reach.
    """
    try:
        return load(name, local_files_only=True, **options)
    except OSError:
        return load(name, **options)


def render(tokenizer, messages):
    """The prompt as the chat template writes it, and what the template puts after an answer."""
    rendered = tokenizer.apply_chat_template(
        messages + [{"role": "assistant", "content": SENTINEL}],
        tokenize=False,
        # The app drops what a model reasons aloud: training and testing without it is what it will run.
        enable_thinking=False,
    )
    prompt, ending = rendered.split(SENTINEL)
    return prompt, ending.rstrip()


class LocalModel:
    def __init__(self, base, adapter=None, token=None):
        import torch
        from transformers import AutoModelForCausalLM, AutoTokenizer, BitsAndBytesConfig

        cuda = torch.cuda.is_available()
        self.base, self.adapter = base, adapter
        self.tokenizer = cached_first(AutoTokenizer.from_pretrained, base)
        quantization = BitsAndBytesConfig(load_in_4bit=True, bnb_4bit_quant_type="nf4",
                                          bnb_4bit_compute_dtype=torch.bfloat16) if cuda else None
        self.model = cached_first(AutoModelForCausalLM.from_pretrained, base, dtype=torch.bfloat16,
                                  quantization_config=quantization, device_map={"": 0} if cuda else None)
        if adapter:
            from peft import PeftModel
            self.model = cached_first(lambda name, **options: PeftModel.from_pretrained(self.model, name, **options),
                                      adapter, token=token)
        self.model.eval()

    @property
    def on_gpu(self):
        return self.model.device.type != "cpu"

    def complete(self, system, user, max_new_tokens, adapter=True):
        """The model's reply; adapter=False asks the base alone, without loading it a second time."""
        import torch

        prompt, _ = render(self.tokenizer, [{"role": "system", "content": system}, {"role": "user", "content": user}])
        inputs = self.tokenizer(prompt, return_tensors="pt", add_special_tokens=False).to(self.model.device)

        def generate():
            with torch.no_grad():
                output = self.model.generate(**inputs, max_new_tokens=max_new_tokens, do_sample=False,
                                             repetition_penalty=1.05, pad_token_id=self.tokenizer.pad_token_id)
            return self.tokenizer.decode(output[0][inputs["input_ids"].shape[1]:], skip_special_tokens=True).strip()

        if self.adapter and not adapter:
            with self.model.disable_adapter():
                return generate()
        return generate()
