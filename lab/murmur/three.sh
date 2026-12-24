#!/bin/bash
# Cohere Nano, Parakeet Ultra and Kirinki against faster-whisper and Murmur, one at a time.
. lab/murmur/env.sh; export COOLDOWN=8; R=lab/results/three.jsonl; S=../speech; M=../models
one() { ../venv-oa/Scripts/python.exe lab/murmur/run_all.py $S/$1.pkl $R 1 "$2" 2>&1 | tail -1 | cut -c1-420; }
FW="clips fw $M/fw-turbo cuda float16 1 -"
MU="clips murmur $M/acft-turbo cuda float16 1 margin=1,fill=0,window=5,step=1.5"
NA="clips nano $M/nano cuda bfloat16 1 -"
UL="clips ultra $M/parakeet-ultra cuda ${ULTRA:-float16} 1 -"
KI="clips kirinki $M/kirinki cpu int8 1 -"
KC="clips kirinki $M/kirinki cpu int8 1 clean=1"
echo "== phrases of the busy-computer test"
for c in "$FW" "$NA" "$MU" "$UL" "$FW" "$KI" "$KC" "$NA" "$UL" "$MU" "$FW"; do one tuning "$c"; done
echo "== the set with 102 names"
for c in "$FW" "$NA" "$UL" "$KI" "$MU"; do one final3 "$c"; done
