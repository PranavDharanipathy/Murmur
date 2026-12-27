# Murmur

[![CI](https://github.com/PranavDharanipathy/Murmur/actions/workflows/ci.yml/badge.svg)](https://github.com/PranavDharanipathy/Murmur/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/PranavDharanipathy/Murmur?filter=v*)](https://github.com/PranavDharanipathy/Murmur/releases)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

**Speech to text on your own computer.** Murmur writes down what you say, and what is said in sound
files. It is free and open source, and your sound and text never leave the computer.

**You need** Windows 11 and an NVIDIA RTX card of the 30, 40 or 50 series. So far it has been tested
on one computer only, a laptop with an RTX 5070. It writes English.

Paste these into PowerShell, one after the other:

```powershell
irm https://pranavdharanipathy.github.io/Murmur/install.ps1 | iex
murmur setup
murmur transcribe FILE
```

1. The first line installs one small program for your user account, without administrator rights.
   [Read the script](docs/install.ps1) before you run it, if you like.
2. `murmur setup` gets the speech model and NVIDIA's kernel compiler, about 1 GB. It says so first,
   and asks.
3. Put the name of a recording in place of `FILE`. For 11 seconds of a speech of 1961 Murmur writes:

```
And so, my fellow Americans, ask not what your country can do for you, ask what you can do for your country.
```

Something wrong? `murmur doctor` checks everything and names the next step.
[Every step explained](docs/install.md), also by hand and without the script.

**For your AI agent:** give it this, and it can install Murmur for you.

```
Install Murmur on this computer. Fetch https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/docs/install.md, read all of it, and follow it. Ask me before you download anything or use the microphone.
```

![Murmur: speech to text on your own computer. Lines of sound flow together into written words.](docs/card.png)

## What you can do

**Write down a recording** of any length. WAV files are read directly; mp3, m4a, aac, flac, wma and
the sound of mp4 through Windows.

```powershell
murmur transcribe talk.mp3
murmur transcribe talk.mp3 --output talk.txt
```

**Dictate.** `murmur dictate` writes in the console window while you speak. The microphone is off
until you press Enter, and off again after the next Enter.

**Get names right.** Write the names you expect into a text file, one on each line, and how a name is
said if that is not plain:

```
Kaliko
Caoimhe = kweeva
```

```powershell
murmur transcribe talk.mp3 --names names.txt
murmur dictate --names names.txt
```

**Use it from a program.** `--json` gives one JSON object on each line: every piece of the text with
its start and end in seconds, then the whole file. Messages go to standard error, and the exit codes
are fixed.

```json
{"end":11.0,"file":"speech.wav","schema":1,"start":0.35,"text":"And so, my fellow Americans, ask not what your country can do for you, ask what you can do for your country.","type":"segment"}
```

All commands, options, JSON fields and exit codes: [docs/commands.md](docs/commands.md).

## How fast, and how right

Measured on one laptop (RTX 5070 Laptop with 8 GB, Ryzen AI 9 HX 370, Windows 11), one short phrase at
a time, in turns with [faster-whisper](https://github.com/SYSTRAN/faster-whisper) and its model
large-v3-turbo:

| | | faster-whisper | Murmur |
|---|---|---|---|
| **Business calls**, 331 phrases | typical | 211.4 ms | 4.7 ms |
| | slowest 5% | 280.8 ms | 7.5 ms |
| | wrong words, of 4990 | 695 | 518 |
| **Books read aloud**, 368 phrases | typical | 208.7 ms | 4.4 ms |
| | slowest 5% | 259.0 ms | 6.7 ms |
| | wrong words, of 4540 | 198 | 138 |
| **Books, new speakers**, 390 phrases | typical | 210.1 ms | 4.3 ms |
| | slowest 5% | 254.1 ms | 6.2 ms |
| | wrong words, of 4927 | 124 | 102 |
| **First text on the screen**, 32 phrases | typical | 627.7 ms | 4.8 ms |
| | slowest 5% | 725.2 ms | 9.0 ms |

"Slowest 5%" is the time at which the slowest 5% begin: one phrase in twenty took longer. In the worst of
3267 single runs on phrases, Murmur was 26.8 times as fast.

Please read this with care. It holds for short phrases with the engine already loaded, on that laptop.
For whole files the two were not compared. The calls
come from Earnings-22 and the books from LibriSpeech. Murmur's model was trained further on other calls and
other readers from these two collections, so other kinds of recordings may turn out differently. Murmur uses another, smaller model, and that it gets fewer
words wrong is mostly the merit of that model. Much of the gain in the first text comes from writing
while somebody still talks. [How it was measured, and what the numbers do not
show](docs/benchmarks.md).

For a feeling: a 77-minute mp3 took between 13.7 and 18.8 seconds on the same laptop.

## What it cannot do yet

- **Other computers.** It needs an NVIDIA card. RTX 20 and older lack an instruction that Murmur uses.
  There is nothing yet for AMD, Intel, Mac, Linux, or a computer without a graphics card.
- **Untested ground.** RTX 30, RTX 40 and all other RTX 50 cards should work, but nobody has tried.
  Nobody has tried Windows 10 either.
- **Other languages.** English only.
- **Every word right.** In the test above about one word in ten was wrong in business calls, and one
  in 33 in books. Please check what matters.
- **Typing into other programs.** Dictation writes in its own console window.
- **Telling speakers apart.** The text does not say who spoke.
- **Some kinds of file.** Windows refused .ogg, .opus and .aiff files on the test laptop. A WAV copy
  works.
- **A signed program.** Murmur has no Windows certificate, so Windows may warn you.
  [What to do then](docs/install.md#if-windows-warns-you).

## Privacy

Murmur has no server, no account and no statistics. The network is used twice, both times because you
asked: the installer gets the program from GitHub, and `murmur setup` gets the speech model from GitHub
and NVIDIA's compiler from PyPI. While Murmur transcribes, dictates or checks itself, it does not use
the network at all. What you dictate stays in memory until its phrase is written, and is not saved.
[The details](docs/privacy.md).

## Remove it

```powershell
murmur uninstall
& ([scriptblock]::Create((irm https://pranavdharanipathy.github.io/Murmur/install.ps1))) -Uninstall
```

The first line deletes what setup got, about 1 GB. The second deletes the program and its entry in
your PATH. [More about it](docs/install.md#remove-murmur).

## Help

Run `murmur doctor`, then look at [docs/troubleshooting.md](docs/troubleshooting.md). For questions
there are the [discussions](https://github.com/PranavDharanipathy/Murmur/discussions), and for faults
the [issues](https://github.com/PranavDharanipathy/Murmur/issues/new/choose). Security problems go
[here, in private](SECURITY.md).

## Come and help

Murmur has run on one computer. Help it onto yours! You do not need to know how speech recognition
works.

- **You have an RTX 30, 40 or 50 card?** Run Murmur and
  [tell us how it went](https://github.com/PranavDharanipathy/Murmur/issues/new/choose). "It does not
  start" is a good report too.
- **You use Linux with an NVIDIA card?** The code that loads the driver is written, but has never
  seen a card. [Start with one test](docs/porting.md#1-linux-with-an-nvidia-card).
- **You know AMD, Intel or Apple graphics?** [The porting guide](docs/porting.md) says what the engine
  asks of a card, and which tests prove it.
- **You have no such card?** Names, numbers, pauses and these pages need none, and neither do their
  tests.

Pull requests are welcome, small ones too, and so are forks that try something else.
[CONTRIBUTING.md](CONTRIBUTING.md) shows how to begin, and [ROADMAP.md](ROADMAP.md) where Murmur could
go.

## Licence and thanks

Made by [PranavDharanipathy](https://github.com/PranavDharanipathy).

- Murmur's code is under the [MIT License](LICENSE).
- The speech model is a separate download. It is a changed version of
  [Cohere Transcribe 2.0 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) by Cohere
  and Cohere Labs. Cohere's material is under Apache 2.0, and Murmur's changes are under
  CC BY-SA 4.0. It was trained further on
  [Earnings-22](https://github.com/revdotcom/speech-datasets/tree/main/earnings22) by Rev and
  [LibriSpeech](https://www.openslr.org/12) by V. Panayotov, G. Chen, D. Povey and S. Khudanpur.
- NVIDIA's kernel compiler is under NVIDIA's own terms. `murmur setup` gets it from NVIDIA's package;
  it is not part of Murmur.
- Murmur began from [faster-whisper](https://github.com/SYSTRAN/faster-whisper) by SYSTRAN (MIT). Its
  files are in [legacy/faster-whisper](legacy/faster-whisper/README.md). The engine in `crates/` is
  new.
- It finds speech with [Silero VAD](https://github.com/snakers4/silero-vad) and uses text rules from
  OpenAI's [Whisper](https://github.com/openai/whisper).

The whole list is in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). None of those named here made,
sponsored or endorsed Murmur. Murmur claims no rights in the text you make with it.
