# How fast and how right

The short form of [section 21 of the report](../lab/REPORT.md#21-drafts-from-several-guesses-december-27),
measured on December 27, 2026.

## Results

**One phrase**, from the samples in memory to the finished text, faster-whisper / Murmur:

| | typical | slowest 5% | times faster, typical | times faster, slowest 5% | least of all single runs |
|---|---|---|---|---|---|
| Business calls, 331 phrases | 211.4 / 4.7 ms | 280.8 / 7.5 ms | 44.9 | 37.3 | 26.8 |
| Books read aloud, 368 | 208.7 / 4.4 ms | 259.0 / 6.7 ms | 47.4 | 38.8 | 27.4 |
| Books, new speakers, 390 | 210.1 / 4.3 ms | 254.1 / 6.2 ms | 49.0 | 41.1 | 30.4 |

"Slowest 5%" is the time at which the slowest 5% begin: one phrase in twenty took longer.

**The first text on the screen**, from the last sound, in the live program, 32 phrases:

| | typical | slowest 5% | slowest |
|---|---|---|---|
| faster-whisper | 627.7 ms | 725.2 ms | 728.0 ms |
| Murmur | 4.8 ms | 9.0 ms | 10.1 ms |

The two show different things. Murmur's first text is a draft and may be put right a moment later: in
[an earlier test](../lab/REPORT.md#20-a-guess-of-the-whole-text-and-captions-december-25) that happened in 6
of 32 phrases, and it was not counted again. faster-whisper's text is the final one, and about 320 ms of its
time is the pause that it waits for.

**Wrong words** (left out, added or replaced), against what people wrote down:

| | faster-whisper | Murmur |
|---|---|---|
| Business calls, 4990 words | 695 (13.9%) | 518 (10.4%) |
| Books read aloud, 4540 | 198 (4.4%) | 138 (3.0%) |
| Books, new speakers, 4927 | 124 (2.5%) | 102 (2.1%) |

## How it was measured

- **Computer:** one laptop, AMD Ryzen AI 9 HX 370, NVIDIA RTX 5070 Laptop (8 GB), driver 617.42,
  Windows 11, plugged in.
- **The other side:** [faster-whisper](https://github.com/SYSTRAN/faster-whisper) with large-v3-turbo on
  the same card, in float16, beam 1, one phrase at a time, without text from the phrase before. The
  exact settings are in [`lab/baseline.py`](../lab/baseline.py), and the version is the one in
  [`legacy/faster-whisper`](../legacy/faster-whisper/README.md).
- **Murmur** with the model that `murmur setup` gets, without a list of names.
- **In turns:** three rounds, both engines loaded and warmed up, faster-whisper with at least the same
  priority and also at full processor speed. The times are the middle run of each phrase; the last
  column of the first table is the worst of all 3267 single runs.
- **Speech:** calls from [Earnings-22](https://github.com/revdotcom/speech-datasets/tree/main/earnings22)
  and readers from [LibriSpeech](https://www.openslr.org/12). None of these calls or readers was in
  Murmur's further training. We do not know everything that Cohere and OpenAI trained their models on, and
  it may include such public recordings.
- **First text:** recordings played to the live program as a microphone would give them, after 8
  seconds of silence.

## What the numbers do not show

- **Other computers.** They hold for this laptop. Its processor was about 15% busy with other things. On
  a busy one both engines are slower.
- **Whole files.** The two were not compared on them.
- **All of the credit.** Murmur uses another, smaller model. That it gets fewer words wrong is mostly the
  merit of [Cohere Transcribe 2.0 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano),
  on which it is built. Its own further training made a small part: on 20 other calls, 27698 wrong words
  in place of 27920, of 144806.
- **The pause.** The first table does not count the pause that ends a phrase. In the second one, much of the
  gain comes from writing while somebody still talks, and not from a quicker engine.
- **Other kinds of speech.** Murmur's model was trained further on other calls and other readers from the
  same two collections, so other kinds of recordings may turn out differently.
- **Unseen recordings.** Earlier versions of Murmur were compared on the same three sets, so its
  results may be a little flattering.
- **Every single run.** Shortly before the last two changes, one run of 3267 was only 24.7 times as fast.
- **The last comma.** To be quick, Murmur may choose between two marks or capitals that its model finds
  about as likely. On 2024 phrases, 7 had other words because of that.
- **Silence.** Like all such programs, Murmur can write words where nobody speaks. A guard keeps most of
  them away; [section 16](../lab/REPORT.md#16-honesty-audit-of-the-rust-engine-december-25) and
  [section 19](../lab/REPORT.md#19-hard-names-the-slowest-phrases-and-room-noise-december-25) of the
  report have numbers.

## Whole files

Not a comparison, only what was seen on the same laptop, while other programs ran:

| | |
|---|---|
| an 11-second file | about 1.3 to 2.5 s, nearly all of it for loading. Longer when the computer is busy |
| a 61-minute mp3 | 12.5 to 14.3 s |
| a 77-minute mp3 | 13.7 to 18.8 s |

## Measure it yourself

A single file on your computer, in PowerShell, with loading:

```powershell
Measure-Command { murmur transcribe talk.wav --output talk.txt } | Select-Object TotalSeconds
```

For single phrases there is the program that made the tables, `crates/bench`.
[CONTRIBUTING.md](../CONTRIBUTING.md#proving-a-change-on-a-card) shows how to give it recordings of your
own. To time faster-whisper beside it you also need its model and a Python environment, named by
`MURMUR_PYTHON_FW`; `cargo run --release -p bench` prints all options. The recordings of the tables are
not in this repository, only the times: [`forecast-benchmark.csv`](../lab/results/forecast-benchmark.csv)
and [`forecast-live.csv`](../lab/results/forecast-live.csv).

Other results than these, better or worse, are welcome as an
[issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).
