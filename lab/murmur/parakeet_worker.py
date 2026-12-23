"""Parakeet in its own process, so its CUDA files cannot clash with CTranslate2's.

Reads a 4-byte sample count and float32 samples on stdin, answers with a 4-byte length and
UTF-8 text on stdout. usage: parakeet_worker.py MODEL_DIR THREADS
"""
import struct
import sys

import numpy as np

from check_parakeet import recognizer

out, sys.stdout = sys.stdout.buffer, sys.stderr
rec = recognizer(sys.argv[1], "cuda", int(sys.argv[2]))


def run(x):
    s = rec.create_stream()
    s.accept_waveform(16000, np.pad(x, (0, -len(x) % 16000)))
    rec.decode_stream(s)
    return s.result.text


for seconds in range(1, 18):  # tune the GPU library for every clip length first
    run(np.zeros(seconds * 16000, np.float32))
out.write(b"ready")
out.flush()
while len(head := sys.stdin.buffer.read(4)) == 4:
    count = struct.unpack("<i", head)[0]
    text = run(np.frombuffer(sys.stdin.buffer.read(4 * count), np.float32)).encode()
    out.write(struct.pack("<i", len(text)) + text)
    out.flush()
