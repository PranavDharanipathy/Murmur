# Results

Raw data of measurements. `python lab/recount.py` counts the published tables again from the files of the
first two lists, and fails if a page says something else.

**One phrase at a time, inside the engines** (December 27, 2026, [section 21](../REPORT.md#21-drafts-from-several-guesses-december-27)):

| file | what is in it |
|---|---|
| `forecast-benchmark.csv` | the time of each phrase in each of three runs |
| `forecast-phrases.csv` | the recording of each phrase, and its first and last second there |
| `forecast-words.csv` | for each recording: words, and how many were replaced, left out and added. The columns ending in `once` count again after a word said twice in a row was reduced to one, in all three texts |
| `forecast-librispeech-texts.csv` | for the books: which sentences were used, the right text, and both texts (`/` between phrases). `cleaned` is after OpenAI's clean-up, the package `openai-whisper` 20250625 |
| `forecast-live.csv` | from the last sound to the first text in the live program |

`unscripted` are the business calls, `other` the first set of books (LibriSpeech dev-other), `final3` the
second one (from dev-clean). The calls are from Earnings-22. Their recordings and words are not published
here, only their numbers there and the counts. Each is a part of about five minutes; `speech-sets.txt` says
from which minute on, and `start_s` counts from there.

**Whole files, with a clock outside** (December 27, 2026), made with
[`check_yourself.py`](../check_yourself.py), in the folder `check-yourself`:

| file | what is in it |
|---|---|
| `dev-other.csv` | all 2864 sentences of LibriSpeech dev-other, faster-whisper with its own beam of 5 |
| `dev-clean-2.csv` | all 1089 sentences of dev-clean-2, a small part of LibriSpeech dev-clean, the same way |
| `dev-clean-2-beam-1.csv` | the same with beam 1 |
| `dev-other-joined.csv` | the first six readers of dev-other, one long file each |
| `dev-other-joined-batches.csv` | the same, faster-whisper with batches of 8 |

`python lab/check_yourself.py --recount FILE` prints the table of such a file.

**All other files** belong to older versions, most of them to programs that are gone, and are named in the
older sections of [the report](../REPORT.md). Nothing on the pages rests on them, except where a page names
its section.

The sentences come from [LibriSpeech](https://www.openslr.org/12) by V. Panayotov, G. Chen, D. Povey and
S. Khudanpur, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The texts of the two programs were
added.
