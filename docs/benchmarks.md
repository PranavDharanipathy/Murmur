# How fast and how right

Measured on December 27, 2026, on one laptop, beside
[faster-whisper](https://github.com/SYSTRAN/faster-whisper) with its model large-v3-turbo. `python
lab/recount.py` counts every table here again from the [raw files](../lab/results/README.md). To measure
yourself, see [Do not take our word for it](evidence.md#speed-and-wrong-words).

## Whole files, with a clock outside

[`check_yourself.py`](../lab/check_yourself.py) starts `murmur.exe` like anybody would and takes the time
until each text arrives. In it: opening the file, decoding it, finding speech, and writing the text. Apart
from it: loading. Both got the same files, in turns of 100. The clean-up of the texts is simple, visible in
that file, and the same for both. It counts a number in figures as wrong, also for both.

**All 2864 sentences of LibriSpeech dev-other**, none left out. faster-whisper with its own settings (beam 5):

<!-- counted: dev-other -->
2864 recordings, 33 readers, 307.3 minutes, 50948 words.

| | typical | slowest 5% begin at | all together | words that differ | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 19.8 ms | 44.7 ms | 70.0 s | 1727 (3.39%) | 1426 / 163 / 138 |
| faster-whisper | 248.5 ms | 330.6 ms | 750.6 s | 2237 (4.39%) | 1675 / 203 / 359 |

Difference in words, Murmur minus faster-whisper: 95% range -1.56 to -0.49 points, by drawing whole readers again and again.
<!-- end -->

**All 1089 sentences of dev-clean-2**, a small part of LibriSpeech dev-clean. Settings of Murmur were chosen
on some of these, so for wrong words this is the weaker test:

<!-- counted: dev-clean-2 -->
1089 recordings, 26 readers, 122.1 minutes, 20138 words.

| | typical | slowest 5% begin at | all together | words that differ | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 21.6 ms | 43.7 ms | 26.1 s | 382 (1.90%) | 306 / 49 / 27 |
| faster-whisper | 260.9 ms | 401.0 ms | 306.3 s | 512 (2.54%) | 396 / 64 / 52 |

Difference in words, Murmur minus faster-whisper: 95% range -0.96 to -0.32 points, by drawing whole readers again and again.
<!-- end -->

The same with beam 1 for faster-whisper, to see whether that setting is unfair to it:

<!-- counted: dev-clean-2-beam-1 -->
1089 recordings, 26 readers, 122.1 minutes, 20138 words.

| | typical | slowest 5% begin at | all together | words that differ | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 21.3 ms | 46.3 ms | 26.3 s | 382 (1.90%) | 306 / 49 / 27 |
| faster-whisper | 245.3 ms | 318.7 ms | 276.4 s | 507 (2.52%) | 401 / 64 / 42 |

Difference in words, Murmur minus faster-whisper: 95% range -0.96 to -0.26 points, by drawing whole readers again and again.
<!-- end -->

**Long files**: all sentences of a reader joined, for the first six readers of dev-other by name:

<!-- counted: dev-other-joined -->
6 recordings, 6 readers, 54.7 minutes, 8490 words.

| | typical | slowest 5% begin at | all together | words that differ | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 1212.8 ms | 1259.8 ms | 6.7 s | 322 (3.79%) | 256 / 27 / 39 |
| faster-whisper | 11774.0 ms | 15534.6 ms | 67.6 s | 367 (4.32%) | 279 / 43 / 45 |

Difference in words, Murmur minus faster-whisper: 95% range -1.28 to +0.20 points, by drawing whole readers again and again.
<!-- end -->

The same with faster-whisper's own way for long files, batches of 8:

<!-- counted: dev-other-joined-batches -->
6 recordings, 6 readers, 54.7 minutes, 8490 words.

| | typical | slowest 5% begin at | all together | words that differ | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 1085.5 ms | 1120.2 ms | 5.9 s | 322 (3.79%) | 256 / 27 / 39 |
| faster-whisper | 6487.1 ms | 6732.5 ms | 35.7 s | 336 (3.96%) | 275 / 29 / 32 |

Difference in words, Murmur minus faster-whisper: 95% range -0.68 to +0.29 points, by drawing whole readers again and again.
<!-- end -->

Measured like this, Murmur was 11 times as fast as faster-whisper for short files, and 6 to 10 times for
long ones. That is much less than the engine alone reaches: these times also contain opening and decoding
the file, looking for speech, and handing over the text.

These runs used a build of Murmur from shortly before the release, with the model that `murmur setup` gets.

## Only the engine, one phrase at a time

From the samples in memory to the finished text, faster-whisper / Murmur. This is what counts in dictation,
and the best case for Murmur: short phrases, no pauses between them, everything loaded.

<!-- counted: speed -->
| | typical | slowest 5% begin at | times faster, typical | slowest 5% | least of all single runs |
|---|---|---|---|---|---|
| Business calls, 331 phrases | 211.4 / 4.7 ms | 280.8 / 7.5 ms | 44.9 | 37.3 | 26.8 |
| Books read aloud, 33 readers, 368 phrases | 208.7 / 4.4 ms | 259.0 / 6.7 ms | 47.4 | 38.8 | 27.4 |
| Books read aloud, 9 other readers, 390 phrases | 210.1 / 4.3 ms | 254.1 / 6.2 ms | 49.0 | 41.1 | 30.4 |
<!-- end -->

"Slowest 5% begin at": one phrase in twenty took longer. Half of the phrases are shorter than 4 seconds, and
the longest has 15. Whisper always works on a window of 30 seconds, so a short phrase costs it nearly as
much as a long one. That is the main reason why the ratio is so high here, and lower for whole files.

**Words that differ** from what people wrote down (left out, added or replaced). The range shows how far the
difference, Murmur minus faster-whisper, could move with other speakers of the same kind:

<!-- counted: words -->
| | words | faster-whisper | Murmur | difference, 95% range |
|---|---|---|---|---|
| Business calls | 4990 | 695 (13.9%) | 518 (10.4%) | -6.4 to -0.1 points |
| Books read aloud, 33 readers | 4540 | 198 (4.4%) | 138 (3.0%) | -2.1 to -0.7 points |
| Books read aloud, 9 other readers | 4927 | 124 (2.5%) | 102 (2.1%) | -0.9 to +0.1 points |
<!-- end -->

There are only six calls, and in 1 of them Murmur did worse. For the third set the range includes no
difference at all: there we are not sure that Murmur is better.

What kind of differences (replaced / left out / added; other ways to pair the words give slightly
other parts, but the same sum):

<!-- counted: kinds -->
| | faster-whisper | Murmur |
|---|---|---|
| Business calls | 203 / 389 / 103 | 191 / 158 / 169 |
| Books read aloud, 33 readers | 150 / 30 / 18 | 107 / 19 / 12 |
| Books read aloud, 9 other readers | 89 / 18 / 17 | 75 / 17 / 10 |
<!-- end -->

On the calls, faster-whisper leaves out more words (389 against 158), and Murmur adds more (169 against
103). If a word said twice in a row counts once in all texts, 586 and 469 words differ (of 4873): a third of
the gap is gone, because Whisper often leaves out such repeats.

**The first text while somebody speaks**, from the last sound, in the live program, 32 phrases:

<!-- counted: first -->
| | typical | slowest 5% begin at | slowest |
|---|---|---|---|
| faster-whisper, final text | 627.7 ms | 725.2 ms | 728.0 ms |
| Murmur, draft | 4.8 ms | 9.0 ms | 10.1 ms |
<!-- end -->

**Do not read this as a race.** Murmur shows a draft, written while somebody still talks, which may be put
right a moment later: in [an earlier
test](../lab/REPORT.md#20-a-guess-of-the-whole-text-and-captions-december-25) in 6 of 32 phrases, and it was
not counted again. faster-whisper's text is the final one, and about 320 ms of its time is the pause that it
waits for. Murmur's final text waits for that pause too. In [an earlier
version](../lab/REPORT.md#17-after-a-pause-december-25) it came 320 ms after the last sound.

## How it was measured

- **Computer:** one laptop, AMD Ryzen AI 9 HX 370, NVIDIA RTX 5070 Laptop (8 GB), driver 617.42,
  Windows 11, plugged in.
- **The other side:** [faster-whisper](https://github.com/SYSTRAN/faster-whisper) with large-v3-turbo on
  the same card, in float16.
  - For whole files: with its own settings and language English, from its public code of December 21, 2026
    (commit `6195942`, version 1.2.1 with later cures), unchanged.
  - For phrases: beam 1, which is quicker than its default of 5, without time stamps and without text from the
    phrase before. The exact settings are in [`lab/baseline.py`](../lab/baseline.py), and the version is the one in
    [`legacy/faster-whisper`](../legacy/faster-whisper/README.md), with one change of ours that only touches its
    batched mode, which was not used there.
- **Murmur** with the model that `murmur setup` gets, without a list of names.
- **Phrases in turns:** three rounds, without pauses between phrases, both engines loaded and warmed up,
  faster-whisper with at least the same
  priority and also at full processor speed. The times are the middle run of each phrase; the last
  column is the worst of all 3267 single runs.
- **Speech:** calls from [Earnings-22](https://github.com/revdotcom/speech-datasets/tree/main/earnings22)
  and readers from [LibriSpeech](https://www.openslr.org/12). None of these calls or readers was in
  Murmur's further training. We do not know everything that Cohere and OpenAI trained their models on, and
  it may include such public recordings.
- **Cutting:** the voice detector Silero cut the recordings once, before any engine saw them: a pause of 300
  ms ends
  a phrase, 200 ms are added at each side, and no phrase is longer than 15 seconds. All phrases were used.
  Where each
  begins and ends is in [`forecast-phrases.csv`](../lab/results/forecast-phrases.csv).
- **Counting:** the phrases of a recording are joined, cleaned by OpenAI's rules for English, and compared
  word by
  word. Our Rust copy of these rules and OpenAI's own Python package give the same counts on these three sets.
- **A third engine** ran in the same session: an older Murmur, written in Python. It is not in the tables.
- **First text:** recordings played to the live program as a microphone would give them, after 8
  seconds of silence.

## What the numbers do not show

- **Other computers.** They hold for this laptop. Its processor was about 15% busy with other things. On
  a busy one both engines are slower.
- **All of the credit.** Murmur uses another, smaller model. That it gets fewer words wrong is mostly the
  merit of [Cohere Transcribe 2.0 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano),
  on which it is built. Its own further training made a small part: on 20 other calls, 27698 wrong words
  in place of 27920, of 144806.
- **The pause.** The times for phrases do not count the pause that ends a phrase, nor what a card needs to
  wake up
  after a rest.
- **Other kinds of speech.** Murmur's model was trained further on other calls and other readers from the
  same two collections, so other kinds of recordings may turn out differently.
- **Unseen recordings.** Earlier versions of Murmur were compared on the same three sets, so its
  results may be a little flattering. Settings of its drafts were chosen on other parts of the same six
  calls. This
  can change the time, not the words.
- **Every single run.** Shortly before the last two changes, one run of 3267 was only 24.7 times as fast.
- **The last comma.** To be quick, Murmur may choose between two marks or capitals that its model finds
  about as likely. On 2024 phrases, 7 had other words because of that.
- **Silence.** Like all such programs, Murmur can write words where nobody speaks. A guard keeps most of
  them away; [section 16](../lab/REPORT.md#16-honesty-audit-of-the-rust-engine-december-25) and
  [section 19](../lab/REPORT.md#19-hard-names-the-slowest-phrases-and-room-noise-december-25) of the
  report have numbers.

## Other engines

faster-whisper is widely used, but it is not the fastest there is. An [older
measurement](../lab/REPORT.md#15-every-model-plain-and-murmur-rebuilt) of ours, on a busier laptop, had the
same phrases of books and calls (typical times for one phrase, and words that differ, books / calls):

| | typical | words that differ |
|---|---|---|
| faster-whisper, large-v3-turbo | 214-227 / 217-232 ms | 4.4% / 13.9-14.0% |
| [Parakeet Ultra](https://huggingface.co/moondream/parakeet-ultra) | 64-69 / 75-92 ms | 4.4% / 13.0% |
| [Cohere Transcribe 2.0 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano), run with `transformers` | 238 / 356 ms | 3.1% / 10.5% |

The last row is the model that Murmur's comes from. So the few wrong words are the model's merit, and the
speed is the merit of Murmur's engine. These engines were not measured again beside the present version, and
their makers may have quicker ways to run them.

## Measure it yourself

A single file on your computer, in PowerShell, with loading:

```powershell
Measure-Command { murmur transcribe talk.wav --output talk.txt } | Select-Object TotalSeconds
```

For whole files beside faster-whisper: [`check_yourself.py`](evidence.md#speed-and-wrong-words).

For single phrases there is the program that made the tables, `crates/bench`.
[CONTRIBUTING.md](../CONTRIBUTING.md#proving-a-change-on-a-card) shows how to give it recordings of your
own. It is made for work on the engine and is harder to set up.

Other results than these, better or worse, are welcome as an
[issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).
