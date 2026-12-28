# Contributing to Murmur

Thank you for your interest in Murmur. You do not need a graphics card to help, and you do not need to know
how speech recognition works. A clearer sentence in the documentation, a report from a card that has not been
tested, or a fix to the word rules are all useful.

- If you have a question, ask in the [discussions](https://github.com/PranavDharanipathy/Murmur/discussions).
- If something does not work, or you have tried Murmur on your card, open an
  [issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose). There is a form for each case.
- If you are looking for something to do, see the issues labelled `good first issue`, or
  [ROADMAP.md](ROADMAP.md) for larger ideas.
- If you want to bring Murmur to another system or graphics card, start with
  [docs/porting.md](docs/porting.md).
- If you plan a larger change, please open an issue first, so we can agree on the direction before you put
  work into it.

Forks are welcome too. You do not need to ask.

## Getting started

You need [git](https://git-scm.com) and [Rust](https://rustup.rs). On Windows, Rust also needs Microsoft's C++
build tools. rustup installs the right version of Rust by itself.

    git clone https://github.com/PranavDharanipathy/Murmur
    cd Murmur
    cargo test --workspace --locked

This works on Windows without a graphics card and without the speech model. It should work on Linux too; CI
checks that.

## Checks

CI runs these three commands for every pull request, on Windows and Linux. They must pass. (CI also runs the
second one without `--all-features`.) If this is your first pull request, the checks wait until I approve
them.

    cargo fmt --all --check
    cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
    cargo test --workspace --locked

| tests | what they need |
|---|---|
| `words` | nothing. They cover names, numbers, spelling and counting word errors |
| `live` | nothing. They cover pauses, first texts and the screen, with generated sound and a simulated clock |
| `murmur`, `bench`, `privacy`, `check` | nothing. `check` is only tested on Windows |
| `nano`, unit tests | nothing. They cover drafts, the voice detector and the weights |
| `nano`, `tests/tokenizer.rs` | the model folder, for most of them |
| `nano`, `tests/engine.rs` and `tests/made_up_words.rs` | an NVIDIA card, the model and NVIDIA's compiler |

Tests that need the model or a card are shown as `ignored`, with the reason. So without a card the engine
itself has **not** been tested. That is fine: say so in the pull request. They have to be run before
a release.

[AGENTS.md](AGENTS.md) has a map of the code. It also describes `crates/check`, a tool for the maintainer that
needs folders you do not have. You can ignore it.

## Testing the engine on a card

Install Murmur and run `murmur setup` to get the model and the compiler. Then, in PowerShell:

    $env:MURMUR_MODEL = "$env:LOCALAPPDATA\Murmur\model"
    $env:MURMUR_NVRTC = "$env:LOCALAPPDATA\Murmur\compiler"
    cargo test -p nano --locked -- --include-ignored --show-output

The first run can take a minute, because it compiles the kernels. `engine.rs` checks, among other things, that
drafts do not change the text: a phrase gets the same text as when the model writes it token by token.
`made_up_words.rs` checks that Murmur does not make up words for noise and silence, and does not turn a "yes"
into a "no". Its last part needs spoken answers. `powershell -File crates/nano/tests/replies.ps1 FOLDER`
creates them with the voices built into Windows; set `MURMUR_REPLIES` to that folder. Without it, that part
prints a line starting with `skipped:`.

If your change is about speed, or could affect it, please measure it as well:

    cargo build --release --locked -p bench
    target/release/bench run mine --sets FOLDER --out FILE --whisper WHISPER_TOKENIZER --engine "murmur=clips murmur-rust MODEL_FOLDER cuda bfloat16 1 -"

- `FOLDER/mine` is a set of recordings. It contains `audio.bin`, with all samples one after another (32-bit
  floats, 16 kHz, mono), and `set.json`:

      {"set": "mine", "recordings": [{"id": "a", "start": 0, "samples": 640000,
        "text": "what was said", "phrases": [[0, 80000], [96000, 176000]]}]}

  `start` is a position in `audio.bin`, counted in samples. The positions of the phrases are relative to it.
- `WHISPER_TOKENIZER` is the `tokenizer.json` of a Whisper model. It is only used to decide which names are
  rare.
- `MODEL_FOLDER` is the folder in `$env:MURMUR_MODEL`. Its path may contain spaces.
- Run it before and after your change, on the same computer, using a separate build for each. Alternate
  between the two and repeat, because a card slows down when it gets warm.
- The output contains what was said, so the program refuses to write it into the repository.
  `target/release/bench csv FILE`, with the same `--sets` and `--whisper`, prints only the times.

## Measurements

People should be able to trust the numbers that Murmur publishes, so these rules apply to everyone, including
me:

1. Measure both sides the same way: same recordings, computer, settings, power plan and priority, taking turns
   and warmed up. An advantage given to one engine must be available to the other.
2. Report the median and the slowest 5%, not only an average. People notice the phrase that hangs.
3. Do not trade accuracy for speed. Give the number of word errors before and after, not only a percentage. If
   any texts change, say what kind of words changed.
4. Do not tune on the test recordings. Choose settings on one set and report results on another. If you did
   look at the test set, say so.
5. Report failures: what did not work, unusually bad runs, and what you did not test. An idea that brought
   nothing is worth a line, so that nobody has to try it again.
6. Describe the computer: card, driver, processor, Windows version, and whether it was plugged in.

[lab/REPORT.md](lab/REPORT.md) shows how earlier measurements were written up.

## What must stay out of the repository

- Recordings of people, or transcripts of private conversations, whether yours or someone else's. This
  includes issues. If a test needs speech, use a free recording and name its source and licence, or use a
  synthetic voice.
- Personal data, and folder paths that contain your user name.
- Keys and passwords.

## Pull requests

- Keep each pull request to one topic. Two small ones are easier to review than one large one.
- Say what you changed, why, and how you tested it. The template asks for this.
- Add a test where you can. If it needs the model or a card, mark it
  `#[ignore = "needs the model and an NVIDIA card"]`.
- Please ask before adding a dependency. Murmur has only one so far, which keeps it small and quick to build.
- Write comments that explain why, not what.
- You may use any tools you like, including ones that write code, but you should have read and understood what
  you submit.

I am the only maintainer at the moment. I decide what gets merged, and if I decline something I will explain
why. An answer can take a while. If you have not heard back after two weeks, please send a reminder. If you
would like to look after a part of Murmur, such as the Linux port, let me
know.

### Running someone else's pull request

A pull request is code, and its tests run with your rights. Before building or testing one on your own
computer:

1. Read the whole diff, especially `.github`, `.cargo`, `rust-toolchain.toml`, `Cargo.toml`, `Cargo.lock`,
   `build.rs`, tests, scripts, `AGENTS.md` and `skills`.
2. Use a separate Windows account that has no saved logins or private files.
3. Do not let an AI agent work in a checkout that you have not read.

## Licence

Murmur is under the [MIT License](LICENSE). By opening a pull request you agree to license your contribution
under it, and you confirm that you have the right to do so. You keep your copyright.

Please follow the [code of conduct](CODE_OF_CONDUCT.md).
