#!/bin/bash
# Names test. usage: names_test.sh tuning|final  (from the repo root)
. lab/murmur/env.sh
F=../models/fw-turbo; A=../models/acft-turbo; K=../models/parakeet/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8
for set in names-$1 $1; do
  echo "== $set"
  ../venv-oa/Scripts/python.exe lab/murmur/run_all.py ../speech/$set.pkl lab/results/names.jsonl 1 \
    "clips fw $F cuda float16 5 -" "clips fw $F cuda float16 5 names=1" \
    "clips murmur $A cuda float16 1 margin=1,fill=0" "clips murmur $A cuda float16 1 margin=1,fill=0,names=1" \
    "clips murmur $A cuda float16 5 margin=1,fill=0,names=1" "clips parakeet $K cpu int8 1 -"
done
