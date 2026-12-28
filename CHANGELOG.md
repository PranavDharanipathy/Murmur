# Changelog

What changed for people who use Murmur. The form follows
[Keep a Changelog](https://keepachangelog.com/en/2.0.0/), and the versions follow
[Semantic Versioning](https://semver.org/): before 1.0.0, anything may still change. The exit codes and
the meaning of JSON fields are promised already.

<!-- The section of a version becomes the text of its release, so it must read well alone, with full
     addresses. release.yml looks for "## [X.Y.Z]". -->

## [Unreleased]

<!-- Before the release: put the day in place of DATE, as YYYY-MM-DD. -->

## [0.1.0] - DATE

The first release of Murmur: speech to text on your own computer, free and open source. It writes the
text of sound files, and what you say into the microphone. Your sound and text stay with you.

**You need** Windows 11 and an NVIDIA RTX card of the 30, 40 or 50 series.

**Install**, in PowerShell:

    irm https://pranavdharanipathy.github.io/Murmur/install.ps1 | iex
    murmur setup

`murmur setup` gets the speech model (922 MB, from this repository's release `model-1`) and NVIDIA's
kernel compiler (76 MB, from NVIDIA's package on PyPI, under NVIDIA's terms). It asks first.
[Every step, also by hand](https://github.com/PranavDharanipathy/Murmur/blob/main/docs/install.md).

### Added

- `murmur transcribe FILE...`: the text of recordings of any length. WAV directly; mp3, m4a, aac, flac,
  wma and the sound of mp4 through Windows. `--json` adds the time of every piece.
- `murmur dictate`: writes in the console while you speak. The microphone is off until you press Enter.
- `--names FILE` for both: names to expect, and how they are said.
- `murmur doctor`: checks everything and says what to do next.
- `murmur setup` and `murmur uninstall`: every download is checked, goes on after a break, and can be
  removed again.
- Fixed exit codes and JSON, for use from other programs.

### Known limits

- Tested on one computer: a laptop with an RTX 5070 (8 GB), driver 617.42, Windows 11. Other RTX 30, 40
  and 50 cards should work, but nobody has tried.
- GitHub built and tested this release without a graphics card. The tests of the engine itself ran on the
  laptop above.
- No AMD, Intel, Mac or Linux, no RTX 20 or older, and no computer without a card.
- English only. The text has mistakes, and does not say who spoke.
- Dictation writes in its own console window, not into other programs.
- The program is not signed, so Windows may warn you.
  [What to do then](https://github.com/PranavDharanipathy/Murmur/blob/main/docs/install.md#if-windows-warns-you).

### How fast, and how right

On that laptop, beside faster-whisper with its model large-v3-turbo and both loaded: 55 minutes of books
read aloud took 7 seconds, with loading apart; faster-whisper took 36 to 68 seconds. Fewer words differed
from the right text, which is mostly the merit of the model that Murmur's comes from.

- [All numbers, and what they do not show](https://github.com/PranavDharanipathy/Murmur/blob/main/docs/benchmarks.md)
- [How to check them, and the other claims, yourself](https://github.com/PranavDharanipathy/Murmur/blob/main/docs/evidence.md)

### Check your download

The install script compares the checksum by itself. By hand, the number must be the one in
`SHA256SUMS.txt`:

    Get-FileHash murmur-0.1.0-x86_64-pc-windows-msvc.zip
    gh attestation verify murmur-0.1.0-x86_64-pc-windows-msvc.zip --repo PranavDharanipathy/Murmur

The second line needs [GitHub's program](https://cli.github.com), and proves that GitHub built the file
from this repository.

### Thanks

Murmur began from [faster-whisper](https://github.com/SYSTRAN/faster-whisper) by SYSTRAN. Its model is a
changed version of
[Cohere Transcribe 2.0 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) by Cohere and
Cohere Labs. None of them made or endorsed Murmur. All licences:
[THIRD_PARTY_NOTICES.md](https://github.com/PranavDharanipathy/Murmur/blob/main/THIRD_PARTY_NOTICES.md).

Did it run on your card? [Please tell us](https://github.com/PranavDharanipathy/Murmur/issues/new/choose),
also if it did not.

[Unreleased]: https://github.com/PranavDharanipathy/Murmur/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/PranavDharanipathy/Murmur/releases/tag/v0.1.0
