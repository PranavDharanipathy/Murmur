# Plan for the test on LibriSpeech test-clean

This plan was committed before any recording or text of test-clean was read. The history of this repository
shows the order. Nothing in this project had used test-clean before: no training, no choice of settings and no
earlier measurement. It was only downloaded and unpacked.

## The rule

One run, all 2620 recordings, published whatever it gives. Murmur is not changed afterwards because of it, and
nobody looks at single sentences before the numbers are final.

## What is measured

| | |
|---|---|
| Murmur | version 0.1.0, `murmur.exe` with SHA-256 `0f782392ded20a3cdb2b77fdd15cd2c4736d78842b03a24b29f205758e4b5ff2`, and the model files of release `model-1`. No list of names |
| faster-whisper | version 1.2.1 with later changes, from the unmodified public source at commit `6195942`, with CTranslate2 4.9.4 and PyAV 19.1.0 |
| its model | large-v3-turbo, `model.bin` with SHA-256 `e76620f83d5f5b69efd3d87e3dc180c1bd21df9fbebacfd4335e5e1efcc018da` |
| script | `lab/check_yourself.py` as of commit `085f7b0`. It asks Windows for full speed and a higher priority for faster-whisper, as Murmur does for itself |
| computer | one laptop: RTX 5070 Laptop (8 GB), Ryzen AI 9 HX 370, Windows 11, plugged in. It is shared with other programs |

faster-whisper runs with the language set to English and otherwise in two ways:

- **default**: beam 5, float16, no batches.
- **quickest**: beam 1, batches of 32, int8_float16. Of the 15 combinations tried (beam 5 or 1; no batches or
  batches of 8, 16 or 32; float16 or int8_float16) this had the shortest total time on six joined files of
  dev-other: 28.3 to 29.3 seconds in three runs. The other combinations with batches took 29.2 to 41.1. All
  times are in [`settings.csv`](../settings.csv).

## The runs

Each run is split into three parts by reader, because one part must end within 15 minutes on this computer.
The readers are sorted by name as text. Part 1 has the first 14, part 2 the next 13, and part 3 the last 13.
The rows of the parts are put together in this order, and the tables are made from all of them.

    READERS = the folders of the readers of this part, in LibriSpeech/test-clean

    1. short files, default
       python lab/check_yourself.py READERS --murmur murmur.exe --compare fw-turbo
    2. joined files, one for each of the 40 readers, default
       python lab/check_yourself.py READERS --murmur murmur.exe --join --compare fw-turbo
    3. joined files, quickest
       python lab/check_yourself.py READERS --murmur murmur.exe --join --compare fw-turbo --beam 1 --batch 32 --precision int8_float16

`fw-turbo` is the folder with the model. `MURMUR_HOME` names the folder that `murmur setup` filled.

## What is reported

- For each run: the median time, the time within which 95% of the files were done, the total time, and the
  word errors (replaced, left out, added), as the script counts them.
- The 95% confidence interval of the difference in word errors, resampling readers. If it includes zero, the
  pages say that the run does not show which program makes fewer errors.
- The word errors again with the normalizer of OpenAI's Whisper, as a check on the script's simple rules.
- How busy the processor was with other programs. Before each part there is a wait of up to 20 minutes until
  that is below 30%. If it does not get quieter, the part starts anyway. A busy processor slows Murmur down
  more than faster-whisper, so this can cost Murmur some of its lead.
- For long files, the headline gives both ways of running faster-whisper, default and quickest.

## If a run fails

A part has failed only if it did not finish: a crash of either program or of the script, the computer going to
sleep or losing its power supply, or the time limit of 15 minutes. A slow run, a busy processor or a bad result
is not a failure.

A failed part is repeated with the same command, and only that part. The page then says which part it was, what
happened, and what the unfinished part had shown if anything was written. If a program crashes on a recording
again, that is published as a result.
