"""Does Parakeet give the same text on the processor and the GPU?

usage: check_parakeet.py MODEL_DIR WAV cpu|cuda
"""
import glob
import sys
import time
import wave

import numpy as np
import sherpa_onnx


def recognizer(folder, provider, threads):
    def part(name):
        return glob.glob(f"{folder}/{name}*.onnx")[0]

    return sherpa_onnx.OfflineRecognizer.from_transducer(
        encoder=part("encoder"),
        decoder=part("decoder"),
        joiner=part("joiner"),
        tokens=f"{folder}/tokens.txt",
        num_threads=threads,
        provider=provider,
        model_type="nemo_transducer",
    )


def main():
    folder, wav, provider = sys.argv[1:4]
    rec = recognizer(folder, provider, 8)
    with wave.open(wav) as w:
        rate = w.getframerate()
        x = np.frombuffer(w.readframes(w.getnframes()), np.int16)
    x = x.astype(np.float32) / 32768
    for seconds in (3, 3, 5, 5, 3):
        t = time.perf_counter()
        s = rec.create_stream()
        s.accept_waveform(rate, x[: seconds * rate])
        rec.decode_stream(s)
        ms = 1e3 * (time.perf_counter() - t)
        print(f"{provider:4s} {seconds} s {ms:8.1f} ms  {s.result.text[:90]!r}")


if __name__ == "__main__":
    main()
