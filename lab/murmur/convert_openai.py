"""Turn the ACFT turbo weights into an openai-whisper checkpoint.

usage: convert_openai.py HF_DIR OUT.pt   (openai environment)
"""
import json
import os
import sys

import torch

from safetensors.torch import load_file
from whisper.model import ModelDimensions, Whisper

RENAME = [
    ("model.", ""),
    ("layers", "blocks"),
    ("fc1", "mlp.0"),
    ("fc2", "mlp.2"),
    ("final_layer_norm", "mlp_ln"),
    ("encoder_attn_layer_norm", "cross_attn_ln"),
    ("self_attn_layer_norm", "attn_ln"),
    ("encoder_attn", "cross_attn"),
    ("self_attn", "attn"),
    ("q_proj", "query"),
    ("k_proj", "key"),
    ("v_proj", "value"),
    ("out_proj", "out"),
    ("decoder.embed_tokens", "decoder.token_embedding"),
    ("embed_positions.weight", "positional_embedding"),
    ("decoder.layer_norm", "decoder.ln"),
    ("encoder.layer_norm", "encoder.ln_post"),
]


def openai_name(key):
    for a, b in RENAME:
        key = key.replace(a, b)
    return key


def main():
    src, out = sys.argv[1:3]
    with open(os.path.join(src, "config.json"), encoding="utf-8") as f:
        c = json.load(f)
    state = {}
    for key, value in load_file(os.path.join(src, "model.safetensors")).items():
        if not key.startswith("proj_out"):  # tied to the token embedding
            state[openai_name(key)] = value
    dims = ModelDimensions(
        n_mels=c["num_mel_bins"],
        n_audio_ctx=c["max_source_positions"],
        n_audio_state=c["d_model"],
        n_audio_head=c["encoder_attention_heads"],
        n_audio_layer=c["encoder_layers"],
        n_vocab=c["vocab_size"],
        n_text_ctx=c["max_target_positions"],
        n_text_state=c["d_model"],
        n_text_head=c["decoder_attention_heads"],
        n_text_layer=c["decoder_layers"],
    )
    Whisper(dims).load_state_dict(state, strict=True)  # every weight must match
    torch.save(dict(dims=dims.__dict__, model_state_dict=state), out)
    print("converted", len(state), "tensors, all names matched")


if __name__ == "__main__":
    main()
