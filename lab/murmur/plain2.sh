#!/bin/bash
# The rebuilt Murmur, plain, against faster-whisper and the Murmur before it.
# usage: plain2.sh SET OUT.jsonl
. lab/murmur/env.sh; export COOLDOWN=5; M=../models
FW="clips fw $M/fw-turbo cuda float16 1 -"
OLD="clips murmur $M/acft-turbo cuda float16 1 margin=1,fill=0"
NEW="clips murmur-nano $M/nano cuda bfloat16 1 -"
for c in "$FW" "$NEW" "$OLD" "$NEW" "$FW"; do
  ../venv-oa/Scripts/python.exe lab/murmur/run_all.py ../speech/$1.pkl $2 1 "$c" 2>&1 | tail -1 | sed -E 's#\.\./models/##; s/ total.*WER/ WER/'
done
