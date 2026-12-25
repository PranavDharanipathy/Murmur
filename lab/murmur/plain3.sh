#!/bin/bash
# Murmur with split long phrases and a names list, plain, against faster-whisper.
# Each run is repeated in the opposite order, so a warm or busy laptop hurts both alike.
# usage: plain3.sh OUTDIR
. lab/murmur/env.sh; export COOLDOWN=5; M=../models; S=../speech
run() { ../venv-oa/Scripts/python.exe lab/murmur/run_all.py $S/$1.pkl $OUT/plain3-$1.jsonl 1 "${@:2}" 2>&1; }
OUT=$1
FW="clips fw $M/fw-turbo cuda float16 1"
NEW="clips murmur-nano $M/nano cuda bfloat16 1"
LIST="list=1,said=1"  # expected names with pronunciations; faster-whisper takes the names only
run names-tuning "$NEW $LIST"
for set in other unscripted; do
  run $set "$FW -" "$NEW -" "$NEW -" "$FW -"
done
for set in names-final other; do
  run $set "$FW names=1" "$NEW $LIST" "$NEW $LIST" "$FW names=1"
done
