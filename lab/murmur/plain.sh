#!/bin/bash
# Every model plain: one phrase in, text out, the same phrases, nothing around it.
# usage: plain.sh SET OUT.jsonl
. lab/murmur/env.sh; export COOLDOWN=5; M=../models
FW="clips fw $M/fw-turbo cuda float16 1 -"
MU="clips murmur $M/acft-turbo cuda float16 1 margin=1,fill=0"
NA="clips nano $M/nano cuda bfloat16 1 -"
UL="clips ultra $M/parakeet-ultra cuda bfloat16 1 -"
KI="clips kirinki $M/kirinki cpu int8 1 -"
for c in "$FW" "$MU" "$UL" "$NA" "$KI" "$UL" "$MU" "$FW"; do
  ../venv-oa/Scripts/python.exe lab/murmur/run_all.py ../speech/$1.pkl $2 1 "$c" 2>&1 | tail -1 | sed -E 's#\.\./models/##; s/ total.*WER/ WER/'
done
