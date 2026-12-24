"""Cohere Nano in its own process, so its Python work cannot hold up Murmur's drafts.

Reads a 4-byte sample count and float32 samples on stdin; answers with a 4-byte length, the
milliseconds spent as a float32, and UTF-8 text. usage: nano_worker.py MODEL_DIR
"""
import os
import struct
import sys
import time

import numpy as np

out = os.fdopen(os.dup(sys.stdout.fileno()), "wb")  # libraries may print to stdout
os.dup2(sys.stderr.fileno(), sys.stdout.fileno())

from others import nano  # noqa: E402

run = nano(sys.argv[1], "cuda", "bfloat16", warm=(1, 2, 3, 4, 5, 7, 10, 15))
out.write(b"ready")
out.flush()
while len(head := sys.stdin.buffer.read(4)) == 4:
    count = struct.unpack("<i", head)[0]
    sound = np.frombuffer(sys.stdin.buffer.read(4 * count), np.float32).copy()
    began = time.perf_counter()
    text = run(sound).encode()
    spent = 1e3 * (time.perf_counter() - began)
    out.write(struct.pack("<if", len(text), spent) + text)
    out.flush()
