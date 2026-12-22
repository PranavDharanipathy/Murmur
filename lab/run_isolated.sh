#!/bin/bash
# One process per test, 4 at a time, 60 s limit each. usage: run_isolated.sh LABEL  (from the repo root)
export LABEL=$1; mkdir -p lab/results/iso-$LABEL
one() { n=${1##*::}; timeout -k 2 60 ../venv-fw/Scripts/python.exe -m pytest -q --tb=short "$1" > lab/results/iso-$LABEL/$n.txt 2>&1; rc=$?
  why=$(grep -m1 '^E  ' lab/results/iso-$LABEL/$n.txt | cut -c1-130)
  case $rc in 0) r=PASS;; 124|137) r=HANG;; *) r=FAIL;; esac; echo "$r $n $why"; }
export -f one
../venv-fw/Scripts/python.exe -m pytest tests/ --collect-only -q 2>/dev/null | tr -d '\r' | grep '::' | xargs -P 4 -I{} bash -c 'one {}' | sort | tee lab/results/iso-$LABEL.txt
cut -d' ' -f1 lab/results/iso-$LABEL.txt | uniq -c
