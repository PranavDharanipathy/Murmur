# Contributing to Murmur

Thank you for being here. You do not need a graphics card, and you do not need to know how speech
recognition works: a clearer sentence in the documentation, a report from a card we never saw, or a
fix in the word rules all help.

- **A question?** Ask in the [discussions](https://github.com/PranavDharanipathy/Murmur/discussions).
- **Something does not work, or you tried Murmur on your card?** Open an
  [issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose); there is a form for each.
- **Looking for something to do?** Issues with the label `good first issue` are small and explained.
  [ROADMAP.md](ROADMAP.md) has the big ones.
- **A bigger change?** Please write an issue first, so that no work of yours is lost.

## Set up, in about five minutes

You need [git](https://git-scm.com) and [Rust](https://rustup.rs). On Windows, Rust also asks for
Microsoft's C++ build tools. rustup gets the right version of Rust by itself.

    git clone https://github.com/PranavDharanipathy/Murmur
    cd Murmur
    cargo test --workspace --locked

That works on Windows without a card and without the model. CI does the same on Linux.

## The checks

These three must pass, and CI runs them for your pull request on Windows and Linux (the second one
also without `--all-features`). The first pull
request of a new contributor waits until the maintainer lets the checks start.

    cargo fmt --all --check
    cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
    cargo test --workspace --locked

| tests | what they need |
|---|---|
| `words` | nothing: names, numbers, spelling, counting wrong words |
| `live` | nothing: pauses, first texts, the screen, with invented sound and a clock that the test moves |
| `murmur`, `bench`, `privacy`, `check` | nothing; `check` is tested on Windows only |
| `nano`, the tests inside the library | nothing: drafts, voice detector, weights |
| `nano`, `tests/tokenizer.rs` | the model's folder; one part of it needs nothing |
| `nano`, `tests/engine.rs` and `tests/honest.rs` | an NVIDIA card, the model and NVIDIA's compiler |

Cargo counts a test that says `skipped: why` as passed. So without a card the engine itself was
**not** tested, and that is fine: say so in the pull request, and the maintainer runs those tests.

You will see `crates/check` in [AGENTS.md](AGENTS.md). It is the maintainer's program and needs
folders that you do not have. You never need it.

## Proving a change on a card

Install Murmur and let `murmur setup` get the model and the compiler. Then, in PowerShell:

    $env:MURMUR_MODEL = "$env:LOCALAPPDATA\Murmur\model"
    $env:MURMUR_NVRTC = "$env:LOCALAPPDATA\Murmur\compiler"
    cargo test -p nano --locked -- --show-output

`engine.rs` checks, among other things, that drafts change nothing: a phrase has the text that the
model writes piece by piece. `honest.rs` checks that no words are made up for noise and silence, and that no "yes"
becomes a "no". Its last part needs spoken answers, which
`powershell -File crates/nano/tests/replies.ps1 FOLDER` makes with the voices of Windows;
`MURMUR_REPLIES` then names the folder. If the first run takes a minute, it compiles the kernels.

If the change is about speed, or could cost some, also measure it:

    cargo build --release --locked -p bench
    target/release/bench run mine --sets FOLDER --out FILE --whisper WHISPER_TOKENIZER --engine "murmur=clips murmur-rust MODEL_FOLDER cuda bfloat16 1 -"

- `FOLDER/mine` is a set of recordings: `audio.bin` with all samples one after another (32-bit
  floats, 16 kHz, one channel), and `set.json`:

      {"set": "mine", "recordings": [{"id": "a", "start": 0, "samples": 640000,
        "text": "what was said", "phrases": [[0, 80000], [96000, 176000]]}]}

  `start` counts samples in `audio.bin`, and the places of the phrases count from there.
- `WHISPER_TOKENIZER` is the `tokenizer.json` of a Whisper model. It only decides which names count
  as rare.
- `MODEL_FOLDER` is the folder in `$env:MURMUR_MODEL`. Its path has a space in it if your user name
  has one, and `bench` may not understand that. A second name for the folder helps, and is not a
  copy: `New-Item -ItemType Junction -Path target/model -Target $env:MURMUR_MODEL`. Then write
  `target/model`.
- Run it before and after your change, on the same computer, each time with its own build. Take
  turns, more than once: a card slows down when it gets warm.
- The results hold what was said, so the program refuses to write them into the repository.

## Measurements

Murmur says how fast and how right it is, and people should be able to trust that. So:

1. **Measure both sides alike**: the same recordings, computer, settings, power plan and priority,
   in turns, and warmed up. What helps one engine must be open to the other.
2. **Give the typical and the slowest**, not only an average. A phrase that hangs is what people
   notice.
3. **Accuracy may not fall for speed.** Give the wrong words before and after, and not only as a
   percentage. If texts change at all, say which kind of words.
4. **Do not tune on the final sets.** Choose settings on some recordings and report on others that
   you did not look at. If you looked, say so.
5. **Tell failures too**: what did not work, single bad runs, what was not tested. A change that
   brought nothing is worth a line, so that nobody tries it again.
6. **Name the computer**: card, driver, processor, Windows version, and whether it was plugged in.

[lab/REPORT.md](lab/REPORT.md) shows how this looks.

## Never in the repository

- Recordings of people or transcripts of private talk, yours or anybody else's, also not in an
  issue. If a test needs speech, use a free recording and name its source and licence, or a
  computer's voice.
- Personal data, and folder paths with your user name.
- Keys and passwords.

## Pull requests

- **One topic per pull request.** Two small ones are read sooner than one big one.
- Say what changes, why, and how you know that it works. The form asks for it.
- Add a test if something can be tested. A test that cannot run must say `skipped: why`.
- New crates only after asking: there is one now, and few of them keep Murmur small and quick to
  build.
- Write plainly. Comments say why, not what.
- If a tool wrote part of it for you, that is fine, but you have read it, understand it and stand
  behind it.

The maintainer reads every pull request and has the last word; [GOVERNANCE.md](GOVERNANCE.md) says
how that works. An answer can take some days. If a week goes by, a friendly reminder is welcome.

## Licence

Murmur is under the [MIT License](LICENSE). By opening a pull request you agree that your
contribution is under it too, and that you have the right to give it. You keep your copyright.

Everybody here follows the [code of conduct](CODE_OF_CONDUCT.md).
