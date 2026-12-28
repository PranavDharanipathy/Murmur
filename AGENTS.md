# Working on Murmur

If you want to **use** Murmur, or were asked to set it up for somebody, read
[docs/install.md](docs/install.md) instead: this page is only for changing the code.

Murmur is speech to text on the computer itself: a Rust engine with its own kernels for NVIDIA
cards. It is tested on Windows 11. Contributors begin with [CONTRIBUTING.md](CONTRIBUTING.md),
which also holds the rules for measurements.

## Where things are

| folder | what is in it |
|---|---|
| `crates/murmur` | the program that people install |
| `crates/nano` | the engine: `gpu.rs` (the driver), `kernels.cu`, `model.rs`, `engine.rs`, `draft.rs` and `forecast.rs` (drafts), `voice.rs` (is it speech?), `tokenizer.rs` |
| `crates/live` | microphone, pauses, the text on the screen, and replays of recorded sound |
| `crates/words` | names, numbers, spelling, and counting wrong words |
| `crates/bench` | the comparison with other engines |
| `crates/check`, `crates/privacy` | the maintainer's checks before a commit |
| `lab` | the lab report, results (old ones in `lab/archive`), word lists, and `baseline.py`, which runs faster-whisper for comparisons |
| `lab/check_yourself.py` | times Murmur from outside on public recordings, optionally next to faster-whisper |
| `lab/recount.py` | checks the numbers on the pages against the raw data. After a change to the data, run `python lab/recount.py --write` |
| `legacy/faster-whisper` | the Python library that Murmur began from and is compared with; nothing in Murmur is built from it |
| `docs` | how to install and use Murmur, and [how to bring it to other hardware](docs/porting.md) |

## Checks that run anywhere

They need Rust and nothing else: no card, no model, no other folder. CI runs the same on Windows
and Linux.

    cargo fmt --all --check
    cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
    cargo test --workspace --locked

Tests that need the card or the model show as `ignored`, with the reason. So a green run proves
nothing about the engine itself: say in your change that they did not run.

## Tests of the engine

They need an NVIDIA card, the model and NVIDIA's kernel compiler. `murmur setup` gets the last two.
Then set the folders, here for PowerShell:

    $env:MURMUR_MODEL = "$env:LOCALAPPDATA\Murmur\model"
    $env:MURMUR_NVRTC = "$env:LOCALAPPDATA\Murmur\compiler"
    cargo test -p nano --locked -- --include-ignored --show-output

After a change to the kernels or the engine, this must pass. A line `skipped: why` names a part that
was left out: only the spoken replies may be, which `crates/nano/tests/replies.ps1` makes.

## The maintainer's program: check

`crates/check` does all of that and more in one run, and remembers what is proved. It works on
Windows only, and some of its checks need folders beside the repository that a fresh clone does not
have: `../models/nano`, `../speech/replies`, `../venv-fw` (Python with faster-whisper, black and
flake8) and `../venv-oa`. Without them it says NOT READY, and the plain cargo commands above are the
way. With them, do not run cargo fmt, clippy or test by hand to prove something, and do not write
shell or PowerShell scripts for checks: a process start is slow on Windows, and the program does the
walking, hashing, comparing and copying itself.

Build it once, and again when it says that it is outdated. The same goes for the search for
personal information, without which `ready` says NOT READY:

    cargo build --release --offline -p check
    cargo build --release --offline -p privacy

| when | what |
|---|---|
| while you work | `target/release/check` |
| only some checks | `target/release/check words/` (any part of a name; `--list` shows the names) |
| before a commit: also the graphics card and the examples | `target/release/check prove` |
| **before every commit and push** | `git add`, then `target/release/check ready` |
| is a commit proved? | `target/release/check pushed [REV]` |
| after changes to crates/check, checks.txt or what tests read, and now and then | `target/release/check scratch` |
| doubt | `target/release/check audit 10` |

- `ready` proves exactly what is staged. Commit without changing the index, and the commit has
  the proved tree. Nothing has to be run again after that. `--message FILE` also has the commit
  message searched for personal information.
- Only exit code 0 and the word READY mean ready. A failure, a skipped or waiting test, a file
  that changed meanwhile or a program that is not there all mean NOT READY.
- NOT ALL RUN, NOT RUN and NOT CHECKED mean what they say: nothing was proved there. Tell it.
- While a benchmark (a release bench.exe) runs, only two threads are used and no test that needs
  the card. `--wait` waits for the card, `--no-card` leaves it alone. Either way those tests
  are not proved.
- A PROOF WAS WRONG: a test depends on chance, or on a file that its key does not have. Find out
  which before you trust anything else.

How the proofs work: the comments at the start of crates/check/src/main.rs and plan.rs. Proofs are
kept in .murmur/proofs in the home folder, for all copies of the project together, and so are the
clean copies that `ready` and `scratch` work in, with what is built there. Deleting that folder is
safe: everything is then checked again.

## Rules for code and tests

- New work for a script goes into a Rust program, as a subcommand of one that exists or as a small
  crate. Existing scripts that only need Windows or Python stay as they are.
- A test that reads a file outside its crate, or needs the model or the card, gets a line in
  checks.txt. `check scratch` fails if it is missing.
- A test that needs the model or the card is marked `#[ignore = "needs ..."]`, and fails if it is
  run without them. If only a part cannot run, the test says `skipped: why` at the start of a line.
  It must never just pass.
- No sleeping to wait for something: use a clock that the test moves, or wait for the event.
- One test program at a time uses the card; checks.txt says which do.
- Everything must also compile on Linux, where nothing of the engine has run yet. What only Windows
  has stands behind `#[cfg(windows)]`, with a small replacement beside it.
- No call to the graphics driver outside `crates/nano/src/gpu.rs`.
- No new crates without asking first in an issue. There is one now, `serde_json`.
- Never start the microphone in a test. Never put recordings of people, their words or personal
  data into the repository.

## Licences

Code: MIT. The model: Apache 2.0 (Cohere) and CC BY-SA 4.0 (Murmur's changes). NVIDIA's kernel
compiler: NVIDIA's own terms; it is downloaded from NVIDIA's package and never part of Murmur's
files. All of it: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
