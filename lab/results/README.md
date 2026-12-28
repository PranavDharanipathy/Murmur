# Results

The raw data behind the published numbers. `python lab/recount.py` rebuilds the tables on the pages from
these files, and fails if a page says something else. It also prints what it does not check.

## Whole files, timed from outside

Made on December 28, 2026 with [`check_yourself.py`](../check_yourself.py) and Murmur 0.1.0, in the folder
`check-yourself`. `python lab/check_yourself.py --recount FILE` prints the table for one of them.

| file | contents |
|---|---|
| `PLAN.md` | the plan for the runs with test-clean, committed before they were made |
| `summary.md` | the computer, the settings, and the checksums of the programs and models |
| `test-clean.csv` | all 2620 recordings of LibriSpeech test-clean, faster-whisper with its default settings |
| `test-clean-joined.csv` | the same, with all sentences of a reader joined into one file |
| `test-clean-joined-quickest.csv` | the joined files, faster-whisper with beam 1, batches of 32 and int8_float16 |
| `dev-other.csv` | all 2864 recordings of LibriSpeech dev-other, default settings |
| `dev-other-beam-1.csv` | the same recordings, faster-whisper with beam 1 and int8_float16 |
| `dev-other-joined.csv` | the first six readers of dev-other, sorted by name, joined. Default settings |
| `dev-other-joined-quickest.csv` | the same files with the quickest settings |

Next to that folder:

| file | contents |
|---|---|
| `settings.csv` | the search for the quickest settings, on the joined files of dev-other |
| `loading.csv` | the time from starting a program to the text of an 11-second file |
| `load.csv` | for each part of a run: how much of the processor other programs used |
| `openai-normalizer.csv` | the word errors with test-clean, counted with the rules of the package `openai-whisper` 20250625 |

## Network connections

`connections.txt` is the output of [`watch_connections.py`](../watch_connections.py), see [the
evidence](../../docs/evidence.md#watch-its-connections).

## The engine alone, one phrase at a time

Made on December 27, 2026, see [section 21](../REPORT.md#21-drafts-from-several-guesses-december-27) of the
report.

| file | contents |
|---|---|
| `forecast-benchmark.csv` | the time for each phrase in each of three runs |
| `forecast-phrases.csv` | which recording each phrase comes from, and where it starts and ends |
| `forecast-words.csv` | for each recording: the number of words, and how many were replaced, left out and added. In the columns ending in `once`, a word said twice in a row counts once, in all three texts |
| `forecast-librispeech-texts.csv` | for the books: the sentences used, the correct text and both transcripts (`/` between phrases). `cleaned` is the text after OpenAI's normalizer, from the package `openai-whisper` 20250625 |
| `forecast-live.csv` | the time from the last sound to the first text in the live program, which got the recordings at normal speed, after 8 seconds of silence |

The three sets are called `unscripted` (business calls), `other` (LibriSpeech dev-other, 33 readers) and
`final3` (LibriSpeech dev-clean, 9 readers). The calls come from Earnings-22. Their audio and words are not
published here, only their numbers in that collection and the counts. About five minutes of each call were
used: `speech-sets.txt` says where each part begins, and `start_s` counts from there.

## Data for sections 16 to 20 of the report

These versions have been replaced, but the report still refers to them.

| file | section |
|---|---|
| `audit-race.csv` | 16 |
| `pause-live.csv`, `pause-engine.csv` | 17 |
| `instant-live.csv` | 18 |
| `parts-benchmark.csv` | 19 |
| `guess-benchmark.csv`, `guess-live.csv` | 20 |

Everything older is in [lab/archive](../archive/README.md).

## Credit

The sentences come from [LibriSpeech](https://www.openslr.org/12) by V. Panayotov, G. Chen, D. Povey and S.
Khudanpur, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The transcripts by the two programs were
added.
