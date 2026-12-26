# Working on Murmur

## Run the program, not shell scripts

All checking is one Rust program. Start the .exe itself, from anywhere in the repository. Do not
write shell or PowerShell scripts for checks, do not run cargo fmt, clippy or test by hand to
prove something, and do not make clean copies by hand: a process start is slow here, and the
program does the walking, hashing, comparing and copying itself.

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

New work for a script goes into a Rust program, as a subcommand of one that exists or as a small
crate. Existing scripts that only need Windows or Python stay as they are.

## Tests

- A test that reads a file outside its crate, or needs the model or the card, gets a line in
  checks.txt. `check scratch` fails if it is missing.
- A test that cannot run says `skipped: why` at the start of a line. It must never just pass.
- No sleeping to wait for something: use a clock that the test moves, or wait for the event.
- One test program at a time uses the card; checks.txt says which do.

How the proofs work: the comments at the start of crates/check/src/main.rs and plan.rs.

Proofs are kept in .murmur/proofs in the home folder, for all copies of the project together,
and so are the clean copies that `ready` and `scratch` work in, with what is built there.
Deleting that folder is safe: everything is then checked again.
