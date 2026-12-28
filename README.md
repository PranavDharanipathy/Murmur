# Murmur

[![CI](https://github.com/PranavDharanipathy/Murmur/actions/workflows/ci.yml/badge.svg)](https://github.com/PranavDharanipathy/Murmur/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/PranavDharanipathy/Murmur?filter=v*)](https://github.com/PranavDharanipathy/Murmur/releases)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

Murmur is a free, open-source speech-to-text program for Windows PCs with an NVIDIA RTX card. It transcribes
audio files and takes dictation, in English. Everything runs on your own computer, so your recordings and your
text never leave it.

It is also fast. On the test laptop it transcribed 5.4 hours of audiobook sentences, joined into 40 files, in
52 seconds, not counting the time to load. faster-whisper needed 6.2 minutes with its default settings and 2.7
minutes with the quickest settings that were found. You can [check this and the other claims
yourself](docs/evidence.md).

## What you need

- Windows 11.
- An NVIDIA RTX card of the 30, 40 or 50 series. To see which card you have, press Ctrl+Shift+Esc, open
  Performance, and look for the name under GPU.
- About 1 GB of disk space.

So far Murmur has only been tested on one computer, a laptop with an RTX 5070. The other cards listed here
should work, but nobody has tried them yet.

## Install

Open the Start menu, type `PowerShell` and press Enter. Then:

1. Install the program.

   ```powershell
   irm https://pranavdharanipathy.github.io/Murmur/install.ps1 | iex
   ```

   This puts Murmur in `%LOCALAPPDATA%\Programs\Murmur` and adds that folder to your PATH. It does not need
   administrator rights, and nothing starts with Windows. You can [read the script](docs/install.ps1) first,
   or [install by hand](docs/install.md#by-hand-without-the-script).

2. Download the speech model and NVIDIA's kernel compiler, about 1 GB together.

   ```powershell
   murmur setup
   ```

   Setup checks your card, shows what it will download, and asks before it starts. Answering `y` also accepts
   [NVIDIA's terms](https://docs.nvidia.com/cuda/eula/) for the compiler. You must be an adult to accept them.

3. Transcribe a recording. Right-click the file, choose "Copy as path", and paste it after the command. If you
   have no recording at hand, [use this one](docs/install.md#5-transcribe-something).

   ```powershell
   murmur transcribe "D:\Talks\My talk.mp3"
   ```

If something does not work, run `murmur doctor`. It checks everything and tells you what to do next. The
[installation guide](docs/install.md) explains each step, and also how to [update](docs/install.md#update) and
[uninstall](docs/install.md#uninstall) Murmur. If you use an AI agent, it can [install Murmur for
you](docs/install.md#install-with-an-ai-agent).

## Use

```powershell
murmur transcribe talk.mp3 --output talk.txt
murmur transcribe talk.mp3 --names names.txt
murmur transcribe talk.mp3 --json
murmur dictate
```

Recordings can be any length. Murmur reads WAV files directly, and mp3, m4a, aac, flac, wma and mp4 through
Windows. A [list of names](docs/commands.md#a-file-with-names) helps it spell the names you expect. `--json`
adds the start and end time of each piece of text, for use from other programs.

`murmur dictate` writes in its console window while you speak. The microphone is off until you press Enter,
and off again when you press Enter a second time. [docs/commands.md](docs/commands.md) describes all commands,
options and exit codes.

## What the text looks like

Here is a sentence from an audiobook with several names that Murmur got wrong. They are in bold:

<!-- counted: example -->
> Read aloud: a single report of a signaling gun followed and the troops who were already spread out on different sides of moscow moved into the city through **tver kaluga** and **dorogomilov** gates
>
> Murmur wrote: A single report of a signaling gun followed, and the troops who were already spread out on different sides of Moscow moved into the city through **Ver, Koluga,** and **Dargomolev** gates.
<!-- end -->

It is one of [ten samples](docs/evidence.md#what-it-gets-wrong). The ten were picked by a fixed rule; most of
the others have no mistakes. The recording and the text that was read are from
[LibriSpeech](https://www.openslr.org/12) (CC BY 4.0), whose texts have no punctuation.

## Speed and accuracy

These are times for whole files, measured from outside the program, with both programs already loaded and
warmed up. Both ran on the same laptop (RTX 5070 Laptop, Ryzen AI 9 HX 370). faster-whisper used its model
large-v3-turbo. The recordings are the audiobooks of LibriSpeech test-clean. This project had not used them
for anything before, and they were measured once, after a [plan](lab/results/check-yourself/PLAN.md) that was
written first.

<!-- counted: files -->
| | | faster-whisper | Murmur |
|---|---|---|---|
| **2620 short files**, one sentence each | median time | 253 ms | 28 ms |
| | 95% within | 347 ms | 72 ms |
| | word errors | 2.2% | 1.8% |
| **40 long files**, about 8 minutes each, made by joining sentences | total time | 162 to 372 s | 51 to 52 s |
| | word errors | 2.1% to 3.3% | 1.8% |
<!-- end -->

"95% within" means that one file in twenty took longer. Word errors are words that were replaced, left out or
added. Where faster-whisper has two numbers, they come from its default settings and from the quickest ones
that were found (batches of 32, beam 1, 8-bit weights). The quickest settings also made fewer word errors
here. The short files were only measured with the default settings. On other short files faster-whisper took
about 18% less time with beam 1 and 8-bit weights, partly perhaps because the computer was less busy.

Loading comes on top of these times. On the test laptop it took 1.5 to 1.7 seconds from starting Murmur to the
text of an 11-second file, and 3.4 to 3.6 seconds for faster-whisper. The first start after a while took
longer: 4.6 and 7.6 seconds. If you give Murmur several files at once, it loads only once.

Murmur's model was trained further on other readers from LibriSpeech, so it may do better on these audiobooks
than on other kinds of speech. A busy processor slows Murmur down more than faster-whisper, so its lead can be
smaller than shown here.

For a single short phrase, as in dictation, the engine alone takes 4 to 5 ms. There the difference is much
larger, because Whisper always processes a 30-second window. Murmur also uses a different, smaller model, and
most of its accuracy comes from that model. Other engines are closer to Murmur in speed than faster-whisper
is. [The benchmarks](docs/benchmarks.md) have all the results, the method and the caveats.

## Limits

Murmur needs an NVIDIA card, RTX 30 or newer. There is no version for AMD, Intel, Mac or Linux yet, and it
does not run without a graphics card.

It makes mistakes. In the tests one word in 26 to one in 56 was wrong in audiobooks, and one in ten in
business calls, so check anything that matters. It only knows English, and it does not tell you who is
speaking.

On the test laptop, Windows could not read .ogg, .opus and .aiff files, so convert them to WAV first. Nobody
has tried Murmur on Windows 10.

Dictation stays in its own console window; it cannot type into other programs yet. The program is not signed,
so [Windows may warn you](docs/install.md#if-windows-warns-you) when you start it.

## Privacy

Murmur has no server, no account and no telemetry. Only the installer and `murmur setup` use the network, to
download the files they need. After that it should not need the network; [this
page](docs/evidence.md#use-it-offline) says how far that has been tested. [docs/privacy.md](docs/privacy.md)
lists every connection and everything that is stored.

## Help and contributing

If `murmur doctor` does not solve a problem, look at [troubleshooting](docs/troubleshooting.md). Questions are
welcome in the [discussions](https://github.com/PranavDharanipathy/Murmur/discussions), and bugs in the
[issues](https://github.com/PranavDharanipathy/Murmur/issues/new/choose). Please report security problems
[privately](SECURITY.md).

Contributions of every size are welcome, and so are forks. The most useful thing right now is a [report from
another computer](https://github.com/PranavDharanipathy/Murmur/issues/new?template=3-hardware.yml), even if it
only says that Murmur does not start. If you would like to bring Murmur to Linux, or to AMD, Intel or Apple
graphics, the [porting guide](docs/porting.md) shows where to begin. [CONTRIBUTING.md](CONTRIBUTING.md)
explains how to build and test it; most of the code does not need a graphics card. [ROADMAP.md](ROADMAP.md)
has ideas for what could come next.

## Licence and credits

Murmur is made by [PranavDharanipathy](https://github.com/PranavDharanipathy). The code is under the [MIT
License](LICENSE).

It began as a copy of [faster-whisper](https://github.com/SYSTRAN/faster-whisper) by SYSTRAN; the engine in
`crates/` is new. faster-whisper's Python library is still in
[`legacy/faster-whisper`](legacy/faster-whisper/README.md), for comparisons. Murmur finds speech with [Silero
VAD](https://github.com/snakers4/silero-vad) by the Silero Team, and uses text rules from OpenAI's
[Whisper](https://github.com/openai/whisper). The speech model is a separate download, a modified version of
[Cohere Transcribe 2.0 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) by Cohere and
Cohere Labs. Cohere's part is under Apache 2.0, and Murmur's changes are under CC BY-SA 4.0. The model was
trained further on [Earnings-22](https://github.com/revdotcom/speech-datasets/tree/main/earnings22) by Rev and
[LibriSpeech](https://www.openslr.org/12) by V. Panayotov, G. Chen, D. Povey and S. Khudanpur. NVIDIA's kernel
compiler is under NVIDIA's own terms and is not part of Murmur.

[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) has the full list. None of the people and companies named
there made, sponsored or endorsed Murmur. Murmur claims no rights in the text you make with it.
