#!/bin/bash
# Run every test in tests/ as 3 parallel parts. usage: run_tests.sh LABEL   (from the repo root)
PY=../venv-fw/Scripts/python.exe
mapfile -t ids < <($PY -m pytest tests/ --collect-only -q 2>/dev/null | tr -d '\r' | grep '::')
echo "collected ${#ids[@]} tests"
for p in 0 1 2; do
  part=(); for i in "${!ids[@]}"; do (( i % 3 == p )) && part+=("${ids[$i]}"); done
  $PY -m pytest -v --tb=short --durations=0 "${part[@]}" > lab/results/pytest-$1-part$p.txt 2>&1 &
done
wait
grep -hE "(PASSED|FAILED|ERROR) +\[" lab/results/pytest-$1-part?.txt
grep -hE "^E  |^=.*(passed|failed)" lab/results/pytest-$1-part?.txt | sort | uniq -c
