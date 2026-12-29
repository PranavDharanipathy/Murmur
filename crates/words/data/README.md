# Data

`english.json`: British to American spelling, copied unchanged from OpenAI's Whisper 20250625
(`whisper/normalizers/english.json`). The rules in `src/normalizer.rs` and `src/numbers.rs` are
a translation of `whisper/normalizers/english.py`. Both are under this license:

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

`unicode.txt`: facts from the Unicode Character Database 15.0 (Copyright 1991-2023 Unicode, Inc.; the
license is in `LICENSE-UNICODE`), written from Python 3.12's `unicodedata`.
All numbers are hexadecimal, and every entry is `first.count.value`:

- first part: runs of characters of one kind: L letter, D decimal digit, N other number,
  M accent (category Mn), S other mark, symbol or punctuation
- second part: what NFKD makes of a character; in a run, each next character has the next result.
  Hangul is left out, because it can be computed.

`names.txt` holds common names in lower case, one per line, for `known.rs`:

- United States (public data of the United States government): family names that at least 1,000 people
  had in the 2010 United States census, and first names from the United States Social Security list of
  the 1,000 most given ones of each year, 1880 to 2008.
- Belgium ([Statbel](https://statbel.fgov.be/en), Statistics Belgium, under
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)):
  - [Family names of the total population by municipality](https://statbel.fgov.be/en/open-data/family-names-total-population-municipality)
    (2026)
  - [First names of the total population by municipality](https://data.europa.eu/data/datasets/nodeid6397)
    (2025, men and women)

  Changes made to the Statbel data: counts were added up across all municipalities (combining men and
  women for first names, case-insensitively), cut off at 200 or more people, lower-cased, split at
  spaces and hyphens with accents kept, deduplicated, sorted, and merged with the United States list.

Names that are common elsewhere can still be missing.
