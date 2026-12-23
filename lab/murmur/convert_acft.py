"""Convert the ACFT turbo weights to CTranslate2. usage: convert_acft.py HF_DIR OUT_DIR FW_DIR

The ACFT repository has no tokenizer.json, so it is taken from the stock turbo model, after
checking that both use the same vocabulary.
"""
import json
import os
import shutil
import sys

from ctranslate2.converters import TransformersConverter

src, out, stock = sys.argv[1:4]
TransformersConverter(src, copy_files=["preprocessor_config.json"]).convert(
    out, quantization="float16"
)
a, b = (
    json.load(open(os.path.join(d, "vocabulary.json"), encoding="utf-8"))
    for d in (out, stock)
)
print("same vocabulary:", a == b, len(a), len(b))
if a != b:
    print(
        "differences:", [(i, x, y) for i, (x, y) in enumerate(zip(a, b)) if x != y][:5]
    )
own = os.path.join(src, "tokenizer.json")  # a retrained model may have changed words
shutil.copy(own if os.path.exists(own) else os.path.join(stock, "tokenizer.json"), out)
