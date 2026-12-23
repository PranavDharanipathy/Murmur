#!/bin/bash
# Baseline on the GPU, one run at a time. Run from the repo root.
S=$(cd ../venv-fw/Lib/site-packages/nvidia && pwd); export PATH="$S/cublas/bin:$S/cudnn/bin:$PATH" PYTHONUTF8=1
M=../models; C=()
for m in tiny small; do
  C+=("file openai $m cuda float16 5 0" "file fw $m cuda float16 5 0" "file fw $m cuda int8_float16 5 0" "file fw-batched $m cuda float16 5 0")
done
C+=("file openai large-v3-turbo cuda float16 5 0" "file openai large-v3-turbo cuda float16 1 0"
    "file fw $M/fw-turbo cuda float16 5 0" "file fw $M/fw-turbo cuda int8_float16 5 0" "file fw $M/fw-turbo cuda float16 1 0"
    "file fw-batched $M/fw-turbo cuda float16 5 0" "file fw-batched $M/fw-turbo cuda int8_float16 5 0")
../venv-oa/Scripts/python.exe lab/murmur/run_all.py ../speech/final.pkl lab/results/baseline-gpu.jsonl 3 "${C[@]}"
