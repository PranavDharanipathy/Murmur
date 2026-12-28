# Benchmarks

These results were measured on December 27, 2026, on one laptop, in comparison with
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

Loading comes on top. In ten runs on the test laptop, `murmur transcribe` with an 11-second file took between
1.8 and 2.2 seconds from start to end, and almost all of that is loading.

Measured this way, Murmur was 11 times as fast as faster-whisper on short files, and 6 to 10 times as fast on
long ones.

### Short files

This run used all 2864 recordings of LibriSpeech dev-other. faster-whisper ran with its default settings (beam
5).

<!-- counted: dev-other -->
2864 recordings, 33 readers, 307.3 minutes, 50948 words.

| | median | 95% within | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 19.8 ms | 44.7 ms | 70.0 s | 1727 (3.39%) | 1426 / 163 / 138 |
| faster-whisper | 248.5 ms | 330.6 ms | 750.6 s | 2237 (4.39%) | 1675 / 203 / 359 |

Difference in word error, Murmur minus faster-whisper: -1.56 to -0.49 points (95% confidence interval, resampling whole readers).
<!-- end -->

This run used all 1089 recordings of dev-clean-2, a small part of LibriSpeech dev-clean. It is the weaker test
of accuracy, because some of these recordings were used to choose settings for Murmur.

<!-- counted: dev-clean-2 -->
1089 recordings, 26 readers, 122.1 minutes, 20138 words.

| | median | 95% within | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 21.6 ms | 43.7 ms | 26.1 s | 382 (1.90%) | 306 / 49 / 27 |
| faster-whisper | 260.9 ms | 401.0 ms | 306.3 s | 512 (2.54%) | 396 / 64 / 52 |

Difference in word error, Murmur minus faster-whisper: -0.96 to -0.32 points (95% confidence interval, resampling whole readers).
<!-- end -->

The same recordings with beam 1 for faster-whisper, to see how much that setting matters:

<!-- counted: dev-clean-2-beam-1 -->
1089 recordings, 26 readers, 122.1 minutes, 20138 words.

| | median | 95% within | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 21.3 ms | 46.3 ms | 26.3 s | 382 (1.90%) | 306 / 49 / 27 |
| faster-whisper | 245.3 ms | 318.7 ms | 276.4 s | 507 (2.52%) | 401 / 64 / 42 |

Difference in word error, Murmur minus faster-whisper: -0.96 to -0.26 points (95% confidence interval, resampling whole readers).
<!-- end -->

### Long files

LibriSpeech has only short recordings, so these files were made by joining them: each file has all sentences
of one reader, 5 to 10 minutes long. The readers are the first six of dev-other, sorted by name. These are not
natural long recordings.

<!-- counted: dev-other-joined -->
6 files, each made by joining the sentences of one reader, 54.7 minutes, 8490 words.

| | median | slowest | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 1212.8 ms | 1259.8 ms | 6.7 s | 322 (3.79%) | 256 / 27 / 39 |
| faster-whisper | 11774.0 ms | 15534.6 ms | 67.6 s | 367 (4.32%) | 279 / 43 / 45 |

Difference in word error, Murmur minus faster-whisper: -1.28 to +0.20 points (95% confidence interval, resampling whole readers). It includes zero, so these recordings do not show which program makes fewer word errors.
<!-- end -->

The same files, with faster-whisper in its batched mode for long files (batches of 8):

<!-- counted: dev-other-joined-batches -->
6 files, each made by joining the sentences of one reader, 54.7 minutes, 8490 words.

| | median | slowest | total | word errors | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 1085.5 ms | 1120.2 ms | 5.9 s | 322 (3.79%) | 256 / 27 / 39 |
| faster-whisper | 6487.1 ms | 6732.5 ms | 35.7 s | 336 (3.96%) | 275 / 29 / 32 |

Difference in word error, Murmur minus faster-whisper: -0.68 to +0.29 points (95% confidence interval, resampling whole readers). It includes zero, so these recordings do not show which program makes fewer word errors.
<!-- end -->

These two runs do not show faster-whisper at its fastest. In a separate check with the first three of these
files, it took about 8% less time with batches of 16 than with batches of 8, about 10% less with 8-bit weights
(`int8_float16`), and about 17% less with both. Other programs kept the processor busy during that check, and
Murmur was only 3 to 4 times as fast instead of 6: a busy processor slows Murmur down more than
faster-whisper. The raw data of that check is not in the repository.

All runs above used a build of Murmur from shortly before the release, with the model that `murmur setup`
downloads. Its checksum differs from that of the released program. The script normalizes all texts in the same
simple way. It counts a number written in digits as an error, for both programs.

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

- For whole files: default settings with the language set to English, from the unmodified public source code
  of December 21, 2026 (commit `6195942`, version 1.2.1 with later fixes).
- For phrases: beam 1, which is faster than the default of 5, without timestamps and without text from the
  previous phrase. [`lab/baseline.py`](../lab/baseline.py) has the exact settings. It uses the copy in
  [`legacy/faster-whisper`](../legacy/faster-whisper/README.md), which has one local change to the batched
  mode. These runs did not use that mode.

**Murmur.** The model that `murmur setup` downloads, without a list of names.

**Timing of phrases.** The two engines took turns for three rounds, warmed up and without pauses between
phrases. faster-whisper had at least the same priority as Murmur, and also ran at full processor speed. The
tables use the middle of the three runs of each phrase. "Smallest speedup in any run" is the worst of all 3267
single runs.

**Recordings.** The calls are from
[Earnings-22](https://github.com/revdotcom/speech-datasets/tree/main/earnings22) and the books from
[LibriSpeech](https://www.openslr.org/12). None of these calls or readers was used in Murmur's further
training. It is not fully known what Cohere and OpenAI trained their models on, and it may include public
recordings like these.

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
  slower, and Murmur loses more of its lead: see the check under [Long files](#long-files).
- **Most of the accuracy comes from the model, not from Murmur.** Murmur uses a smaller model than
  faster-whisper, based on [Cohere Transcribe 2.0
  Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano). The further training for Murmur helped
  only a little: on 20 other calls it reduced the word errors from 27920 to 27698, out of 144806 words.
- **Other kinds of speech may turn out differently.** The further training used other calls and other readers
  from the same two collections. For LibriSpeech that was the part train-other-500.
- **The test recordings were not new to the project.** Earlier versions of Murmur were compared on them, so
  the results may be slightly too good. Some settings for drafts were chosen on other parts of the same six
  calls. That can affect the speed, but not the words.
- **Pauses are not included.** The times for phrases leave out the pause that ends a phrase, and the time a
  card needs to wake up after a rest.
- **Single runs vary.** In a run shortly before the last two changes, the smallest speedup was 24.7.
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
