#!/bin/sh
# Runs the checks whose inputs changed. The work is in crates/check; it is built only when it changed.
cd "$(dirname "$0")" || exit 2
exe=target/release/check.exe
if [ ! -f $exe ] || [ crates/check/src/main.rs -nt $exe ]; then
  cargo build --offline --release -q -p check || exit 2
fi
exec ./$exe "$@"