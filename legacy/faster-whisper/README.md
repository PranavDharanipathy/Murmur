# faster-whisper, as Murmur measures it

Murmur began as a copy of [SYSTRAN/faster-whisper](https://github.com/SYSTRAN/faster-whisper),
and its history is still in this repository. This folder holds what is left of it: the Python
library, its tests, its benchmark, its Docker example and its old workflow, which does not run
from here.

- **You do not need this folder to use Murmur.** The engine in `crates/` shares no code with it.
- It stays because it is the engine that Murmur is compared with. `lab/baseline.py` and
  `crates/live/children/child.py` load faster-whisper from here, not from an installed package.
- To use faster-whisper itself, go to [its own page](https://github.com/SYSTRAN/faster-whisper).
  Improvements and questions about it belong there too.

It is version 1.2.1 with later changes up to commit `6195942`, and one change of our own: in the
batched pipeline, words are split by the language of each chunk (commit `7ca2b5a`).

License: MIT, Copyright (c) 2023 SYSTRAN, the same text as in [LICENSE](../../LICENSE).

## Where the sound files come from

faster-whisper's history names only who added them and when, not who made the recordings. Do not
use them for anything but these tests. The exception is `jfk.flac`, a piece of a speech that is
[in the public domain](../../THIRD_PARTY_NOTICES.md#test-recording).

| file | added to faster-whisper by |
|---|---|
| `tests/data/jfk.flac`, `docker/jfk.flac` | Guillaume Klein, 2023-03-22, pull request 68 |
| `tests/data/stereo_diarization.wav` | Guillaume Klein, 2023-04-03, pull request 97 |
| `tests/data/multilingual.mp3` | Mahmoud Ashraf, 2024-11-19, pull request 1148 |
| `tests/data/hotwords.mp3` | Mahmoud Ashraf, 2024-11-20, pull request 1158 |
| `benchmark/benchmark.m4a` | trungkienbkhn, 2024-05-04, pull request 773 |
| `physicsworks.wav`, now in `crates/nano/tests/data` | Jilt Sebastian, 2024-07-18, pull request 856 |

## Its tests

With Python and the packages of `requirements.txt` and pytest, from this folder:

    python -m pytest tests

They download small models.
