# Commands

This page describes every command of Murmur 0.1.0. `murmur COMMAND --help` prints a short version. To install
Murmur, see [install.md](install.md).

| command | what it does | network | microphone |
|---|---|---|---|
| [`murmur setup`](#murmur-setup) | downloads the speech model and the compiler, and prepares the card | **yes** | no |
| [`murmur transcribe FILE...`](#murmur-transcribe) | transcribes sound files | no | no |
| [`murmur dictate`](#murmur-dictate) | transcribes what you say | no | **after you press Enter** |
| [`murmur doctor`](#murmur-doctor) | checks whether everything works | no | no |
| [`murmur uninstall`](#murmur-uninstall) | deletes what setup downloaded and created | no | no |
| `murmur --help`, `murmur COMMAND --help` | prints help | no | no |
| `murmur --version` | prints `murmur 0.1.0` | no | no |

## Conventions

**Output.** Standard output contains only the result: the text, the report of `doctor`, or with `--json` one
JSON object per line. Everything else goes to standard error. All text is UTF-8. If accented letters look
wrong in Windows PowerShell, see [troubleshooting](troubleshooting.md#accented-letters-come-out-wrong).

**Errors.** An error is printed to standard error as two lines, what is wrong and what to do next:

```
error: the speech model is missing: %LOCALAPPDATA%\Murmur\model\model.safetensors
next:  murmur setup
```

If part of a transcript had already been written to a file, a third line starting with `kept:` gives the full
path of that file. The first two lines hide your user name, but this path can contain it.

**Questions.** `setup` and `uninstall` ask before they act. If standard input is not a console, nobody can
answer, so they need `--yes`.

**Options.** `-h` is short for `--help`, and `-V` for `--version`. `murmur help COMMAND` is the same as
`murmur COMMAND --help`. An option with a value can be written `--names FILE` or `--names=FILE`. For all
commands except `dictate`, everything after `--` is treated as a file name, even if it starts with `-`.

### Exit codes

The meaning of these numbers will not change.

| code | meaning | what to do |
|---|---|---|
| 0 | success. This includes a file without speech | |
| 1 | something unexpected, such as a full disk. Also: the transcript is complete, but the output file could not be replaced (the message says where the text is), or you answered no to `setup` | read the message, then run `murmur doctor` |
| 2 | wrong arguments, a names file or output file that cannot be used, a bad address in `MURMUR_DOWNLOADS`, or no console and no `--yes` | read the `next:` line, or run `murmur COMMAND --help` |
| 3 | no suitable NVIDIA card or driver, or not enough free memory on the card | install the newest driver, or close other programs that use the card |
| 4 | the model or the compiler is missing or damaged | run `murmur setup` |
| 5 | a sound file is missing or cannot be read. If you gave several files, the others were still transcribed | give the full path in quotation marks, or convert the file to WAV |
| 6 | network error, or a server sent something unexpected | run `murmur setup` again. It continues where it stopped |
| 7 | the microphone does not work | check Windows' settings for sound and privacy |
| 130 | stopped with Ctrl-C. Text already written by `--output` is kept | run the command again |

### JSON

Every object has `"schema":1` and a `"type"`. The schema number goes up if a field is removed or changes its
meaning. New fields and types can appear at any time, so ignore the ones you do not know. The order of the
fields has no meaning. Non-ASCII letters are written as `\u....`, which every JSON parser understands.

With `--json`, an error is also written to standard output as an object, in addition to the lines on standard
error:

```json
{"code":5,"message":"there is no file no.wav","next":"use the full path, in quotation marks if it contains spaces","schema":1,"type":"error"}
```

`code` is the exit code, `message` says what is wrong, and `next` is a command or a piece of advice. The field
`kept` is only present if part of a transcript was saved, and contains the full path of that file.

## murmur setup

```
murmur setup [--yes] [--json]
```

Downloads the speech model (922 MB, from Murmur's releases on GitHub) and NVIDIA's kernel compiler (76 MB,
from NVIDIA's package on PyPI). It first shows what it will download and asks for confirmation. Answering yes
also accepts [NVIDIA's terms](https://docs.nvidia.com/cuda/eula/), and you must be an adult to accept them.

Setup checks the size and SHA-256 of every file against a list inside the program. It then prepares the
graphics card and transcribes a short built-in recording as a test. If everything is already there, it only
checks and tests.

If setup is interrupted, even with Ctrl-C, run it again and it continues where it stopped. If two run at the
same time, the second waits for the first. Setup never replaces a file that it did not create.
`murmur download` is another name for this command.

| option | |
|---|---|
| `--yes` | does not ask. Needed when nobody can answer, for example in a script. It also accepts [NVIDIA's terms](https://docs.nvidia.com/cuda/eula/) on your behalf |
| `--json` | prints one JSON object per line |

| JSON type | fields |
|---|---|
| `plan` | `bytes` left to download, `model` (names of the files), `model_from`, `compiler` (true if NVIDIA's package is needed), `compiler_from`, `compiler_terms`, `folder`. Only printed if something is missing |
| `progress` | `file`, `bytes` so far, `of`. At most every 5 seconds, and at the end of each file |
| `trouble` | `file`, `message`. There was a problem and setup is trying again, or the server is sending a whole file again |
| `file` | `file`, `bytes`. This file is complete and correct |
| `prepare` | the card is being prepared. `seconds` starts at 0, and the object is repeated every 10 seconds until `done` |
| `done` | `downloaded` (false if nothing was missing), `prepare_seconds` |

## murmur transcribe

```
murmur transcribe FILE... [--json] [--output FILE] [--names FILE]
```

Transcribes one or more sound files in English, of any length. It writes one line for each piece of speech
between pauses. A piece is at most 15 seconds long.

| option | |
|---|---|
| `--json` | prints one JSON object per line |
| `--output FILE` | writes to this file instead of the screen. The file appears when the transcript is complete, and replaces an older file with the same name. If that will not be possible, Murmur says so before it starts, or [at the end](#if-the-work-is-interrupted) |
| `--names FILE` | [a list of names to expect](#a-file-with-names) |

**File types.** Murmur reads WAV files directly: 8, 16, 24 or 32 bits or floating point, any number of
channels, 1 to 768 kHz. It reads mp3, m4a, aac, flac, wma, mp4 and other formats that your Windows can play
through Windows. The test laptop could not read .ogg, .opus and .aiff files.

**Several files.** The transcripts come in the order of the files, separated by an empty line. If a file
cannot be read, Murmur continues with the others and returns exit code 5 at the end. This is faster than one
command per file, because the model is loaded only once. File names can contain the wildcards `*` and `?`. A
pattern that matches nothing counts as a missing file.

```powershell
murmur transcribe *.mp3 --output texts.txt
```

To get a separate text file for each recording, in PowerShell:

```powershell
Get-ChildItem *.mp3 | ForEach-Object { murmur transcribe $_.FullName --output "$($_.BaseName).txt" }
```

| JSON type | fields |
|---|---|
| `segment` | `file`, `start` and `end` in seconds, `text`. One for each piece of speech, as soon as it is ready |
| `file` | `file`, `seconds` (length of the recording), `segments` (how many), `text` (all of them, joined), `took_seconds` (without loading). The last object for each file |
| `error` | as described above. With several files there is one for each file that cannot be read, with its name in `file`, and one at the very end without `file` |

```json
{"end":11.0,"file":"speech.wav","schema":1,"start":0.35,"text":"And so, my fellow Americans, ask not what your country can do for you, ask what you can do for your country.","type":"segment"}
{"file":"speech.wav","schema":1,"seconds":11.0,"segments":1,"text":"And so, my fellow Americans, ask not what your country can do for you, ask what you can do for your country.","took_seconds":0.03,"type":"file"}
```

With `--output`, these lines go into the file. Only an error that ends the command is still written to
standard output.

### If the work is interrupted

If a sound file is damaged, the disk is full, or you press Ctrl-C, the text written so far by `--output` is
kept. It stays in a file next to the one you named, with a name that ends in a number and `.part`, and the
`kept:` line says where. An older file with the name you gave is not touched. The same happens if the
transcript is complete but the older file cannot be replaced. If there was no text yet, no file is left.

### Notes on standard error

If a file contains no speech, there is no text and the exit code is 0. A line starting with `note:` says so.
With `--json` there is no note, but `segments` is 0.

Another `note:` warns you if the end of a file seems to be missing. This only works for files that state their
length: mp4, m4a, wma, flac, webm, mkv, plain WAV, and mp3 with a table of contents.

### A file with names

A names file is a plain text file as Notepad saves it (UTF-8 or "Unicode"), with one name per line. If the
pronunciation is not obvious, add it after `=`. Separate several pronunciations with commas:

```
Kaliko
Caoimhe = kweeva, keeva
```

Murmur writes one of these names where it heard something that sounds like it. This can also go wrong: a name
on the list may replace another word that sounds similar. So list the names you expect in the recording, not
every name you know.

## murmur dictate

```
murmur dictate [options]
```

Transcribes what you say into the console. The microphone is off until you press Enter, and off again when you
press Enter a second time. `q` and Enter ends the program, and so does Ctrl-C. To keep the text, select and
copy it in the window. Sound stays in memory until its phrase has been transcribed, and nothing is saved or
sent.

The first text of a phrase is a draft, and Murmur may correct it a moment later.

Dictation only works in a console, so a file or a pipe cannot turn on the microphone by accident. A program
that controls your console could press Enter for you, but that is true of any console program. There is no
`--json`.

The most useful option is `--names FILE`, [as above](#a-file-with-names). The others are for experiments:

| option | default | |
|---|---|---|
| `--keep-common` | off | needs `--names`. Replaces a common name, such as Miller, with a listed one only if the sound is clear. This gives fewer false names if your list has names that sound like common ones, but misses a few correct ones |
| `--awake SECONDS` | 0.1 | the longest time the card is left without work while listening. 0 lets it sleep, which saves power but delays the next text |
| `--rest SECONDS` | never; 120 on battery | lets the card sleep after this much time without sound |
| `--captions 0` | 1; 0 on battery | shows text only at pauses, not while you speak, to save power |
| `--instant N` | 2 | shows a draft immediately if at most N blocks of sound (32 ms each) follow it, and then checks it. 0 turns this off |
| `--deadline MS` | 70 | shows an unfinished text after this time |
| `--first-after N` | 1 | how many quiet blocks of 32 ms come before the first text |
| `--pad N` | 0 | adds N more quiet blocks to the sound used for the first text |
| `--normal` | off | does not raise Murmur's priority when the computer is busy |

## murmur doctor

```
murmur doctor [--json]
```

Checks Windows, the card, its driver and free memory, and every file of the model and the compiler. It then
transcribes a short built-in recording. It downloads nothing and never opens the microphone. The exit code is
that of the first problem, or 0.

```
ok     murmur       0.1.0
ok     windows      Windows 11, build 26300
ok     card         NVIDIA GeForce RTX 5070 Laptop GPU, 8123 MB, sm_120, driver 617.42 (CUDA 13.4)
ok     card memory  7013 MB free, Murmur needs 1300
ok     model        all files are correct, in %LOCALAPPDATA%\Murmur\model
ok     compiler     NVRTC 12.9, all files are correct
ok     test         transcribed 11 s of speech in 32 ms, after loading for 1.6 s
Murmur works.
```

You can paste this report into an issue. It shows `%LOCALAPPDATA%`, `%USERPROFILE%` or `%USERNAME%` instead of
your own folders and user name. If you moved Murmur's folders, check their names before you paste.

The last line is one of these:

- `Murmur works.`
- `Murmur works, but there is a problem (see above).` For example, the compiler is missing, but the prepared
  kernels are still there.
- `Murmur is not working yet.`

| JSON type | fields |
|---|---|
| `check` | `name` (`murmur`, `windows`, `card`, `card memory`, `model`, `compiler`, `test`), `ok`, `value`, `next` (null if there is no problem). `card memory` is left out if `card` failed, and `test` if `card`, `card memory` or `model` failed |
| `result` | `ok`, `code`. The last line |

## murmur uninstall

```
murmur uninstall [--yes] [--keep-model] [--dry-run]
```

Lists the files that Murmur created in its own folder, asks, and deletes them. It leaves everything else
alone, including other files in the same folder. The program itself stays, and at the end Murmur says how to
remove that too. [Uninstall](install.md#uninstall) has all the steps.

| option | |
|---|---|
| `--yes` | does not ask. For scripts and agents, after the person has seen the list and agreed |
| `--keep-model` | keeps the speech model, which is the largest part |
| `--dry-run` | only shows what would be deleted |

It writes only to standard error and has no `--json`.

## Folders

| folder | contents | size |
|---|---|---|
| `%LOCALAPPDATA%\Programs\Murmur` | the program, put there by the installer | a few MB |
| `%LOCALAPPDATA%\Murmur\model` | the speech model and its licences | 922 MB |
| `%LOCALAPPDATA%\Murmur\compiler` | two files from NVIDIA's compiler, and NVIDIA's licence | 97 MB |
| `%LOCALAPPDATA%\Murmur\kernels` | kernels prepared for your card and driver. You can delete them; Murmur creates them again | about 6 MB |

`%LOCALAPPDATA%\Murmur\murmur-files.txt` lists the files that Murmur created there. `uninstall` needs it, so
please leave it in place.

## Environment variables

| variable | |
|---|---|
| `MURMUR_HOME` | a folder to use instead of `%LOCALAPPDATA%\Murmur`, for example on another disk |
| `MURMUR_MODEL` | your own folder with the speech model. `setup` and `uninstall` will not change it |
| `MURMUR_NVRTC` | the same for a folder with NVIDIA's compiler (`nvrtc64_*.dll`) |
| `MURMUR_CACHE` | another folder for the prepared kernels |
| `MURMUR_DOWNLOADS` | an address from which `setup` downloads all files, including NVIDIA's package. Each file is fetched as `ADDRESS/NAME`, without folders: see [troubleshooting](troubleshooting.md#there-is-no-direct-internet-connection). It must start with `https://`; `http://` only works for your own computer. The checksums stay the same, so a mirror cannot change the files |

An empty variable counts as not set. `MURMUR_MODEL`, `MURMUR_NVRTC` and `MURMUR_CACHE` take precedence over
`MURMUR_HOME`. To set a variable permanently, in PowerShell:

```powershell
[Environment]::SetEnvironmentVariable('MURMUR_HOME', 'D:\Murmur', 'User')
```

It applies to new windows. Set it before you run `murmur setup`, because files in the old folder are not
moved.

## For developers

`murmur dev-list FOLDER` prints the files, sizes and checksums of a model folder. `murmur dev-compile 86 120`
compiles the kernels for other cards without running them. These commands are not in the help and may change
at any time.
