"""Add ACFT's encoder change to another turbo model: BASE + share x (ACFT - stock turbo).

Only encoder weights change. This is not the averaging that failed before: the other
model's own training stays, and only what ACFT learned about short windows is added.

usage: graft.py BASE_HF_DIR ACFT_HF_DIR STOCK_OPENAI.pt SHARE OUT_CT2_DIR STOCK_CT2_DIR
"""
import os
import shutil
import sys
import tempfile

import torch

from convert_openai import openai_name
from ctranslate2.converters import TransformersConverter
from safetensors.torch import load_file, save_file

base_dir, acft_dir, stock, share, out, ct2 = sys.argv[1:7]
share = float(share)
stock = torch.load(stock, map_location="cpu", weights_only=True)["model_state_dict"]
acft = {  # by openai-whisper's names, because the two models prefix theirs differently
    openai_name(k): v
    for k, v in load_file(os.path.join(acft_dir, "model.safetensors")).items()
}
mixed, moved = {}, 0
for key, value in load_file(os.path.join(base_dir, "model.safetensors")).items():
    name = openai_name(key)
    if name.startswith("encoder."):
        change = acft[name].float() - stock[name].float()
        assert change.shape == value.shape, key
        value = value.float() + share * change
        moved += 1
    mixed[key] = value.half().contiguous()
with tempfile.TemporaryDirectory(dir=os.path.dirname(os.path.abspath(out))) as tmp:
    for name in os.listdir(base_dir):
        path = os.path.join(base_dir, name)
        if os.path.isfile(path) and not name.endswith(".safetensors"):
            shutil.copy(path, tmp)
    save_file(mixed, os.path.join(tmp, "model.safetensors"), metadata={"format": "pt"})
    TransformersConverter(tmp, copy_files=["preprocessor_config.json"]).convert(
        out, quantization="float16", force=True
    )
own = os.path.join(base_dir, "tokenizer.json")  # the base model's words, if it has them
shutil.copy(own if os.path.exists(own) else os.path.join(ct2, "tokenizer.json"), out)
assert moved > 400, moved
print(f"{os.path.basename(out)}: {moved} encoder tensors changed, share {share}")
