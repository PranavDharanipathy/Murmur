"""Pack the synthetic names test. usage: prep_names.py NAMES_DIR OUT_DIR"""
import json
import os
import pickle
import sys

from faster_whisper import decode_audio

src, out = sys.argv[1:3]
with open(os.path.join(src, "index.json"), encoding="utf-8") as f:
    rows = json.load(f)
for name in ("tuning", "final"):
    items = []
    for r in rows:
        if r["set"] == name:
            audio = decode_audio(os.path.join(src, r["file"]))
            items.append(
                dict(
                    id=r["file"],
                    audio=audio,
                    ref=r["text"],
                    phrases=[(0, len(audio))],
                    name=r["name"],
                    kind=r["kind"],
                )
            )
    with open(os.path.join(out, f"names-{name}.pkl"), "wb") as f:
        pickle.dump(items, f)
    print(name, len(items), "sentences")
