# Notices for work by others

Murmur's own code is under the [MIT License](LICENSE). It contains, uses or is based on the work listed
below. Thank you to everyone who made it.

SYSTRAN, Silero, OpenAI, Unicode, Cohere, NVIDIA, Rev, Microsoft and Statbel did not make, sponsor or endorse Murmur.
They are named here only to show where something comes from.

| what | where | licence |
|---|---|---|
| [faster-whisper](#faster-whisper) | the project that Murmur began from; its Python library is in `legacy/faster-whisper`, not in the program | MIT |
| [Silero VAD](#silero-vad) | the speech detector, in the program | MIT |
| [Whisper's text rules](#whispers-text-rules) | translated to Rust and changed, in the program | MIT |
| [Unicode data](#unicode-data) | properties of characters, in the program | Unicode License V3 |
| [Rust packages](#rust-packages) | in the program | MIT |
| [Rust standard library](#rust-standard-library) | in the program | MIT or Apache 2.0, and others |
| [Common names](#common-names) | in the program | public data and CC BY 4.0 |
| [Test recording](#test-recording) | in the program, and on the website | public domain |
| Microsoft's C runtime | in the program, added by Microsoft's build tools | Microsoft's terms for Visual Studio |
| [The speech model](#the-speech-model) | downloaded by `murmur setup` | Apache 2.0 and CC BY-SA 4.0 |
| [Speech for the engine's tests, and texts](#speech-for-the-engines-tests-and-texts) | only in the repository, not in the program | CC BY 4.0 |
| [Instrument Sans](#instrument-sans) | the font of the website, not in the program | SIL Open Font License 1.1 |
| [NVIDIA's kernel compiler](#nvidias-kernel-compiler) | downloaded by `murmur setup` from NVIDIA's package | NVIDIA's terms |

"In the program" means that it is part of `murmur.exe`. That is why this file is included with every copy.

## faster-whisper

<https://github.com/SYSTRAN/faster-whisper>

```text
MIT License

Copyright (c) 2023 SYSTRAN

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Silero VAD

<https://github.com/snakers4/silero-vad>, version 6.2, unchanged: `crates/nano/data/silero_vad_v6.onnx`.

```text
MIT License

Copyright (c) 2020-present Silero Team

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Whisper's text rules

<https://github.com/openai/whisper>. The rules for spelling and numbers in `crates/words` are a
translation to Rust, with changes. The table `crates/words/data/english.json` is unchanged.

```text
MIT License

Copyright (c) 2022 OpenAI

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Unicode data

`crates/words/data/unicode.txt` contains data from the Unicode Character Database 15.0.

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2023 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

## Rust packages

[serde_json](https://github.com/serde-rs/json) 1.0.157,
[serde_core](https://github.com/serde-rs/serde) 1.0.230,
[itoa](https://github.com/dtolnay/itoa) 1.0.19 and
[zmij](https://github.com/dtolnay/zmij) 1.0.23, used under the MIT License:

```text
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

[memchr](https://github.com/BurntSushi/memchr) 2.8.4, used under the MIT License:

```text
The MIT License (MIT)

Copyright (c) 2015 Andrew Gallant

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

## Rust standard library

<https://www.rust-lang.org>. Copyright (c) The Rust Project Contributors, under the MIT License or the
Apache License 2.0, with parts by others. The full texts are in `licenses/RUST-STD-COPYRIGHT.html` in
Murmur's download, and in `share/doc/rust/COPYRIGHT-library.html` of the Rust that builds it.

## Common names

`crates/words/data/names.txt` was made from public data of the United States government: family names
of the 2010 census, and first names from the Social Security list.

It also includes common Belgian names from [Statbel](https://statbel.fgov.be/en) (Statistics Belgium),
under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/):
[Family names of the total population by municipality](https://statbel.fgov.be/en/open-data/family-names-total-population-municipality)
(2026) and
[First names of the total population by municipality](https://data.europa.eu/data/datasets/nodeid6397)
(2025, men and women). Changes: counts were added up across all municipalities (combining men and
women for first names, case-insensitively), cut off at 200 or more people, lower-cased, split at spaces
and hyphens with accents kept, deduplicated, and merged with the United States list.

## Test recording

`murmur doctor` and `murmur setup` transcribe 11 seconds of President Kennedy's inaugural address of January 20,
1961. The John F. Kennedy Library lists
[its recording of that speech](https://www.jfklibrary.org/asset-viewer/archives/jfkwha-001) as public domain.
The piece here came with faster-whisper's tests, as `jfk.flac`, which is still in the history of this
repository. The website has the same piece as `docs/site/kennedy-1961.mp3`, and draws its loudness.

## Speech for the engine's tests, and texts

`crates/nano/tests/data/librispeech.wav` is six sentences of
[LibriSpeech](https://www.openslr.org/12) by V. Panayotov, G. Chen, D. Povey and S. Khudanpur, under
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), joined into one file. The
[README beside it](crates/nano/tests/data/README.md) says which. It is not part of Murmur's download.

The correct texts in `lab/results` and in the samples on the pages are from LibriSpeech too, under the same
licence. Changes: some are shown in lower case, joined, normalized, or with mistakes marked. The transcripts by
Murmur and faster-whisper were added.

## The speech model

The model is neither in this repository nor in the program. `murmur setup` downloads it as separate files,
together with their licences.

It is a **changed** version of
[Cohere Transcribe 2.0 Nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) by Cohere
and Cohere Labs, which is under the
[Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0.txt). The last 6 of its 24 encoder
layers were trained further, and a small layer was added in a separate file, `guess.safetensors`.
Cohere's material remains under the Apache License 2.0. Murmur's changes are under
[CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/).

The further training used [Earnings-22](https://github.com/revdotcom/speech-datasets/tree/main/earnings22)
by Rev ([Del Rio and others](https://arxiv.org/abs/2203.15591); transcripts under CC BY-SA 4.0) and
[LibriSpeech](https://www.openslr.org/12) by V. Panayotov, G. Chen, D. Povey and S. Khudanpur (CC BY
4.0). Neither recordings nor transcripts are included. Cohere Transcribe 2.0 (Apache 2.0) was used to
check corrections. Rev's licence covers the transcripts of Earnings-22. Its licence file does not speak of the
sound of the calls, and no statement about the rights to it was found. For the model files, the `NOTICE.txt`
that is downloaded with them applies.

Murmur claims no rights in the text you make with it.

## Instrument Sans

The website uses the font [Instrument Sans](https://github.com/Instrument/instrument-sans), in the file
`docs/site/instrument-sans.woff2`. Copyright 2022 The Instrument Sans Project Authors. It is under the SIL Open
Font License, Version 1.1, whose text is in `docs/site/instrument-sans-OFL.txt`. The font is not part of
Murmur's download.

## NVIDIA's kernel compiler

Murmur compiles its kernels once for your card, using NVIDIA's compiler NVRTC, version 12.9.86. **Murmur does
not contain or redistribute these files.** `murmur setup` names NVIDIA's terms, asks, and then downloads
NVIDIA's own package
[nvidia-cuda-nvrtc-cu12](https://pypi.org/project/nvidia-cuda-nvrtc-cu12/12.9.86/) from the Python
Package Index. It extracts `nvrtc64_120_0.dll`, `nvrtc-builtins64_129.dll` and NVIDIA's licence into
Murmur's own folder.

They are software of NVIDIA Corporation under the
[NVIDIA CUDA Toolkit End User License Agreement](https://docs.nvidia.com/cuda/eula/index.html), not
under Murmur's MIT License. The full text, including the notices of others, is stored next to them.
Among other things it says that they are for computers with NVIDIA graphics cards, and that only an
adult can accept it. Please do not move them out of that folder or redistribute them.

The graphics driver, with NVIDIA's CUDA in it, is already on your computer and is used as it is.
