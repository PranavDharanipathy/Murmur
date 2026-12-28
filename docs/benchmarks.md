# Benchmarks

These results were measured on December 27 and 28, 2026, on one laptop, in comparison with
[faster-whisper](https://github.com/SYSTRAN/faster-whisper) and its model large-v3-turbo. The [raw
data](../lab/results/README.md) is in the repository. `python lab/recount.py` rebuilds every table on this page
from it, except the one under [Other engines](#other-engines), and checks a few of the sentences. You can also
[run the comparison yourself](evidence.md#speed-and-word-errors).

In all tables:

- "Median" is the middle value: half of the files or phrases took less time, and half took more.
- "95% within" means that 95% of the files or phrases took no longer than this. One in twenty took longer.
- "Word errors" are the words that were replaced, left out or added, compared with a transcript made by
  people.

## Whole files

[`check_yourself.py`](../lab/check_yourself.py) starts `murmur.exe` the way a user would, and measures how
long it takes until each text arrives. The time includes opening and decoding the file, finding speech and
transcribing it. It does not include loading the model. Both programs got the same files and took turns, after
every 100 short files or every long one.

In each turn both programs get the first file twice, and only the second time counts. A turn has one long file,
so every long file is given twice. For Murmur this makes little difference: in a separate check, whose raw data
is not published, it took 8.4 to 8.6 seconds for the first pass over the six joined files of dev-other, and 8.4
to 8.9 seconds for the second. This was not checked for faster-whisper.

Measured this way, Murmur was 7.7 times as fast as faster-whisper on short files, and 3.2 to 7.2 times as fast
on long ones, depending on the settings of faster-whisper. These are ratios of the total times.

The recordings are LibriSpeech test-clean: audiobooks, read clearly. Nothing in this project had used them
before, neither for training nor for choosing settings nor for earlier measurements. They were measured once,
with the finished program. The [plan](../lab/results/check-yourself/PLAN.md) was committed before that, and
said that the result would be published whatever it was. It is not fully known what Cohere and OpenAI trained
their models on, so nobody can say whether the original models had seen these books, or other public
recordings used on this page.

### Short files

This run used all 2620 recordings of LibriSpeech test-clean. faster-whisper ran with its default settings (beam
5).

<!-- counted: test-clean -->
2620 recordings, 40 readers, 324.2 minutes, 52576 words.

| | median | 95% within | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 28.4 ms | 71.9 ms | 90.0 s | 952 (1.81%) | 767 / 105 / 80 |
| faster-whisper | 253.2 ms | 347.4 ms | 693.2 s | 1151 (2.19%) | 912 / 155 / 84 |

Difference in word error, Murmur minus faster-whisper: -0.55 to -0.19 points (95% confidence interval, resampling whole readers).
<!-- end -->

Murmur did not do better on every reader: on 11 of the 40 it made more word errors than faster-whisper.

### Long files

LibriSpeech has only short recordings, so these files were made by joining them: each file has all sentences
of one reader, about 8 minutes. These are not natural long recordings. First with the default settings of
faster-whisper:

<!-- counted: test-clean-joined -->
40 files, each made by joining the sentences of one reader, 324.2 minutes, 52576 words.

| | median | 95% within | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 1317.3 ms | 1525.5 ms | 51.9 s | 936 (1.78%) | 758 / 90 / 88 |
| faster-whisper | 8980.3 ms | 12637.0 ms | 371.8 s | 1716 (3.26%) | 846 / 300 / 570 |

Difference in word error, Murmur minus faster-whisper: -2.50 to -0.75 points (95% confidence interval, resampling whole readers).
<!-- end -->

In three of the 40 files faster-whisper wrote a long passage that nobody said, of 66 to 157 words. These three
passages are 352 of its 570 added words. When faster-whisper doubts its own text, it tries again with some
randomness, so another run can have more or fewer of them.

The same files, with the quickest settings that were found: beam 1, batches of 32 and 8-bit weights
(`int8_float16`). For long files these are clearly the better choice, also for the word errors:

<!-- counted: test-clean-joined-quickest -->
40 files, each made by joining the sentences of one reader, 324.2 minutes, 52576 words.

| | median | 95% within | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 1196.5 ms | 1494.9 ms | 50.5 s | 936 (1.78%) | 758 / 90 / 88 |
| faster-whisper | 4054.0 ms | 4378.2 ms | 162.2 s | 1103 (2.10%) | 856 / 151 / 96 |

Difference in word error, Murmur minus faster-whisper: -0.52 to -0.13 points (95% confidence interval, resampling whole readers).
<!-- end -->

The settings were [chosen](../lab/results/settings.csv) on six files of dev-other, out of 15 combinations.
Smaller batches were nearly as quick: with 8-bit weights and beam 1, batches of 8 took about 30 seconds instead
of 29.

### Another way of counting

The script normalizes all texts in the same simple way. It counts a number written in digits as an error, for
both programs. Counted with the rules of OpenAI's Whisper instead, both make fewer errors, and Murmur's lead
is a little smaller:

<!-- counted: openai -->
| | words | faster-whisper | Murmur |
|---|---|---|---|
| short files, default settings | 53027 | 994 (1.87%) | 861 (1.62%) |
| joined files, default settings | 53027 | 1592 (3.00%) | 843 (1.59%) |
| joined files, quickest settings | 53027 | 936 (1.77%) | 843 (1.59%) |
<!-- end -->

### Harder recordings

LibriSpeech dev-other has speech that is harder to recognize. These runs are less independent, because earlier
versions of Murmur were compared on some of these recordings. This run used all 2864 recordings of LibriSpeech
dev-other, with the default settings of faster-whisper:

<!-- counted: dev-other -->
2864 recordings, 33 readers, 307.3 minutes, 50948 words.

| | median | 95% within | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 27.6 ms | 72.1 ms | 97.9 s | 1727 (3.39%) | 1426 / 163 / 138 |
| faster-whisper | 247.0 ms | 333.0 ms | 746.3 s | 2061 (4.05%) | 1675 / 203 / 183 |

Difference in word error, Murmur minus faster-whisper: -0.99 to -0.35 points (95% confidence interval, resampling whole readers).
<!-- end -->

The same with beam 1 and 8-bit weights, to see how much the settings matter for short files. faster-whisper
took about 18% less time, although some of that may be because the processor was less busy:

<!-- counted: dev-other-beam-1 -->
2864 recordings, 33 readers, 307.3 minutes, 50948 words.

| | median | 95% within | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 24.4 ms | 54.1 ms | 80.3 s | 1727 (3.39%) | 1426 / 163 / 138 |
| faster-whisper | 202.5 ms | 269.4 ms | 615.2 s | 2220 (4.36%) | 1738 / 220 / 262 |

Difference in word error, Murmur minus faster-whisper: -1.38 to -0.63 points (95% confidence interval, resampling whole readers).
<!-- end -->

The first six readers, sorted by name, joined into one file each. Default settings:

<!-- counted: dev-other-joined -->
6 files, each made by joining the sentences of one reader, 54.7 minutes, 8490 words.

| | median | slowest | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 1852.7 ms | 2107.0 ms | 10.3 s | 322 (3.79%) | 256 / 27 / 39 |
| faster-whisper | 11219.7 ms | 14253.0 ms | 64.3 s | 429 (5.05%) | 279 / 43 / 107 |

Difference in word error, Murmur minus faster-whisper: -2.96 to +0.20 points (95% confidence interval, resampling whole readers). It includes zero, so these recordings do not show which program makes fewer word errors.
<!-- end -->

And the quickest settings:

<!-- counted: dev-other-joined-quickest -->
6 files, each made by joining the sentences of one reader, 54.7 minutes, 8490 words.

| | median | slowest | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 2059.0 ms | 3555.3 ms | 13.7 s | 322 (3.79%) | 256 / 27 / 39 |
| faster-whisper | 5606.1 ms | 6609.3 ms | 31.6 s | 347 (4.09%) | 285 / 29 / 33 |

Difference in word error, Murmur minus faster-whisper: -0.99 to +0.22 points (95% confidence interval, resampling whole readers). It includes zero, so these recordings do not show which program makes fewer word errors.
<!-- end -->

In this last run other programs used more than half of the processor, and Murmur was only 2.3 times as fast. On
average they used 32% of it during the first of these four runs, 7% during the second and 19% during the third.

### Loading

Loading comes on top of all these times. In ten runs with the models already in Windows' file cache it took
1.5 to 1.7 seconds from starting Murmur to the text of an 11-second file, and 3.4 to 3.6 seconds for
faster-whisper, started from a small Python script. The first start after a while took longer: 4.6 seconds
for Murmur and 7.6 for faster-whisper.

### How busy the computer was

The laptop is shared with other programs, and a busy processor slows Murmur down more than faster-whisper. On
average, other programs used 28% of the processor during the short files of test-clean, 11% during the long
files with default settings, and 5% during those with the quickest settings.
[`load.csv`](../lab/results/load.csv) has the numbers for each part.

## The engine alone, one phrase at a time

This is the time from the samples in memory to the finished text, which is what matters for dictation. It is
also the best case for Murmur: the phrases are short, follow each other without a pause, and everything is
already loaded. Times are given as faster-whisper / Murmur.

<!-- counted: speed -->
| | median | 95% within | speedup, median | speedup, 95% | smallest speedup in any run |
|---|---|---|---|---|---|
| Business calls, 331 phrases | 211.4 / 4.7 ms | 280.8 / 7.5 ms | 44.9 | 37.3 | 26.8 |
| Books read aloud, 33 readers, 368 phrases | 208.7 / 4.4 ms | 259.0 / 6.7 ms | 47.4 | 38.8 | 27.4 |
| Books read aloud, 9 other readers, 390 phrases | 210.1 / 4.3 ms | 254.1 / 6.2 ms | 49.0 | 41.1 | 30.4 |
<!-- end -->

Half of the phrases are shorter than 4 seconds, and the longest is 15 seconds. Whisper always processes a
window of 30 seconds, so a short phrase takes it almost as long as a long one. This is the main reason why the
difference is so much larger here than for whole files.

### Word errors

<!-- counted: words -->
| | words | faster-whisper | Murmur | difference (95% interval) |
|---|---|---|---|---|
| Business calls | 4990 | 695 (13.9%) | 518 (10.4%) | -6.4 to -0.1 points |
| Books read aloud, 33 readers | 4540 | 198 (4.4%) | 138 (3.0%) | -2.1 to -0.7 points |
| Books read aloud, 9 other readers | 4927 | 124 (2.5%) | 102 (2.1%) | -0.9 to +0.1 points |
<!-- end -->

The last column shows how much the difference (Murmur minus faster-whisper) could vary with other speakers of
the same kind. There are only 6 business calls, and Murmur did worse on 1 of them. For the third set the
interval includes zero, so that result does not show that Murmur is more accurate there.

The errors by type (replaced / left out / added). Other ways of aligning the words give slightly different
parts but the same total:

<!-- counted: kinds -->
| | faster-whisper | Murmur |
|---|---|---|
| Business calls | 203 / 389 / 103 | 191 / 158 / 169 |
| Books read aloud, 33 readers | 150 / 30 / 18 | 107 / 19 / 12 |
| Books read aloud, 9 other readers | 89 / 18 / 17 | 75 / 17 / 10 |
<!-- end -->

On the calls, faster-whisper leaves out more words (389 against 158), and Murmur adds more (169 against 103).
Part of this is that Whisper often leaves out words that a speaker repeats. If a word said twice in a row is
counted once in all texts, the errors fall to 586 and 469 of 4873 words, and the gap shrinks by a third.

### Time to the first text in dictation

This is the time from the last sound to the first text on the screen, for 32 phrases. The recordings were
played to the live program at normal speed, as a microphone would deliver them, after 8 seconds of silence:

<!-- counted: first -->
| | median | 95% within | slowest |
|---|---|---|---|
| faster-whisper, final text | 627.7 ms | 725.2 ms | 728.0 ms |
| Murmur, first draft | 4.8 ms | 9.0 ms | 10.1 ms |
<!-- end -->

These two numbers measure different things. Murmur shows a draft that it writes while you are still speaking
and may correct a moment later. In [an earlier
version](../lab/REPORT.md#20-a-guess-of-the-whole-text-and-captions-december-25) this happened for 6 of 32
phrases; it has not been counted again. faster-whisper's text is the final one, and about 320 ms of its time
is the pause that it waits for. Murmur's final text waits for that pause too: in [an earlier
version](../lab/REPORT.md#17-after-a-pause-december-25) it came 320 ms after the last sound.

## Method

**Computer.** One laptop with an AMD Ryzen AI 9 HX 370, an NVIDIA RTX 5070 Laptop (8 GB) with driver 617.42,
and Windows 11, plugged in. Its processor was about 15% busy with other programs during the phrase tests.

**faster-whisper.** large-v3-turbo on the same card, in float16.

- For whole files: the language set to English and the settings named above each table, from the unmodified
  public source code of December 21, 2026 (commit `6195942`, version 1.2.1 with later fixes). Murmur's engine
  asks Windows for full processor speed and a higher priority. The script asks for the same for
  faster-whisper, which does not do it by itself. This made faster-whisper about 6% quicker on short files.
- For phrases: beam 1, which is faster than the default of 5, without timestamps and without text from the
  previous phrase. [`lab/baseline.py`](../lab/baseline.py) has the exact settings. It uses the copy in
  [`legacy/faster-whisper`](../legacy/faster-whisper/README.md), which has one local change to the batched
  mode. These runs did not use that mode.

**Murmur.** The model that `murmur setup` downloads, without a list of names. The whole files were measured
with version 0.1.0, built on the test laptop. [Its checksum](../lab/results/check-yourself/summary.md) is
probably not that of the released file, which GitHub builds. After these measurements only messages of the
program were changed, such as the help text. The measured program and one built after the changes wrote
identical texts for all 2864 recordings of dev-other, and for the same recordings joined into 33 long files.
The phrases were measured with an earlier build.

**Timing of phrases.** The two engines took turns for three rounds, warmed up and without pauses between
phrases. faster-whisper had at least the same priority as Murmur, and also ran at full processor speed. The
tables use the middle of the three runs of each phrase. "Smallest speedup in any run" is the worst of all 3267
single runs.

**Recordings.** The calls are from
[Earnings-22](https://github.com/revdotcom/speech-datasets/tree/main/earnings22) and the books from
[LibriSpeech](https://www.openslr.org/12). None of these calls or readers was used in Murmur's further
training. The original models may have seen them: see [above](#whole-files).

**Cutting into phrases.** The voice detector Silero cut the recordings once, before either engine saw them. A
pause of 300 ms ends a phrase, 200 ms are added on each side, and no phrase is longer than 15 seconds. All
phrases were used, and [`forecast-phrases.csv`](../lab/results/forecast-phrases.csv) lists where each one
starts and ends.

**Counting word errors.** The phrases of a recording are joined, normalized with OpenAI's rules for English,
and compared word by word. The Rust version of these rules in this repository and OpenAI's own Python package
give the same counts on these three sets.

An older version of Murmur, written in Python, ran in the same session as a third engine. It is not in the
tables.

## Caveats

- **Only one computer was tested.** Times on yours will be different. On a busy computer both programs are
  slower, and Murmur loses more of its lead: see [above](#how-busy-the-computer-was).
- **Most of the accuracy comes from the model, not from Murmur.** Murmur uses a smaller model than
  faster-whisper, based on [Cohere Transcribe 2.0
  Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano). The further training for Murmur helped
  only a little: on 20 other calls it reduced the word errors from 27920 to 27698, out of 144806 words.
- **Other kinds of speech may turn out differently.** The further training used other calls and other readers
  from the same two collections. For LibriSpeech that was the part train-other-500.
- **Only test-clean was new to the project.** Earlier versions of Murmur were compared on the recordings of
  the phrase tests and on part of dev-other, so those results may be slightly too good. Some settings for
  drafts were chosen on other parts of the same six calls. That can affect the speed, but not the words.
- **Pauses are not included.** The times for phrases leave out the pause that ends a phrase, and the time a
  card needs to wake up after a rest.
- **Single runs vary.** For the phrases, the smallest speedup was 24.7 in a run shortly before the last two
  changes. For the six long files of dev-other Murmur took 6.7 seconds one day and 10.3 the next. An older
  build was as slow on the second day, so the program was not the reason.
- **Punctuation can differ slightly from the model's own output.** To save time, Murmur may choose between two
  punctuation marks or capitalizations that the model finds about equally likely. Out of 2024 phrases, 7 had
  different words because of this.
- **Murmur can write words where nobody speaks**, like other programs of this kind. A filter removes most of
  them. Sections [16](../lab/REPORT.md#16-a-check-of-the-rust-engine-december-25) and
  [19](../lab/REPORT.md#19-hard-names-the-slowest-phrases-and-room-noise-december-25) of the lab report have
  numbers.

## Other engines

faster-whisper is widely used, but it is not the fastest engine. An [older
measurement](../lab/REPORT.md#15-every-model-plain-and-murmur-rebuilt) on the same laptop, which was busier
then, used the same phrases. The table shows the median time for one phrase and the word errors, for books /
calls:

| | median time | word errors |
|---|---|---|
| faster-whisper, large-v3-turbo | 214-227 / 217-232 ms | 4.4% / 13.9-14.0% |
| [Parakeet Ultra](https://huggingface.co/moondream/parakeet-ultra) | 64-69 / 75-92 ms | 4.4% / 13.0% |
| [Cohere Transcribe 2.0 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano), run with `transformers` | 238 / 356 ms | 3.1% / 10.5% |

The last row is the model that Murmur is based on. It shows that the accuracy comes from the model and the
speed from Murmur's engine. These engines have not been compared with the current version of Murmur, and there
may be faster ways to run them.

## Measure it yourself

To time one file on your computer, including loading the model:

```powershell
Measure-Command { murmur transcribe talk.wav --output talk.txt } | Select-Object TotalSeconds
```

To compare whole files with faster-whisper, use [`check_yourself.py`](evidence.md#speed-and-word-errors). The
program behind the phrase tables is `crates/bench`. It is meant for work on the engine and takes more effort
to set up. [CONTRIBUTING.md](../CONTRIBUTING.md#testing-the-engine-on-a-card) explains how to give it your own
recordings.

If your results differ, better or worse, please [open an
issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).
