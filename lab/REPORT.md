# Results, December 22 and 23, 2026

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

`lab/results/experiments.jsonl` holds every plan, result, failure and aborted round. `python lab/murmur/experiments.py log` prints them.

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

Studies on the 14 used speakers (`lab/results/study-pair.txt`): blending ACFT and stock weights, and running both, did not help. ACFT alone makes 117 errors on whole phrases, stock turbo with its full window 116.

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

## Live app

`lab/murmur/live.py` transcribes from the microphone on this PC only and saves nothing. Measured by playing 5 recordings (10.8 min, 137 phrases) through it at normal speed: Murmur's own work after a phrase ends took 67 ms at the median and 269 ms in the slowest 5%, with 2.57% word error. The simulated figures above are lower than this. The 0.3 s pause that ends a phrase comes on top.

## Commands

```bash
git clone https://github.com/SYSTRAN/faster-whisper.git && cd faster-whisper
uv venv --seed --python 3.12 ../venv-fw
../venv-fw/Scripts/python -m pip install -e ".[dev]"
../venv-fw/Scripts/python -m pip install nvidia-cublas-cu12 "nvidia-cudnn-cu12==9.*" psutil sherpa-onnx
uv venv --seed --python 3.12 ../venv-oa
uv pip install --python ../venv-oa/Scripts/python.exe torch --index-url https://download.pytorch.org/whl/cu128
uv pip install --python ../venv-oa/Scripts/python.exe openai-whisper psutil jiwer ctranslate2==4.9.4 transformers safetensors
uv venv --seed --python 3.12 ../venv-sherpa
../venv-sherpa/Scripts/python -m pip install numpy psutil onnx
../venv-sherpa/Scripts/python -m pip install "sherpa-onnx==2.0.4+cuda12.cudnn9" --no-index -f https://k2-fsa.github.io/sherpa/onnx/cuda.html

# tests: as installed (one process per test), on the CPU, and on the GPU
bash lab/run_isolated.sh baseline-asis
CUDA_VISIBLE_DEVICES=-1 bash lab/run_tests.sh after-cpu
. lab/murmur/env.sh && ../venv-fw/Scripts/python -m pytest -v tests/
black --check . && isort --check-only . && flake8 .

# word splitting bug
CUDA_VISIBLE_DEVICES=-1 ../venv-fw/Scripts/python lab/repro_word_split.py small cpu float32
CUDA_VISIBLE_DEVICES=-1 ../venv-fw/Scripts/python lab/repro_word_split2.py small

# models and speech sets
../venv-oa/Scripts/python lab/murmur/convert_acft.py ../models/acft-turbo-hf ../models/acft-turbo ../models/fw-turbo
../venv-oa/Scripts/python lab/murmur/convert_openai.py ../models/acft-turbo-hf ../models/acft-turbo-openai.pt
../venv-sherpa/Scripts/python lab/murmur/parakeet_fp32.py PARAKEET_FP16_DIR ../models/parakeet-fp32
../venv-fw/Scripts/python lab/murmur/prep_speech.py ../speech/dev-clean-2/LibriSpeech/dev-clean-2 ../speech
powershell -File lab/murmur/make_names.ps1 lab/murmur/names.json ../speech/names
../venv-fw/Scripts/python lab/murmur/prep_names.py ../speech/names ../speech

# benchmarks and experiment rounds
bash lab/murmur/baseline_gpu.sh
. lab/murmur/env.sh
../venv-oa/Scripts/python lab/murmur/experiments.py run lab/murmur/rounds/round1.json   # then round2 to round10
../venv-oa/Scripts/python lab/murmur/experiments.py final lab/murmur/rounds/round1.json
bash lab/murmur/finals.sh
```
