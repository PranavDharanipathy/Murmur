# Changelog

Notable changes for people who use Murmur. The format is based on [Keep a
Changelog](https://keepachangelog.com/en/2.0.0/), and version numbers follow [Semantic
Versioning](https://semver.org/). Before 1.0.0 anything may still change, except the meaning of the exit codes
and JSON fields.

<!-- The section of a version becomes the text of its release, so it must make sense on its own, with full
     addresses. release.yml looks for "## [X.Y.Z]". -->

## [Unreleased]

<!-- Before the release: replace DATE with the date, as YYYY-MM-DD. -->

## [0.1.0] - DATE

This is the first release of Murmur, a free and open-source speech-to-text program that runs on your own
computer. It transcribes audio files and takes dictation, and your recordings and text never leave your
computer.

You need Windows 11 and an NVIDIA RTX card of the 30, 40 or 50 series. To install Murmur, run this in
PowerShell:

    irm https://pranavdharanipathy.github.io/Murmur/install.ps1 | iex
    murmur setup

`murmur setup` downloads the speech model (922 MB, from this repository's release `model-1`) and NVIDIA's
kernel compiler (76 MB, from NVIDIA's package on PyPI, under NVIDIA's terms). It asks first. The [installation
guide](https://github.com/PranavDharanipathy/Murmur/blob/main/docs/install.md) explains every step, and also
how to install by hand.

### Added

- `murmur transcribe FILE...` transcribes recordings of any length. It reads WAV directly, and mp3, m4a, aac,
  flac, wma and mp4 through Windows. `--json` adds the start and end time of each piece of text.
- `murmur dictate` writes in the console while you speak. The microphone is off until you press Enter.
- `--names FILE`, for both, is a list of names to expect and how they are pronounced.
- `murmur doctor` checks everything and tells you what to do next.
- `murmur setup` and `murmur uninstall` manage the downloads. Setup verifies every file and continues after an
  interruption.
- Fixed exit codes and JSON output for use from other programs.

### Known limitations

- Murmur has been tested on one computer: a laptop with an RTX 5070 (8 GB), driver 617.42 and Windows 11.
  Other RTX 30, 40 and 50 cards should work, but nobody has tried them.
- GitHub builds the download from the source code and runs the tests that need no graphics card. The tests of
  the engine need a card. They were run on the laptop mentioned above, not by GitHub.
- There is no version for AMD, Intel, Mac or Linux, for RTX 20 or older, or for computers without a graphics
  card.
- It only transcribes English. The text contains mistakes and does not show who is speaking.
- Dictation stays in its own console window. It cannot type into other programs.
- The program is not signed, so [Windows may warn
  you](https://github.com/PranavDharanipathy/Murmur/blob/main/docs/install.md#if-windows-warns-you).

### Speed

On that laptop, Murmur transcribed 5.4 hours of audiobook sentences, joined into 40 files, in 52 seconds, not
counting the time to load. faster-whisper needed 6.2 minutes with its default settings and 2.7 minutes with
the quickest settings that were found, using its model large-v3-turbo. [All results and their
caveats](https://github.com/PranavDharanipathy/Murmur/blob/main/docs/benchmarks.md) and [how to check them
yourself](https://github.com/PranavDharanipathy/Murmur/blob/main/docs/evidence.md).

### Verify your download

The install script verifies the checksum for you. If you download the zip by hand, compare its checksum with
`SHA256SUMS.txt`. With the [GitHub CLI](https://cli.github.com) you can also check that GitHub built the file
from this repository:

    Get-FileHash murmur-0.1.0-x86_64-pc-windows-msvc.zip
    gh attestation verify murmur-0.1.0-x86_64-pc-windows-msvc.zip --repo PranavDharanipathy/Murmur

### Credits

Murmur began as a copy of [faster-whisper](https://github.com/SYSTRAN/faster-whisper) by SYSTRAN. Its speech
model is a modified version of [Cohere Transcribe 2.0
Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) by Cohere and Cohere Labs. It finds speech
with [Silero VAD](https://github.com/snakers4/silero-vad) and uses text rules from OpenAI's
[Whisper](https://github.com/openai/whisper). None of them made or endorsed Murmur. All licences are in
[THIRD_PARTY_NOTICES.md](https://github.com/PranavDharanipathy/Murmur/blob/main/THIRD_PARTY_NOTICES.md).

If you try Murmur on your card, please [report how it
went](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).

[Unreleased]: https://github.com/PranavDharanipathy/Murmur/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/PranavDharanipathy/Murmur/releases/tag/v0.1.0
