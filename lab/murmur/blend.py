"""Blend the ACFT weights with stock turbo by averaging them, then convert for CTranslate2.

usage: blend.py ACFT_HF_DIR STOCK_OPENAI.pt SHARE OUT_CT2_DIR STOCK_CT2_DIR
SHARE is the part taken from ACFT, 0 to 1. A blend costs no extra time when it runs.
"""
import os
import shutil
import sys
import tempfile

import torch

from convert_openai import openai_name
from ctranslate2.converters import TransformersConverter
from safetensors.torch import load_file, save_file

src, stock, share, out, ct2 = sys.argv[1:6]
share = float(share)
stock = torch.load(stock, map_location="cpu", weights_only=True)["model_state_dict"]
blend, used = {}, 0
for key, a in load_file(os.path.join(src, "model.safetensors")).items():
    b = stock[openai_name(key)] if not key.startswith("proj_out") else None
    if b is None:
        blend[key] = a
        continue
    assert a.shape == b.shape, key
    mixed = share * a.float() + (1 - share) * b.float()
    blend[key] = mixed.half().contiguous()
    used += 1
with tempfile.TemporaryDirectory(dir=os.path.dirname(os.path.abspath(out))) as tmp:
    for name in os.listdir(src):
        path = os.path.join(src, name)
        if os.path.isfile(path) and not name.endswith(".safetensors"):
            shutil.copy(path, tmp)
    save_file(blend, os.path.join(tmp, "model.safetensors"), metadata={"format": "pt"})
    TransformersConverter(tmp, copy_files=["preprocessor_config.json"]).convert(
        out, quantization="float16", force=True
    )
shutil.copy(os.path.join(ct2, "tokenizer.json"), out)
print(f"{out}: {used} tensors blended, {share:.0%} ACFT")
