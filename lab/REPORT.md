# Lab report

The measurements behind Murmur, in the order they were made, from December 22 to 28, 2026.

**Current results: [section 22](#22-whole-files-and-one-run-on-unseen-recordings-december-28) for whole files and
[section 21](#21-drafts-from-several-guesses-december-27) for single phrases.** On whole files it was 3.2 to 7.7
times as fast as faster-whisper large-v3-turbo, with both loaded. On short phrases, one at a time, Murmur was
45 to 49 times as fast (median time). [docs/benchmarks.md](../docs/benchmarks.md) explains the tables. The raw
data for sections 16 to 22 is in [lab/results](results/README.md).

- Sections 1 to 15 are history. They describe earlier versions whose programs are only in the git history, so their
  commands no longer work, and most of their data is in [lab/archive](archive/README.md).
- Sections 16 to 20 describe earlier versions of the present engine. Section 16 corrects speed claims made
  before it.

Hardware: AMD Ryzen AI 9 HX 370 (12 cores), 31 GB RAM, NVIDIA RTX 5070 Laptop (8 GB, 55 W limit), driver 617.42, Windows 11, plugged in, Performance power mode.
Software: Python 3.12.14, faster-whisper at 6195942, CTranslate2 4.9.4, openai-whisper 20250625, PyTorch 2.11.0+cu128, sherpa-onnx 2.0.4+cuda12.cudnn9. 12 CPU threads for every engine.
Speech: Mini LibriSpeech dev-clean-2 (CC BY 4.0). Tuning: 10.8 min, 5 speakers. Final: 20.9 min, 9 other speakers, 309 phrases.

## 1. Tests

| Code | Device | Result |
|---|---|---|
| Untouched | GPU chosen automatically, CUDA 12 libraries missing | 8 pass, 12 fail (`cublas64_12.dll` not found), 1 download test timed out at 60 s. In a plain run the next model load hangs |
| Untouched | CPU | 21 of 21 pass |
| Untouched | GPU with libraries | 19 of 21 pass |
| With the fix | CPU | 22 of 22 pass |
| With the fix | GPU | 20 of 22 pass, the same 2 failures |

The 2 GPU failures: `test_cliptimestamps_segments` (tiny drops punctuation) and `test_monotonic_timestamps` (a word ends 0.24 s after its segment, in sequential mode).

## 2. Word splitting bug

Real. In batched multilingual mode, words were split by the first language. `hotwords.mp3` is English, not Japanese, so detection was overridden for the Japanese check. The reverse case needs no override (small model).

| Case | Before | After |
|---|---|---|
| Chunk decoded as Japanese after English (tiny) | 1 "word" of 23 characters | 22 words, longest 2 |
| Same (small) | 1 "word" of 16 characters | 13 words, longest 3 |
| English chunk, pipeline starting in Japanese (small) | `Conf`, `U`, `i` | `ConfUi` |

Not fixed: `align` still gets the first language's token for the whole batch. Not tested: real Japanese speech.

## 3. faster-whisper against openai-whisper, whole recordings, beam 5

GPU, final speakers, best of 3:

| Model | openai fp16 | faster-whisper fp16 | batched fp16 | Word error (same order) | GPU MB (same order) |
|---|---|---|---|---|---|
| tiny | 51.0 s | 10.7 s (4.8x) | 5.0 s (10.2x) | 5.87 / 5.96 / 5.93% | 1138 / 286 / 478 |
| small | 96.0 s | 29.0 s (3.3x) | 10.6 s (9.0x) | 3.12 / 3.15 / 2.72% | 2377 / 1442 / 1183 |
| large-v3-turbo | 85.3 s | 22.2 s (3.8x) | 15.2 s (5.6x) | 1.78 / 1.78 / 1.49% | 6019 / 2014 / 2622 |

CPU, tuning speakers, one pass:

| Model | openai fp32 | faster-whisper fp32 | int8 | batched int8 | Word error (same order) | RAM MB (same order) |
|---|---|---|---|---|---|---|
| tiny | 71.0 s | 22.6 s (3.1x) | 14.3 s (5.0x) | 12.3 s (5.8x) | 7.04 / 7.04 / 6.98 / 6.37% | 979 / 425 / 326 / 640 |
| small | 370.0 s | 115.3 s (3.2x) | 71.5 s (5.2x) | 53.3 s (6.9x) | 3.63 / 3.63 / 3.13 / 3.46% | 2018 / 1256 / 756 / 1251 |

int8_float16 was not faster than float16 one by one, except turbo at beam 5 (21.3 against 22.2 s, within noise).

## 4. One phrase at a time, GPU, final speakers

| Engine | Median | Slowest 5% | Word error | Names | GPU MB |
|---|---|---|---|---|---|
| faster-whisper turbo, greedy | 219 ms | 267 ms | 2.12% | 48/66 | 2363 |
| Murmur (ACFT turbo, short window), greedy, two runs | 48-51 ms | 107-118 ms | 2.15% | 46/66 | 2241-2635 |
| Murmur, pieces from 5 s while talking, beam 5 (simulated delay) | 41 ms | 74 ms | 2.84% | 45/66 | 2110 |
| Parakeet v2, full-precision encoder | 136 ms | 187 ms | 1.92% | 52/66 | 3715 |
| Parakeet v2 int8, CPU | 343 ms | 717 ms | 1.78% | 50/66 | - |

Runs vary: Murmur's median was 45 to 62 ms across the evening. Differences of a few tenths of a point in word error are a handful of words and may be chance.
Goal (4x on median and slowest 5%, fewer word errors): not met. Sections 7 and 8 have later versions.

## 5. Names, final set, exact spelling

| Engine, beam 5 | Hard names, synthetic voices | Names in human speech | Listed names nobody said |
|---|---|---|---|
| faster-whisper, no list | 28/48 | 49/66 | 0 |
| faster-whisper, list | 40/48 | 64/66 | 1 |
| Murmur, no list | 28/48 | 46/66 | 0 |
| Murmur, list | 40/48 | 64/66 | 3 |
| Parakeet, no list | 26/48 | 52/66 | 0 |

In human speech the list lowered faster-whisper's word error (2.09 to 1.63%) but raised Murmur's (2.29 to 2.66%).

## 6. Experiments

`lab/archive/experiments.jsonl` holds every plan, result, failure and aborted round.

## 7. Rounds 5 to 7, December 23

New versions: overlapping windows (`murmur_stitch.py`), names matched by sound after transcription (`sound_names.py`), and Parakeet as a second opinion for doubtful phrases (`murmur_second.py`). Delays with windows are simulated from recordings. All on the GPU, greedy, 309 phrases from the final speakers.

| No names list | Median | Slowest 5% | Word error |
|---|---|---|---|
| faster-whisper, two sessions | 221-223 ms | 269-286 ms | 2.12% |
| Murmur, 4 s windows, two sessions | 47-50 ms (4.5-4.8x) | 68-69 ms (3.9-4.1x) | 2.52% |
| Murmur, Parakeet for doubtful phrases | 66 ms (3.3x) | 231 ms (1.2x) | 2.00% |
| Same with 4 s windows | 56 ms (3.9x) | 253 ms (1.1x) | 2.21% |

| Same names list for all | Median | Slowest 5% | Word error | Names |
|---|---|---|---|---|
| faster-whisper | 226-229 ms | 275-285 ms | 1.80% | 63/66 |
| Murmur, 4 s windows, list as context and by sound | 57 ms (4.0x) | 93 ms (3.0x) | 2.29% | 63/66 |
| Murmur, 5 s windows, list both ways | 60 ms (3.8x) | 99 ms (2.8x) | 2.15% | 63/66 |

| Hard names, synthetic voices, same list | Median | Slowest 5% | Word error | Names |
|---|---|---|---|---|
| faster-whisper | 223-231 ms | 238-244 ms | 1.93% | 40/48 |
| Murmur, 4 s windows, list both ways | 57 ms (4.1x) | 66 ms (3.7x) | 0.97% | 44/48 |

On the tuning speakers, 5 s windows with the list beat faster-whisper (1.40 against 1.62%). That did not hold on the final speakers. The final speakers have now been used for several rounds, so the next round needs new ones.

## 8. Round 8, December 23: fresh speakers and pronunciations

Settings were chosen on the 14 speakers used before. The 12 fresh speakers (28.7 min, 396 phrases, 4630 words after normalizing) were used once. For phrases longer than one window the delay is simulated from recordings; for shorter ones it is measured.

| 12 fresh speakers | Median | Slowest 5% | Word error | Names |
|---|---|---|---|---|
| faster-whisper, no list | 280 ms* | 376 ms* | 2.48% | 94/124 |
| Murmur, 5 s windows every 1.5 s, no list | 45 ms | 68 ms | 2.53% | 92/124 |
| faster-whisper, list as context | 221 ms | 273 ms | 1.94% | 110/124 |
| Murmur, 6 s windows every 2 s, list by sound (round winner) | 51 ms (4.3x) | 87 ms (3.1x) | 2.35% | 106/124 |

*This run was unusually slow. Against the 221 and 273 ms of the other run, Murmur without a list is 5.0x and 4.0x faster.

| Hard names, synthetic voices | Median | Slowest 5% | Word error | Names |
|---|---|---|---|---|
| faster-whisper, list as context | 219 ms | 231 ms | 1.93% | 40/48 |
| Murmur, list by sound, with pronunciations | 42 ms (5.2x) | 49 ms (4.7x) | 0.48% | 46/48 |
| Murmur, list as context and by sound, with pronunciations | 44 ms (4.9x) | 54 ms (4.3x) | 0.00% | 48/48 |

The hard-names test favours Murmur in one way: the pronunciations it is given describe the same sounds the synthetic voices were told to make, and faster-whisper has no such feature.

Studies on the 14 used speakers (`lab/archive/study-pair.txt`): blending ACFT and stock weights, and running both, did not help. ACFT alone makes 117 errors on whole phrases, stock turbo with its full window 116.

## 9. Round 9, December 23: re-checking likely names

Murmur writes the phrase without the list, and writes it a second time only if a word sounds like a listed name, with just those names as context (`murmur_recheck.py`). Same names list for both engines.

| | Median | Slowest 5% | Word error | Names | Listed names nobody said |
|---|---|---|---|---|---|
| Unused speech, faster-whisper | 285 ms* | 368 ms* | 2.27% | 91/102 | 3 |
| Unused speech, Murmur, 6 s windows | 55 ms | 128 ms | 2.23% | 99/102 | 4 |
| Hard names, faster-whisper | 223 ms | 235 ms | 1.93% | 40/48 | 0 |
| Hard names, Murmur | 44 ms (5.1x) | 68 ms (3.4x) | 0.48% | 46/48 | 0 |

*Slower than usual (221 and 273 ms in the round 8 run). Against those, Murmur is about 4.0x and 2.1x faster. "Unused speech" is 30 minutes from 9 of round 8's 12 speakers. The word error gap is about 2 words in 4927.

## 10. Round 10, December 23: TheWhisper

[TheWhisper large-v3-turbo](https://huggingface.co/TheStageAI/thewhisper-large-v3-turbo) by TheStage AI (CC BY 4.0) is a retrained turbo. The rule was to stop unless it made at least 10% fewer word errors than stock turbo in plain faster-whisper (greedy, 30 s windows, 14 used speakers, 5283 words). It made 2.29% against 2.27%, at the same speed, so the round stopped at its first step. The new speech sets (`other`, `unscripted`) were not used.

## 11. Busy computer, December 23

134 phrases, no names list, milliseconds for typical / slowest 5% (two passes unless noted). Murmur's long-phrase delays are simulated.

| Load | faster-whisper | Murmur (5 s windows) | Multiple |
|---|---|---|---|
| idle | 216-218 / 265-273 | 49 / 69-70 | 4.4-4.5x / 3.8-3.9x |
| processor full | 242-315 / 319-455 | 62-84 / 91-152 | 3.8-3.9x / 3.0-3.5x |
| graphics card busy | 524-533 / 704-742 | 159-196 / 258-322 | 2.7-3.3x / 2.3-2.7x |
| both (one pass) | 588 / 824 | 199 / 357 | 3.0x / 2.3x |

The second "both" pass is left out: one load program ended early for Murmur's row, and other work on the laptop ended the test before faster-whisper's.

## 12. Why short phrases are slow, and the early start

The graphics card goes to sleep between phrases. The same pass over 7 s of sound takes about 30 ms right after other work, 80 ms after a 1 s pause and 130 ms after 3 s. Of 59 slow phrases in a live replay, 48 began in power states P5 or P8; of 78 fast ones, 71 began in P4. Keeping the card awake during speech cut typical phrases from 72 to 59 ms and those of 2.6 to 5 s from 198 to 60 ms, but not the slowest 5% (248 to 243 ms), so it was dropped.

Time from the last sound to the first text, live, same names list:

| | Typical | Slowest 5% | Slowest | Word error |
|---|---|---|---|---|
| faster-whisper, full 0.3 s pause | 530 | 748 | 785 | 1.68% |
| faster-whisper, after 64 ms | 305 | 604 | 1081 | 1.79% |
| Murmur, after 64 ms | 151 | 322 | 347 | 1.84% |
| Murmur, after 32 ms | 104 | 301 | 388 | 1.95% |

## 13. Checked draft, live

While someone talks, a draft is updated about every 0.2 s and checked in one decoder step (`murmur_checked.py`, `murmur_live.py`). A damaged guess gave identical text on 50 of 50 phrases, and one check takes 3 ms for 1 to 24 tokens. 138 phrases, no names list, other work running on the laptop:

| | Processor | Typical | Slowest 5% | Slowest | Word error, first / corrected |
|---|---|---|---|---|---|
| faster-whisper | 51% | 538 | 779 | 826 | 2.51% |
| Murmur, fade 0.7 | 44% | 52 | 104 | 456 | 4.02 / 2.79% |
| faster-whisper | 98% | 643 | 882 | 931 | 2.51% |
| Murmur, no fade start | 97% | 90 | 130 | 150 | 3.29 / 2.90% |
| Murmur, fade 0.5 | 99% | 118 | 254 | 537 | 11.73 / 2.74% |

The first text may add at most 0.1 points of word errors, so this is not a pass. Part of the gain is not waiting out the pause, which faster-whisper does here. It uses 5.1 GB of graphics memory.

### Rerun with the joins fixed

Words doubled where windows joined, in phrases over 7 s. The kept and the new words are now joined again after every pass (`draft.py`), the settled text is the whole phrase written in one go, and a late text is put right as soon as a newer pass disagrees. Same 138 phrases:

| | Processor | Typical | Slowest 5% | Slowest | Word error, first / settled | Settled at |
|---|---|---|---|---|---|---|
| faster-whisper | 35% | 533 | 760 | 812 | 2.51% | 533 / 760 / 812 |
| Murmur, fade 0.7 | 36% | 51 | 91 | 108 | 3.29 / 2.46% | 346 / 430 / 466 |
| Murmur, no fade start | 19% | 57 | 81 | 104 | 2.90 / 2.46% | 344 / 373 / 619 |
| faster-whisper | 21% | 533 | 764 | 794 | 2.51% | 533 / 764 / 794 |

Doubled words: 3 and 4 before, 0 now. Work after the pause is noticed, fade 0.7: 19 / 59 / 76 ms against 212 / 439 / 492. Phrase by phrase, the first text was at least 4.8 times sooner; 1 to 3 of 138 were under 5 times, depending on the pair of runs. Late texts: 5 and 3, of which 2 and 2 were put right, 0.15 to 0.38 s after the last sound. The first text still adds more than the 0.1 points allowed.

### Cohere Nano as the corrector

Murmur shows the first text; after 300 ms of quiet Nano writes the settled text in its own process (`corrector.py`), so the next phrase's drafts do not wait for it. Fade 0.7, processor 29% busy:

| | Words wrong of 1791 | Names | First text | Settled text |
|---|---|---|---|---|
| faster-whisper | 45 (2.51%) | 30/50 | 533 / 760-764 / 794-812 | the same |
| Murmur alone | 44 (2.46%) | 31/50 | 51 / 91 / 108 | 346 / 430 / 466 |
| Murmur with Nano | 31 (1.73%) | 35/50 | 43 / 94 / 106 | 541 / 739 / 850 |

Nano changed 17 of 138 phrases, 22 words: 15 of the speaker's words fixed, 2 newly wrong. It never failed. Graphics memory in use at peak: 6495 of 8123 MB. It narrowly misses the rule that the settled text comes no later than faster-whisper's: 8 ms on typical phrases and 38 to 56 ms on the slowest.

## 14. Three other models

One phrase at a time, one or two passes, other work running on the laptop. Speed and errors on the 134 phrases of section 11; the last column is a second set.

| | Typical, passes | Slowest 5% | Word error | Names | Memory | Second set: word error, names |
|---|---|---|---|---|---|---|
| faster-whisper turbo | 213-224 | 265-286 | 2.57% | 31/50 | 1950 MB card | 2.52%, 78/102 |
| Murmur (5 s windows, simulated) | 47-54 | 67-79 | 2.62% | 30/50 | 1952 MB card | 2.72%, 79/102 |
| [Cohere Transcribe 2 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) (Apache 2.0) | 216-359 | 401-698 | 1.79% | 35/50 | 1182 MB card | 2.15%, 83/102 |
| [Parakeet Ultra](https://huggingface.co/moondream/parakeet-ultra) (CC BY 4.0) | 60-137 | 105-237 | 1.84% | 33/50 | 1450 MB card | 2.50%, 80/102 |
| [Kirinki-110M](https://huggingface.co/FeanorLabs/Kirinki-110M) (CC BY 4.0, Apache 2.0), processor only | 167 | 314 | 2.46% | 33/50 | 391 MB RAM | 2.90%, 79/102 |
| Kirinki with its cleanup step | 147 | 286 | 2.51% | 33/50 | 433 MB RAM | |

Nano ran through the `transformers` package, whose overhead per token is most of its time; its makers' faster engines were not installed. None was near 6x, so no busy rows were run. Kirinki's model card lists LibriSpeech among its data, the source of this speech.

## 15. Every model plain, and Murmur rebuilt

One phrase in, text out, no names list, nothing around the models, other work running on the laptop. "Books" is 33 speakers from LibriSpeech dev-other (368 phrases), "calls" the question-and-answer parts of six Earnings22 calls (331 phrases). Neither was used for any setting.

| | Books, words wrong | Calls, words wrong | Names (166) | Typical ms, books / calls | Slowest 5% ms, books / calls | Card MB |
|---|---|---|---|---|---|---|
| faster-whisper turbo | 4.36% | 13.9-14.0% | 109 | 214-227 / 217-232 | 265-311 / 289-1183 | 1950-2420 |
| Murmur before (ACFT turbo) | 4.41% | 14.7% | 109 | 48-50 / 59-113 | 134-140 / 206-446 | 1952-1970 |
| Parakeet Ultra | 4.38% | 13.0% | 108 | 64-69 / 75-92 | 124-146 / 150-208 | 1339-1496 |
| Cohere Nano, official way | 3.08% | 10.5% | 118 | 238 / 356 | 497 / 919 | 1230-1688 |
| Kirinki-110M, processor | 5.22% | 15.6% | 89 | 94 / 102 | 183 / 204 | none |
| **Murmur rebuilt** (`murmur_nano.py`) | **3.11%** | **10.5%** | **118** | **29-31 / 35-36** | **68-72 / 91-94** | 1340-1550 |

The rebuilt Murmur runs the weights of [Cohere Transcribe 2 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) by Cohere and Cohere Labs (Apache 2.0). Its own part is the engine: hearing and writing are recorded once as CUDA graphs and replayed, instead of launching every small job from Python. Hearing a phrase of about 5 s went from 83 to 9 ms. The text is the model's own greedy text; because phrases are padded to whole seconds, it differed from the official way in 3 of 33 book recordings and 3 of 6 calls, with word error of 3.11 against 3.08% and 10.52% in both.

Limits: about a minute to start on a busy laptop, phrases of at most 16 s, no names list, 25 of 48 hard names in synthetic voices against 29 for faster-whisper, and about 175 ms for a phrase after 3 s of silence, because the graphics card goes to sleep.

## 16. A check of the Rust engine, December 25

Two questions: does anything except the sound reach the engine during the tests, and does it make words up? Three checks of commit 165b301, and a fourth that tried to refute them. The engine compared is faster-whisper with large-v3-turbo, float16, beam 1, one phrase at a time. Murmur runs another, smaller model (Cohere Nano), so the word errors are mostly the model's merit and the speed is that of model and engine together. The laptop was never quiet: other programs used the card in every session.

**Only the sound reaches the engine.** No reference text, saved result or earlier phrase reaches the engine. Given only sound, in shuffled order, it wrote the same text for 391 of 391 new phrases. Its result memory was overwritten before each of 1814 calls, and no answer was read too early. The new recordings share no sound with those used before.

**Earlier claims that were too high.** "About 18 times, 12 to 13 ms" came from mostly short phrases, timed alone, with a card that was awake. On new phrases, taking turns, it is about 14 times and 18 ms. Both numbers leave out the pause that ends a phrase.

New clips: 194 phrases by 28 readers, 122 by 32 callers and 75 new sentences in synthetic voices. Milliseconds from samples to text, both engines in turn, 3 rounds:

| Whole phrase | faster-whisper | Murmur | Times faster | 8 times? |
|---|---|---|---|---|
| Typical | 259 | 18.2 | 14.3 | yes |
| Slowest 5% | 395 | 37.1 | 10.6 | yes |
| Slowest 5%, calls only, calm card | | | 8.6-8.8 | yes, barely |
| Slowest 5%, older calls (331), calm card | 398 | 54 | 7.3 | **no** |
| Typical after a pause of 4 s, two sessions | 425 / 484 | 68 / 52 | 6.3 / 9.3 | **not reliably** |
| The same once the card's memory has slowed down | 528 | 178 | 3.0 | **no** |

Single phrases go below 8 times: 7 and 14 of 391 in two sessions, the smallest 6.0. The time to the first text was not part of this check.

| Words wrong | faster-whisper | Murmur (Rust) |
|---|---|---|
| New books | 4.10% | 3.41% |
| New calls | 15.2% | 9.06% |
| New sentences, synthetic voices | 1.97% | 1.97% |
| Older books (368 phrases) | 4.36% | 3.13% |
| Older calls (331 phrases) | 13.85% | 10.62% |

**Made-up words: yes, until now.** On 327 clips without speech, all made by code, Murmur wrote words on 82 and faster-whisper on 323 (64 with its voice detection on). Names methods also put in names that nobody said; that is not fixed here. The first text, shown before the check, differs in words from the final one in about 1 phrase in 5.

### The guard

`Engine::spoken` drops a text if the Silero voice detector hears nobody, or if the text fits the sound hardly better than no text does. The first version would have dropped 4 real short answers ("yes" and the like) from calls. Now the detector hears half a second of silence first, and texts with a short answer in them get a lower limit. The limits were chosen on half of the clips. `ahead` no longer keeps a draft that loops.

| | Before | With the guard |
|---|---|---|
| Clips without speech that got words (328) | 83, 465 words | 28, 113 words |
| Of these, noise, tones, clicks, music (272) | 38 | 5 |
| Of these, reversed or mixed voices (56) | 49 | 23 |
| Damaged speech dropped (396) | | 1, a cut of 0.25 s |
| Ordinary, new and spoken phrases dropped (1165) | | 0 |
| Word errors on the new clips | 3.41 / 9.06 / 1.97% | the same |

It costs 1.4 ms on a typical phrase. A second race with the guard, 3 rounds, on a busier laptop:

| | faster-whisper | Murmur | With the guard | Times faster, with the guard |
|---|---|---|---|---|
| Typical | 338 | 23.4 | 24.8 | 13.6 |
| Slowest 5%, calmest round | 515 | 52.3 | 56.4 | 9.1 |
| Slowest 5%, all rounds | 1818 | 99.6 | 98.6 | 18.4, because the load slowed faster-whisper more |

With the guard 23 of 391 phrases were below 8 times, the smallest 4.0. Times: `lab/results/audit-race.csv`.

### Yes, no and not

52 short answers and opposite sentences ("I can", "I can't") in two synthetic voices, each clean, quiet and in noise: 312 clips. The guard dropped none.

| | faster-whisper | Murmur with the guard |
|---|---|---|
| Said the opposite | 1 | 0 |
| Another word instead of a yes or no | 8 | 2 |

### Stricter tests

- `crates/nano/tests/made_up_words.rs`: 102 sounds without words must give none, silence around speech must add nothing, no short answer may be lost or turned into its opposite, and at most 1 in 100 may be garbled. The answers are made by `crates/nano/tests/replies.ps1` and stay outside the repository.
- A test that could not run, for lack of the model, the card or the answers, says so. `check` counts it apart and does not remember it as passed.

Not tested: real rooms (coughs, television, distant voices), other languages, more than two voices for the short answers, the live app with the guard, and any way to keep the card awake.

## 17. After a pause, December 25

**Cause.** After some seconds without work the card's memory slows down from 9000 to 405 MHz (states P5 and P8). The next phrase then takes 150 to 210 ms instead of about 20. A slower core alone does no harm. Tiny work every 0.2 s, as before, did not always prevent it: once in 3 calm tries the card slept all the same. How long tiny work takes does not show whether the card is awake.

**Fix, in `crates/live/src/awake.rs`.** While the app listens there is tiny work every 0.1 s. The first sound after a quiet second, and the start of every phrase, are followed by steady tiny work for 0.6 s, so that the card wakes up while the person still talks. No driver or system setting is changed.

**Live app, 8 s of silence before each of 24 recordings (32 phrases, 8 of them short answers).** Milliseconds from the last sound to the first text on the screen: typical / slowest 5% / slowest.

| | Phrases | First text | Late, unfinished texts | Words wrong in the final texts |
|---|---|---|---|---|
| faster-whisper (needs the whole pause) | 64 | 641 / 941 / 1390 | 0 | 5.8% |
| Python Murmur | 32 | 96 / 414 / 649 | 17 | 16.5% |
| Murmur, card may sleep | 32 | 40 / 71 / 82 | 5 | 2.9% |
| Murmur, only the wake-up at the first sound | 64 | 39 / 47 / 56 | 0 | 2.9% |
| **Murmur, fixed** | 64 | **39 / 45 / 71** | **0** | **2.9%** |

Taking Murmur's slowest try and faster-whisper's fastest for each phrase, the first text came at least 9.2 times sooner, typically 14 times. The Python Murmur was 5 to 6 ms sooner on 2 of 32 phrases, because it may show a draft written just before the voice stopped. The final text comes 0.32 s after the last sound for Murmur, because it waits 0.3 s to be sure that the phrase is over.

**The engine alone, whole phrase after 8 s of silence, the same 24 recordings.** Samples to text:

| | Typical | Slowest 5% | Slowest |
|---|---|---|---|
| faster-whisper after the pause, 2 rounds | 391 | 682 | 727 |
| faster-whisper, card awake | 275 | 656 | 944 |
| Murmur, fixed, rounds 2 to 4 | 15.6 | 52.8 | 70.3 |
| Murmur, fixed, round 1 | 121.8 | 349.2 | 545.5 |

Round 1 was slow and is not explained: the card's readings of that round were lost. In the last two rounds, with every reading kept, the card was awake in 48 of 48 tries, and 3 of the 4 slowest phrases (56 to 70 ms) came while another program used more than half of the card. So the sleeping card is dealt with, a busy one is not.

**Cost.** Tiny work every 0.1 s took the card from about 8.5 to 12.4 W in calm pauses, 4 W more while the app listens. On battery it stops after 2 minutes without sound; the first sound then wakes the card. The heat over an hour, and the fix on battery, were not measured.

## 18. The first text at once, a busy card, names and the full benchmark, December 25

**At once.** When the voice stops, the newest draft is shown at the first quiet block if at most 2 blocks (64 ms) of sound came after it. The text written after the last sound then puts it right if it was wrong. 32 ms, one block of sound, is the least possible with this speech detector. Live, 8 s of silence before every recording; milliseconds from the last sound to the first text, typical / slowest 5% / slowest:

| | No load of ours, 32 phrases | Late | Card kept half busy, 16 phrases | Late |
|---|---|---|---|---|
| faster-whisper | 641 / 941 / 1390 (section 17) | 0 | 679 / 2100 / 2278 | 0 |
| Python Murmur | 65 / 101 / 152 | 4 | 96 / 104 / 125 | 10 |
| Murmur, waits for the checked text | 39 / 43 / 46 | 0 | 40 / 71 / 71 | 3 |
| **Murmur, at once** | **33 / 41 / 42** | 0 | **33 / 61 / 71** | 1 |

The least gain on one phrase against faster-whisper was 12.7 times, and 13.3 times under load. Python Murmur was sooner on 4 of 32 phrases by less than 1 ms, where both were at that limit, and on 1 of 16 under load. In a first run on a busier laptop one text was late and two phrases took about 70 ms, one of them later than Python Murmur's 57 ms.

**A higher priority on the card does not help.** Windows lets a program raise its own. In turns on the same 24 phrases, with and without a load, it changed nothing beyond chance, so it is not used.

**Names, on the engine's own texts.** Settings were looked at on the tuning sets and stayed as they were. Final sets, with about 180 names on the list that nobody says:

| | Names right without a list | With the list | False names | Added time, typical / slowest 5% |
|---|---|---|---|---|
| Hard names, synthetic voices | 25/48 | 42/48 | 0 | 0.1 / 2.2 ms |
| New speakers, books (final3) | 83/102 | 98/102 | 4, of which 3 without a list | 0.2 / 2.9 ms |
| Calls | 49/72 | 60/72 | 5, of which 2 without a list | 0.1 / 3.8 ms |

The aim of 44 of 48 hard names was missed.

**Common names stay (`--keep-common`, off by default).** 28,475 common names from public United States data, never put into a text, protect what the engine wrote: "Miller" only gives way to a listed "Milner" if the loss in score is at most 6, chosen on the tuning sets. Final sets, once each, without / with it:

| | Listed names right | False names | Words wrong |
|---|---|---|---|
| Lookalikes of the spoken names on the list (synthetic pairs, books, calls) | 75 / 73 of 88 (pairs) | 64 / 41 | 708 / 688 |
| Ordinary lists of about 230 names | 200 / 194 of 222 | 9 / 9 | 613 / 618 |

It helps with lists of names that sound like common ones and costs a little with others, so it is an option.

**Full benchmark** (`crates/bench`): the engine with its guard, 3 rounds in turns, no names list, card awake, processor 60 to 78% busy with other programs. Times are the middle run of each phrase.

| | Typical, faster-whisper / Murmur | Times faster | Slowest 5% | Times faster | Least on one phrase | Words wrong |
|---|---|---|---|---|---|---|
| Books, 368 phrases | 222.5 / 14.0 ms | 15.9 | 287.4 / 23.6 ms | 12.2 | 6.9 | 4.36 / 3.13% |
| Calls, 331 | 229.1 / 14.4 ms | 15.9 | 318.0 / 33.8 ms | 9.4 | 5.6 | 13.91 / 10.62% |
| Final3, 390 | 234.6 / 14.6 ms | 16.1 | 306.6 / 23.5 ms | 13.1 | 8.5 | 2.52 / 2.11% |

8 times holds on the typical phrase and on the slowest 5% of all three sets, not on every single phrase. The gain in words on calls is not certain: its 95% range is -5.9 to 0.1 points. The Python Murmur took 30.2 and 26.8 ms on calls and final3; on books it was stopped after a call of 60 s and has no numbers.

**The old Python is gone** from `lab`. The benchmark and the live comparison took it from git history as an opponent until December 27; now they compare with faster-whisper only. What stays in Python: `lab/baseline.py` and `crates/live/children/child.py`, which run the opponents, and faster-whisper itself, which is one of them.

## 19. Hard names, the slowest phrases and room noise, December 25

**A way to say a name counts more than its spelling.** If the engine wrote just what the person said the name sounds like ("Chumley" for Cholmondeley), the listed name goes in without asking the score, which finds such spellings unlikely. The words must be written like a name. Chosen on tuning names; the 20 new final names with public pronunciations were used once, `names-final` for the third time.

| Synthetic voices | No list | Before | Now |
|---|---|---|---|
| Hard names, `names-final` | 25/48 | 42/48 | 47/48 |
| New hard names | 9/80 | not measured | 70/80 |

Ordinary speech with the new names listed: 1 false name in 721 phrases, no more wrong words. The price: a real Owen becomes Eoghan if that is listed as "owen".

**Better drafts.** The slow phrases were stumbling speech. Parts stopped at repeated words, and joining them lost more; the checks then found the rest piece by piece. Now there are up to 22 parts of 0.4 s, and each check also tries what the single parts wrote after the same words. Tuned on calls and books outside the benchmark. Phrases that need more than 18 rounds: 45 to 9 of 331 calls, 14 to 3 of 368 books, 18 to 2 of 390 new speakers. The text was the same for 1088 of 1089 phrases.

Benchmark, 3 rounds in turns, middle run of each phrase. The last column divides faster-whisper's times of section 18 by Murmur's new ones, because a busy laptop slows faster-whisper too. All runs are shown:

| | Processor busy | Typical: faster-whisper / Murmur, times | Slowest 5% | Least on one phrase, phrases under 8 | The same against section 18 |
|---|---|---|---|---|---|
| Calls, 331 | 40% | 226.9 / 13.6 ms, 16.7 | 304.4 / 26.7 ms, 11.4 | 7.9, 1 | 8.1, 0 |
| Calls, 331 | 83% | 258.6 / 15.4 ms, 16.8 | 418.0 / 42.1 ms, 9.9 | 5.7, 9 | 4.9, 26 |
| Books, 368 | 49% | 225.4 / 13.6 ms, 16.6 | 290.9 / 22.1 ms, 13.1 | 9.7, 0 | 9.6, 0 |
| Books, 368 | 86% | 362.2 / 26.2 ms, 13.8 | 907.3 / 59.9 ms, 15.1 | 3.0, 13 | 2.2, 162 |
| New speakers, 390 | 46% | 226.3 / 13.3 ms, 17.0 | 284.7 / 20.9 ms, 13.6 | 10.1, 0 | 10.5, 0 |

**Room noise.** 110 new phrases in five ways; word errors, faster-whisper / Murmur: as recorded 9.98 / 6.41%, noise from real calls at 5 dB 14.77 / 11.52%, another voice 20 dB lower 10.66 / 7.32%, 10 dB lower 15.49 / 14.05%, far away in a simulated room 16.26 / 8.36%. In call noise the guard wrongly dropped one phrase. On 545 real sounds between phrases and Windows' alert sounds, Murmur wrote words on 63 (296 without the guard), faster-whisper on 544, or 40 with its voice check. Some of these gaps may hold bits of speech; nobody listened.

Not tested: coughs, running on battery, real voices for the hard names.

## 20. A guess of the whole text, and captions, December 25

Goal: every phrase at least 12 times as fast as faster-whisper, and every first text 16 times as soon. Met below, with a trained file that is not in this repository.

**The guess layer.** The slowest phrases needed 14 to 24 rounds, because their draft was written word by word. Now a small layer (3.9 million numbers, 7.5 MB) reads the finished encoder once and guesses all pieces of the text. The model still checks every piece, so a guess can cost or save time but not change a word. If a guess goes wrong twice in a row, a few parts begin to write from that place; if it is nearly empty, the draft is written in parts as before. The file `guess.safetensors` lies beside the model. **Without it Murmur works as before the layer:** 5 of 1089 phrases and 21 of 3267 single runs were under 12 times, the least 11.0 and 5.0, on a busier laptop.

It was trained for 15 minutes on this laptop on 108 hours: 104 calls of [Earnings-22](https://github.com/revdotcom/speech-datasets/tree/main/earnings22) by Rev (CC BY-SA 4.0) and 39 hours of [LibriSpeech](https://www.openslr.org/12) train-other-500 (CC BY 4.0), with the engine's own texts as the answers. None of it is in the benchmark: the six calls tested here were left out, and so were six more for later tests and four to choose settings with. On calls it had not heard, 6.5% of its pieces were wrong, on books 8.6%. The model's own head for word times got 12% of the words right and was of no use as a draft.

**Other changes for speed.** Rounds are fitted to the 16 rows that the card takes at once. The voice check no longer runs on a thread of its own: on a fully busy processor that thread was sometimes left waiting for up to 73 ms; the worst delay is now 5.8 ms. The engine raises its thread while it works on a phrase. **faster-whisper's program was given at least the same priority** in this benchmark and in the live test.

Benchmark, 3 rounds in turns, faster-whisper / Murmur. "One phrase" is the least gain with the middle run of each phrase, "one run" the least of all single runs:

| | Processor busy | Typical, times | Slowest 5%, times | Least, one phrase | Least, one run |
|---|---|---|---|---|---|
| Calls, 331 | 40% | 223.9 / 8.8 ms, 25.4 | 299.8 / 13.1 ms, 22.9 | 16.0 | 15.8 |
| Books, 368 | 21% | 209.0 / 8.2 ms, 25.6 | 262.0 / 11.5 ms, 22.8 | 14.8 | 14.4 |
| New speakers, 390 | 23% | 211.6 / 8.1 ms, 26.2 | 261.4 / 11.2 ms, 23.3 | 15.5 | 14.4 |

**First text.** While somebody talks, the text so far is now written and shown after every 32 ms of sound, so the whole text mostly stands there before the pause is noticed. A text counts only if it heard the last sound. faster-whisper is timed as before, from the last sound through the pause, so this is a gain of showing text early as much as of a faster engine. 32 phrases, 8 s of silence before each recording, ms, typical / slowest 5% / slowest: faster-whisper 619.3 / 734.5 / 737.7, Murmur 6.5 / 7.8 / 8.7. The least gain on one phrase was 69. In 6 of 32 the first text was put right a moment later. The card used 18 W on average; on battery captions are off.

**Accuracy did not change:** word errors 10.62% on calls, 3.13% on books, 2.11% on new speakers (faster-whisper 13.89, 4.36 and 2.52%), hard names 47 of 48. On 724 sounds of the guard's test (328 of them without words), 312 short answers and 316 clips of section 16 the texts are the same as before. Names nobody said, calls: 3, faster-whisper 1.

**A correction.** The tuning clips called "new calls" since section 16 are other parts of the same six calls as the benchmark's, with the same people. Settings of the drafts were tuned on them. This cannot change a text, but the gains on calls may be a little better than on other calls.

Tried and dropped: beam search (8.52 to 8.24% word errors on 26 calls, too little for its time), the model's "clean" mode (9.06 to 13.50%), the norms folded into the weights (0.3 to 0.8 ms quicker, but one text of 577 changed), and checking 48 or more pieces at once.

Results: `lab/results/guess-benchmark.csv` and `guess-live.csv`, times only.

## 21. Drafts from several guesses, December 27

These numbers need the model files of release `model-1`, which `murmur setup` downloads. With Cohere's original files, both the speed and the word errors are worse.

Goal: every phrase at least 25 times as fast as faster-whisper, and every first text at least 30 times as early. Both were met on this laptop.

**Fewer rounds.** `forecast.rs` keeps several likely continuations of what the guess layer heard and checks them side by side in one step. Within a phrase it learns from the model's own answers. A table of tokens that often follow each other is computed once from the model and kept in the cache folder. After each check, the rest of the draft is corrected. The model needs about 1.9 rounds for a phrase from a call and 1.6 for one from a book.

**Faster rounds and a faster encoder.** The decoder's weights take 12 bits instead of 16. The kernels use a block shape chosen for the length of the phrase, and prefetch the weights that the next kernel needs. The first check is prepared on the processor while the card is still working on the encoder's output for the decoder. The guard against made-up words no longer needs a separate step.

**Punctuation and capitals.** A draft may now decide between two punctuation marks, or between a capital and a small letter, when the model finds both about equally likely. It never replaces a word with a mark or a mark with a word, and it does not change a mark after a digit. So a text can differ from the model's own in a comma or a capital, and occasionally in a later word because of that: of 2024 separate phrases, 7 had different words. With the tolerance set to 0, the texts are the model's own.

**Further training.** The last 6 of the encoder's 24 layers and the guess layer were trained further on this laptop, on [Earnings-22](https://github.com/revdotcom/speech-datasets/tree/main/earnings22) by Rev (CC BY-SA 4.0) and [LibriSpeech](https://www.openslr.org/12) (CC BY 4.0). A correction from a transcript was only used where a larger model of the same family, Cohere Transcribe 2.0, also found it more likely. None of the benchmark's calls or readers was in this further training (what Cohere's original model learned from is not known here), nor were six more calls kept for later tests. On 20 other calls that were not used to choose the model, cut as the live app cuts them, word errors went from 27920 to 27698 out of 144806 words. That is a small gain. It leaves 10 of the 13999 phrases there empty for which the public model writes something, but fewer are empty in total (159 instead of 188).

**Full speed, for both.** Windows runs programs that have no window in front in a power-saving mode. The engine now asks for full speed for its thread, and `lab/baseline.py` asks the same for faster-whisper's whole program.

Benchmark, 3 rounds in turns, faster-whisper / Murmur. "One phrase" is the least gain with the middle run of each phrase, "one run" the least of all 3267 single runs:

| | Processor busy | Typical, times | Slowest 5%, times | Least, one phrase | Least, one run |
|---|---|---|---|---|---|
| Calls, 331 | 14% | 211.4 / 4.7 ms, 44.9 | 280.8 / 7.5 ms, 37.3 | 28.6 | 26.8 |
| Books, 368 | 15% | 208.7 / 4.4 ms, 47.4 | 259.0 / 6.7 ms, 38.8 | 27.7 | 27.4 |
| New speakers, 390 | 15% | 210.1 / 4.3 ms, 49.0 | 254.1 / 6.2 ms, 41.1 | 32.3 | 30.4 |

**First text**, measured as in section 20, 32 phrases, ms, typical / slowest 5% / slowest: faster-whisper 627.7 / 725.2 / 728.0, Murmur 4.8 / 9.0 / 10.1. The least gain on one phrase was 62. As there, much of this comes from showing text while somebody still talks.

**Accuracy**, wrong words, faster-whisper / section 20 / now: calls 695 / 530 / 518 of 4990, books 198 / 142 / 138 of 4540, new speakers 124 / 104 / 102 of 4927. Hard names: 47 of 48. No false names. On the 724 sounds of the guard's test, it lets no text through that it did not let through before; one sound, speech played backwards, is now correctly left empty. All 312 short answers, such as yes and no, have the same words as before.

**What these numbers do not show.**
- They hold for this laptop and these recordings. The card's clock changes, and a single run can take 1 ms longer than the one before. In the run before this version's last two changes, one of the 3267 single runs was at 24.7. The 56 phrases of the names test, outside the 1089, had a least gain of 32.1 in one run each; an earlier version of this work had two of them under 25.
- The three sets have been used for reports since the early sections, and versions were compared on them on the way here. One rule for drafts was dropped after its results on them. So they are no longer unseen, and the gain in word errors may be slightly too good. The settings of the drafts were chosen on other recordings, but these include other parts of the same six calls, with the same people: see the correction in section 20. That can affect the speed on the calls, but not the words. The settings of the training were chosen on other recordings.
- An earlier trained model had fewer wrong words on clips cut by the transcript, but on phrases cut as in the live app it left 108 of 13999 empty that the public model writes. Its test clips had been filtered. So it was replaced.

Tried and dropped: a one-layer decoder that corrects the draft before each check (16% fewer rounds on the slowest phrases, but 0.8 ms slower), a small layer that guesses the piece after a mistake (11% fewer rounds, no time gained), letting a draft decide words, training all of the last layers on filtered clips, and starting a step on the card before its rows are known.

Results: `lab/results/forecast-*.csv`, explained in [results/README.md](results/README.md). For the calls there are counts, and no words.

## 22. Whole files, and one run on unseen recordings, December 28

Sections 16 to 21 time single phrases inside the engine, on recordings that the project had used before. This section times the finished `murmur.exe` 0.1.0 from outside, file by file, with [`check_yourself.py`](check_yourself.py). The main run is on LibriSpeech test-clean, which nothing here had used. Its [plan](results/check-yourself/PLAN.md) was committed first, it was made once, and no part had to be repeated.

| | Files | faster-whisper, s | Murmur, s | Times | Word errors, faster-whisper / Murmur | Others on the processor |
|---|---|---|---|---|---|---|
| test-clean, short files, default settings | 2620 | 693.2 | 90.0 | 7.7 | 1151 / 952 of 52576 | 28% |
| test-clean, joined by reader, default settings | 40 | 371.8 | 51.9 | 7.2 | 1716 / 936 | 11% |
| test-clean, joined, quickest settings | 40 | 162.2 | 50.5 | 3.2 | 1103 / 936 | 5% |
| dev-other, short files, default settings | 2864 | 746.3 | 97.9 | 7.6 | 2061 / 1727 of 50948 | 32% |
| dev-other, short files, beam 1, int8_float16 | 2864 | 615.2 | 80.3 | 7.7 | 2220 / 1727 | 7% |
| dev-other, joined, default settings | 6 | 64.3 | 10.3 | 6.2 | 429 / 322 of 8490 | 19% |
| dev-other, joined, quickest settings | 6 | 31.6 | 13.7 | 2.3 | 347 / 322 | 54% |

**Words.** On test-clean Murmur made fewer errors in all three runs, and none of the three 95% intervals includes zero: -0.55 to -0.19, -2.50 to -0.75 and -0.52 to -0.13 points. It was worse than faster-whisper on 11, 8 and 10 of the 40 readers. On the six joined files of dev-other the intervals include zero. Murmur's 2864 texts for dev-other are the same, letter for letter, as those of the build before.

**The same speed for both.** Until now, whole files were compared without asking Windows for full speed and a higher priority for faster-whisper, although Murmur's engine asks for both. `check_yourself.py` now does so for faster-whisper. In a small test (120 files) that made it about 6% quicker.

**The quickest settings of faster-whisper for long files** were searched on six joined files of dev-other: beam 5 or 1, no batches or batches of 8, 16 or 32, float16 or int8_float16. Beam 1 with batches of 32 and int8_float16 was the quickest, at 28.3 to 29.3 s. Smaller batches with the same precision were 1 to 2 s slower in the quieter repeat. More processor threads made no clear difference. A part of its time, about 6 to 10 s of 30 to 40, goes into finding speech, on the processor.

**Each long file is given twice.** In each turn both programs get the first file twice, and only the second time counts. With long files a turn has one file, so this applies to all of them. For Murmur it was checked afterwards on the six joined files of dev-other, after a short clip to warm up: 8.47, 8.38 and 8.59 s for the first pass in three rounds, 8.40, 8.36 and 8.89 s for the second. All six once in one process took 8.85, 9.61 and 9.04 s. This was not checked for faster-whisper, and the raw times are not published.

**Loading**, from the start of the program to the text of an 11-second file, ten runs in turns, median: Murmur 1.6 s, faster-whisper 3.5 s. The run before, when the files were not yet in Windows' cache, took 4.6 and 7.6 s.

**What these numbers do not show.**
- They are from one laptop, shared with other programs. Their load differs between the runs, so compare the two programs within a row, not the rows. Murmur loses more to a busy processor.
- An earlier build of the same program was measured a day before, when the computer did less besides. Murmur was quicker then: 6.7 s for the six joined files with default settings, where it now took 10.3. The build is not the reason: on December 28 the older one took just as long (9.9 against 9.7 s). Those files were replaced by the ones above; they are in the git history.
- With default settings, the errors of faster-whisper change from run to run, because it retries with some randomness: for the six joined files 367, 451 and 429 words in three runs, for the short files of dev-other 2237 and 2061. In test-clean, three passages that nobody said make up 352 of its 570 added words in the joined files.
- The joined files are not natural long recordings, and all of LibriSpeech is read aloud. Murmur's further training used other readers of the same collection. What Cohere and OpenAI trained on is not fully known.

Results: `lab/results/check-yourself`, `settings.csv`, `loading.csv`, `load.csv` and `openai-normalizer.csv`.

## Live app

`cargo run --release -p live -- dictate ../models/nano` writes what the microphone hears. The microphone is off until you press Enter, and nothing is saved or sent.

## Commands

```bash
target/release/check                                                    # the maintainer's checks, see AGENTS.md
cargo run --release -p bench -- run other unscripted final3      # the benchmark. These sets of recordings are not published
cargo run --release -p live -- replay ../speech/sets/tuning --model ../models/nano
```

The commands and programs of sections 1 to 15 are in the git history, up to the commit that removed them.
