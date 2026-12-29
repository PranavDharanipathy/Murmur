# Working on Murmur

This page is for changing the code. If you want to **use** Murmur, or were asked to set it up for someone, read
[docs/install.md](docs/install.md) instead.

Murmur is a speech-to-text program that runs on the user's own computer: a Rust engine with its own kernels for
NVIDIA cards. It is tested on Windows 11. If you are new here, start with [CONTRIBUTING.md](CONTRIBUTING.md),
which also has the rules for measurements.

## Where things are

| folder | contents |
|---|---|
| `crates/murmur` | the program that people install |
| `crates/nano` | the engine: `gpu.rs` (the driver), `kernels.cu`, `model.rs`, `engine.rs`, `draft.rs` and `forecast.rs` (drafts), `voice.rs` (is it speech?), `tokenizer.rs` |
| `crates/live` | microphone, pauses, the text on the screen, and replays of recorded sound |
| `crates/words` | names, numbers, spelling, and counting wrong words |
| `crates/bench` | the comparison with other engines |
| `crates/check`, `crates/privacy` | the checks that the maintainer runs before a commit |
| `lab` | the lab report, results (old ones in `lab/archive`), word lists, and `baseline.py`, which runs faster-whisper for comparisons |
| `lab/check_yourself.py` | times Murmur from outside on public recordings, optionally next to faster-whisper |
| `lab/watch_connections.py` | runs a program and looks for its network connections |
| `lab/recount.py` | checks the tables and some sentences on the pages against the raw data. It also makes the list for the search of the website. After a change to the data, the website or the guides in `docs`, run `python lab/recount.py --write` |
| `lab/website-tests` | tests of the website in real browsers and with screen readers. `.github/workflows/website.yml` runs them on GitHub's machines |
| `legacy/faster-whisper` | the Python library that Murmur began from and is compared with; nothing in Murmur is built from it |
| `docs` | how to install and use Murmur, and [how to bring it to other hardware](docs/porting.md) |
| `docs/index.html`, `docs/style.css`, `docs/site` | the website. **Read [docs/website.md](docs/website.md) before changing it:** the owner's list of what it must have |

## Checks that run anywhere

They only need Rust: no card, no model, no other folder. CI runs the same commands on Windows and Linux.

    cargo fmt --all --check
    cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
    cargo test --workspace --locked

Tests that need the card or the model are shown as `ignored`, with the reason. So a green run says nothing about
the engine itself. If those tests did not run, say so when you describe your change.

## Tests of the engine

They need an NVIDIA card, the model and NVIDIA's kernel compiler. `murmur setup` downloads the last two. Then
set the folders, in PowerShell:

    $env:MURMUR_MODEL = "$env:LOCALAPPDATA\Murmur\model"
    $env:MURMUR_NVRTC = "$env:LOCALAPPDATA\Murmur\compiler"
    cargo test -p nano --locked -- --include-ignored --show-output

After a change to the kernels or the engine, this must pass. A line starting with `skipped:` names a part that
was left out. Only the part with spoken answers may be left out; `crates/nano/tests/replies.ps1` creates them.

## The maintainer's program: check

`crates/check` does all of this and more in one run, and remembers which checks have already passed. It only
works on Windows, and some of its checks need folders next to the repository that a fresh clone does not have:
`../models/nano`, `../speech/replies`, `../venv-fw` (Python with faster-whisper, black and flake8) and
`../venv-oa`. Without them it says NOT READY. In that case use the plain cargo commands above. If you do have
the folders, use `check` instead of running cargo fmt, clippy or test by hand, and do not write shell or
PowerShell scripts for checks: starting a process is slow on Windows, and the program does the walking,
hashing, comparing and copying itself.

Build it once, and again when it says that it is outdated. The same applies to the search for personal
information. Without that program, `ready` says NOT READY:

    cargo build --release --offline -p check
    cargo build --release --offline -p privacy

| when | command |
|---|---|
| while you work | `target/release/check` |
| to run only some checks | `target/release/check words/` (any part of a name; `--list` shows the names) |
| before a commit, including the tests on the graphics card and the examples | `target/release/check prove` |
| **before every commit and push** | `git add`, then `target/release/check ready` |
| to see whether a commit has passed everything | `target/release/check pushed [REV]` |
| after changes to crates/check, checks.txt or the files that tests read, and from time to time | `target/release/check scratch` |
| if you doubt the remembered results: runs 10 of them again, chosen at random | `target/release/check audit 10` |

- `ready` checks exactly what is staged. If you commit without changing the index, the commit has the tree that
  was checked, and nothing has to run again. With `--message FILE` it also searches the commit message for
  personal information.
- Only exit code 0 and the word READY mean that everything passed. A failure, a skipped or waiting test, a file
  that changed in the meantime or a missing program all mean NOT READY.
- NOT ALL RUN, NOT RUN and NOT CHECKED mean that something was not tested. Mention it when you report your
  results.
- While a benchmark (a release bench.exe) is running, only two threads are used, and tests that need the card do
  not run, so they do not count as passed. `--wait` waits until the benchmark has ended. `--no-card` always
  leaves these tests out.
- A PROOF WAS WRONG means that a test depends on chance, or on a file that `check` does not know about. Find
  out which before you rely on any other result.

The comments at the start of crates/check/src/main.rs and plan.rs explain how it works. Its results are kept in
.murmur/proofs in the home folder, for all copies of the project together. So are the clean copies that `ready`
and `scratch` work in, with their builds. You can delete that folder at any time; everything is then checked
again.

## Rules for code and tests

- If you need a script, write it as a subcommand of an existing Rust program or as a small crate. Existing
  scripts that only need Windows or Python stay as they are.
- A test that reads a file outside its crate, or needs the model or the card, gets a line in checks.txt.
  `check scratch` fails if the line is missing.
- Mark a test that needs the model or the card with `#[ignore = "needs ..."]`. It must fail if it is run without
  them. If only a part of a test cannot run, print `skipped: reason` at the start of a line. A test must never
  pass silently without having tested anything.
- Do not sleep to wait for something. Use a clock that the test controls, or wait for the event.
- Only one test program at a time may use the card. checks.txt says which ones do.
- Everything must also compile on Linux, although the engine has never run there. Code that only works on
  Windows goes behind `#[cfg(windows)]`, with a small replacement next to it.
- Only `crates/nano/src/gpu.rs` may call the graphics driver.
- Ask in an issue before you add a dependency. There is one now, `serde_json`.
- Never start the microphone in a test.
- Never put recordings of people, their words or personal data into the repository. The only exception is a free
  recording with its source and licence: see [CONTRIBUTING.md](CONTRIBUTING.md#what-must-stay-out-of-the-repository).

## Licences

The code is under the MIT License. The model is under Apache 2.0 (Cohere's part) and CC BY-SA 4.0 (Murmur's
changes). NVIDIA's kernel compiler is under NVIDIA's own terms; it is downloaded from NVIDIA's package and is
never part of Murmur's files. [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) has the full list.
