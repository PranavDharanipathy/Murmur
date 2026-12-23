#!/bin/bash
# Final comparisons, one run at a time with a cool-down before each. Run from the repo root.
. lab/murmur/env.sh; export CUDA_CACHE_MAXSIZE=4294967296 COOLDOWN=20
F=../models/fw-turbo; A=../models/acft-turbo; K=../models/parakeet-gpu; K32=../models/parakeet-fp32
C=../models/parakeet/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8; R=lab/results
run() { ../venv-oa/Scripts/python.exe lab/murmur/run_all.py "$@"; }
echo "== phrases, final speakers"
run ../speech/final.pkl $R/head-to-head.jsonl 3 \
  "clips murmur $A cuda float16 1 margin=1,fill=0" "clips fw $F cuda float16 1 -" \
  "clips parakeet $K cuda float32 1 -" "clips parakeet $K32 cuda float32 1 -" \
  "clips murmur $A cuda float16 5 margin=1,fill=0,eager=5,context=0" "clips parakeet $C cpu int8 1 -" \
  "clips murmur $A cuda float16 1 margin=1,fill=0"
echo "== names, final"
for s in names-final final; do echo "-- $s"
  run ../speech/$s.pkl $R/names.jsonl 1 "clips fw $F cuda float16 5 -" "clips fw $F cuda float16 5 names=1" \
    "clips murmur $A cuda float16 5 margin=1,fill=0" "clips murmur $A cuda float16 5 margin=1,fill=0,names=1" \
    "clips parakeet $K cuda float32 1 -"
done
echo "== CPU, whole recordings, tuning speakers"
L=()
for m in tiny small; do
  L+=("file openai $m cpu float32 5 -" "file fw $m cpu float32 5 -" "file fw $m cpu int8 5 -" "file fw-batched $m cpu int8 5 -")
done
run ../speech/tuning.pkl $R/baseline-cpu.jsonl 1 "${L[@]}"
echo "== all finished"
