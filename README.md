# Murmur

[![CI](https://github.com/PranavDharanipathy/Murmur/actions/workflows/ci.yml/badge.svg)](https://github.com/PranavDharanipathy/Murmur/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/PranavDharanipathy/Murmur?filter=v*)](https://github.com/PranavDharanipathy/Murmur/releases)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

**Speech to text on your own computer.** Murmur writes down what you say, and what is said in sound files.
It is free and open source, and your sound and text never leave the computer. It is also fast: on the test
laptop, 55 minutes of books read aloud took 7 seconds, with loading apart; faster-whisper took 36 to 68
seconds. [How it was measured](#how-fast-and-how-right).

**Do not take our word for it:** [how to check each claim yourself](docs/evidence.md), in minutes, with public
recordings, and what Murmur gets wrong.

**You need** Windows 11 and an NVIDIA RTX card of the 30, 40 or 50 series. So far it has been tested
on one computer only, a laptop with an RTX 5070. It writes English. Not sure which card you have? Press
Ctrl+Shift+Esc, choose Performance, and read the name under GPU.

Open the Start menu, type `PowerShell` and press Enter. Then, one after the other:

1. **Get the program**, for your user account only, without administrator rights.
   [Read the script](docs/install.ps1) first, if you like.

   ```powershell
   irm https://pranavdharanipathy.github.io/Murmur/install.ps1 | iex
   ```

2. **Get the speech model**, and a small tool from NVIDIA that prepares Murmur for your graphics card:
   about 1 GB, into Murmur's own folder. Setup checks your card, says what it will download, and asks. With
   `y` you also accept [NVIDIA's terms](https://docs.nvidia.com/cuda/eula/) for that tool, which only an
   adult may do.

   ```powershell
   murmur setup
   ```

3. **Write down a recording.** Right-click its file, choose "Copy as path", and paste that in place of the
   path here. Keep the quotation marks. No recording at hand?
   [Take this one](docs/install.md#5-the-first-text).

   ```powershell
   murmur transcribe "D:\Talks\My talk.mp3"
   ```

For that recording, 11 seconds of President Kennedy's speech of 1961, Murmur writes:

```
And so, my fellow Americans, ask not what your country can do for you, ask what you can do for your country.
```

To dictate, type `murmur dictate`. The words appear in that window, and you copy them from there.

Something wrong? `murmur doctor` checks everything and names the next step.
[Every step explained](docs/install.md), also by hand and without the script.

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

All of this was measured on one laptop (RTX 5070 Laptop with 8 GB, Ryzen AI 9 HX 370, Windows 11), beside
[faster-whisper](https://github.com/SYSTRAN/faster-whisper) with its model large-v3-turbo. The books are from
[LibriSpeech](https://www.openslr.org/12).

**Whole files.** Both programs loaded, timed from outside by [a small program that you can run
too](docs/evidence.md#speed-and-wrong-words):

<!-- counted: files -->
| | | faster-whisper | Murmur |
|---|---|---|---|
| **2864 short files**, a sentence each | typical | 249 ms | 20 ms |
| | slowest 5% begin at | 331 ms | 45 ms |
| | words that differ | 4.4% | 3.4% |
| **6 long files**, together 55 minutes | all together | 68 s; in batches 36 s | 6.7 s |
| | words that differ | 4.3%; in batches 4.0% | 3.8% |
<!-- end -->

**Only the engine**, for one phrase at a time, as in dictation. The sound is in memory already, and phrases
follow each other without a pause:

<!-- counted: short -->
| | | faster-whisper | Murmur |
|---|---|---|---|
| **Business calls**, 331 phrases | typical | 211.4 ms | 4.7 ms |
|  | slowest 5% begin at | 280.8 ms | 7.5 ms |
| | words that differ, of 4990 | 695 (13.9%) | 518 (10.4%) |
| **Books read aloud, 33 readers**, 368 phrases | typical | 208.7 ms | 4.4 ms |
|  | slowest 5% begin at | 259.0 ms | 6.7 ms |
| | words that differ, of 4540 | 198 (4.4%) | 138 (3.0%) |
<!-- end -->

One in twenty takes longer than the time at which the slowest 5% begin.

- The gap is widest for short phrases: Whisper always works on a window of 30 seconds, however short the phrase
  is.
- "Words that differ" counts each difference from what people wrote down. On the calls, faster-whisper
  leaves out more words (389 against 158), and Murmur adds more (169 against 103).
- Murmur uses another, smaller model. That fewer words differ is mostly the merit of that model. It was
  trained further on other recordings from the same two collections, so other kinds of speech may turn out
  differently.
- [Other engines](docs/benchmarks.md#other-engines) are closer to Murmur than faster-whisper is.

[How it was measured, how sure it is, and what the numbers do not show](docs/benchmarks.md).

## What it cannot do yet

- **Other computers.** It needs an NVIDIA card. RTX 20 and older lack an instruction that Murmur uses.
  There is nothing yet for AMD, Intel, Mac, Linux, or a computer without a graphics card.
- **Untested ground.** RTX 30, RTX 40 and all other RTX 50 cards should work, but nobody has tried.
  Nobody has tried Windows 10 either.
- **Other languages.** English only.
- **Mistakes.** In the test above about one word in ten was wrong in business calls, and one
  in 33 in books. [Some of them](docs/evidence.md#what-it-gets-wrong). Please check what matters.
- **Typing into other programs.** Dictation writes in its own console window.
- **Telling speakers apart.** The text does not say who spoke.
- **Some kinds of file.** Windows refused .ogg, .opus and .aiff files on the test laptop. A WAV copy
  works.
- **A signed program.** Murmur has no Windows certificate, so Windows may warn you.
  [What to do then](docs/install.md#if-windows-warns-you).

**For your AI agent:** give it this, and it can install Murmur for you.

```
Install Murmur on this computer. Fetch https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/docs/install.md, read all of it, and follow it. Ask me before you download anything or use the microphone.
```

## Privacy

Murmur has no server, no account and no statistics. The network is used twice, both times because you
asked: the installer gets the program from GitHub, and `murmur setup` gets the speech model from GitHub
and NVIDIA's tool, a compiler, from PyPI. While Murmur transcribes, dictates or checks itself, it does not use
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

Murmur has only been tested on one computer. Reports from others are welcome, and you do not need to know
how speech recognition works.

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
