# faster-whisper, as Murmur measures it

Murmur began as a copy of [SYSTRAN/faster-whisper](https://github.com/SYSTRAN/faster-whisper), and
its history is still in this repository. This folder holds only its Python library, because that is
what Murmur is compared with: `lab/baseline.py` and `crates/live/children/child.py` load
faster-whisper from here, not from an installed package.

You do not need this folder to use Murmur. The engine in `crates/` shares no code with it. To use
faster-whisper itself, go to [its own page](https://github.com/SYSTRAN/faster-whisper), also with
improvements and questions about it.

It is version 1.2.1 with later changes up to commit `6195942`, and one local change: in the
batched mode, words are split by the language of each chunk (commit `7ca2b5a`). The phrase benchmark,
which uses this copy, does not use that mode. The whole-file runs in batches used the unmodified
public source. The packages it needs are in `requirements.txt`.

Its tests, its benchmark and its Docker example are not kept here. They are in the history of this
repository and on its own page.

License: MIT, Copyright (c) 2023 SYSTRAN, in [LICENSE](LICENSE). The speech detector in
`faster_whisper/assets` is [Silero VAD](https://github.com/snakers4/silero-vad), MIT, Copyright (c)
2020-present Silero Team.
