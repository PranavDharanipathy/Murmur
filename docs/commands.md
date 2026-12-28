# Commands

Everything that `murmur` understands, for version 0.1.0. `murmur COMMAND --help` says the same in
short. To install it, see [install.md](install.md).

| command | what it does | network | microphone |
|---|---|---|---|
| [`murmur setup`](#murmur-setup) | gets the speech model and the compiler, prepares the card | **yes** | no |
| [`murmur transcribe FILE...`](#murmur-transcribe) | writes the text of sound files | no | no |
| [`murmur dictate`](#murmur-dictate) | writes what you say | no | **after you press Enter** |
| [`murmur doctor`](#murmur-doctor) | checks whether everything works | no | no |
| [`murmur uninstall`](#murmur-uninstall) | deletes what setup made | no | no |
| `murmur --help`, `murmur COMMAND --help` | help | no | no |
| `murmur --version` | prints `murmur 0.1.0` | no | no |

## What holds for all commands

- **Standard output** has the result and nothing else: the text, the report of `doctor`, or with
  `--json` one JSON object on each line. Everything else goes to **standard error**.
- An **error** has two lines on standard error, what is wrong and what to do next:

  ```
  error: the speech model is missing: %LOCALAPPDATA%\Murmur\model\model.safetensors
  next:  murmur setup
  ```

  If a part of a text was written to a file before something broke off, a third line `kept:` gives the
  whole path of that file. It can have your user name in it; the folders in the other two lines hide it.

- **Nobody is asked** if standard input is not a console. `setup` and `uninstall` then need `--yes`.
- `-h` is `--help`, `-V` is `--version`, `murmur help COMMAND` is `murmur COMMAND --help`.
- For `setup`, `transcribe`, `doctor` and `uninstall`: after `--`, everything is a file name, also if it
  begins with `-`. Options with a value take both `--names FILE` and `--names=FILE`.
- Text is UTF-8. See [letters with accents](troubleshooting.md#letters-with-accents-come-out-wrong) for
  Windows PowerShell.

### Exit codes

These numbers will keep their meaning.

| code | meaning | next step |
|---|---|---|
| 0 | all is well. Also: nobody speaks in the file | |
| 1 | something unexpected, for example a full disk; the text is complete but `FILE` could not be replaced (the message says where the text is); or the answer to `setup` was no | read the message, then `murmur doctor` |
| 2 | wrong arguments, a names file or output file that cannot be used, a wrong address in `MURMUR_DOWNLOADS`, or no console and no `--yes` | read `next:`, or `murmur COMMAND --help` |
| 3 | no suitable NVIDIA card or driver, or too little free memory on the card | newest driver, or close other programs that use the card |
| 4 | the model or the compiler is missing or damaged | `murmur setup` |
| 5 | a sound file is missing or cannot be read. With several files the others were still written | give the whole path, in quotation marks; make a WAV copy |
| 6 | network, or a server gave something else than expected | `murmur setup` again, which goes on where it was |
| 7 | the microphone does not work | Windows' settings for sound and privacy |
| 130 | stopped with Ctrl-C. A text that `--output` had begun is kept | run the command again |

### JSON

Every object has `"schema":1` and a `"type"`. The number goes up if a field changes its meaning or
goes away; new fields and new types may come at any time, so skip what you do not know. The order of
the fields means nothing. Letters outside English are written as `\u....`, which every JSON reader
understands.

With `--json`, an error is also an object on standard output, besides its lines on standard error:

```json
{"code":5,"message":"there is no file no.wav","next":"give the whole path, in quotation marks if it has spaces","schema":1,"type":"error"}
```

`code` is the exit code, `message` says what is wrong, and `next` is the next command or a piece of
advice. `kept` is there only if a text was kept, and is the whole path of its file.

## murmur setup

```
murmur setup [--yes] [--json]
```

Gets the speech model (922 MB, from Murmur's releases on GitHub) and NVIDIA's kernel compiler (76 MB, from
NVIDIA's package on PyPI), compares size and SHA-256 of every file with the list inside the program,
prepares the graphics card, and writes a short built-in recording as a test. It first says what it will
download, and asks. Your yes also accepts [NVIDIA's terms](https://docs.nvidia.com/cuda/eula/), which only
an adult may do. If everything is there, it only checks and tests.

- After a break it goes on where it was, also after Ctrl-C.
- Two at once are safe: the second waits for the first.
- It never replaces a file that it did not make.
- `murmur download` is another name for it.

| option | |
|---|---|
| `--yes` | does not ask. Needed if no person sits at the console. It also stands for your yes to [NVIDIA's terms](https://docs.nvidia.com/cuda/eula/) |
| `--json` | one JSON object on each line |

| JSON type | fields |
|---|---|
| `plan` | `bytes` still to come, `model` (names of the files), `model_from`, `compiler` (true if NVIDIA's package is needed), `compiler_from`, `compiler_terms`, `folder`. Only if something is missing |
| `progress` | `file`, `bytes` so far, `of`. At most every 5 seconds, and at the end of a file |
| `trouble` | `file`, `message`. It tries again by itself, or the server sends all of a file again |
| `file` | `file`, `bytes`: this one is there and right |
| `prepare` | the card is being prepared. `seconds` is 0 at first, and it comes again every 10 seconds until `done` |
| `done` | `downloaded` (false if all was there), `prepare_seconds` |

## murmur transcribe

```
murmur transcribe FILE... [--json] [--output FILE] [--names FILE]
```

Writes the text of one or more sound files, one line for each piece between pauses. A piece is at most
15 seconds long. Any length works, in English.

| option | |
|---|---|
| `--json` | one JSON object on each line |
| `--output FILE` | writes to this file instead of the screen. It appears when all of it is written, and replaces an older one. If that is not possible, Murmur says so before it begins, or [at the end](#if-the-work-breaks-off) |
| `--names FILE` | [names to expect](#a-file-with-names) |

**Which files:** WAV is read directly: 8, 16, 24 or 32 bits or real numbers, any number of channels, 1
to 768 kHz. mp3, m4a, aac, flac, wma, the sound of mp4 and whatever else your Windows can play goes
through Windows. .ogg, .opus and .aiff were refused on the test laptop.

**Several files:** their texts come in the order of the names, with an empty line between them. A file
that cannot be read does not stop the others, and the exit code is then 5. The model is loaded only
once, so this is quicker than one command for each. `*` and `?` in a file name stand for other letters.
A pattern that fits no file counts as one missing file. For example:

```powershell
murmur transcribe *.mp3 --output texts.txt
```

One text file for each, in PowerShell:

```powershell
Get-ChildItem *.mp3 | ForEach-Object { murmur transcribe $_.FullName --output "$($_.BaseName).txt" }
```

| JSON type | fields |
|---|---|
| `segment` | `file`, `start` and `end` in seconds, `text`. One for each piece, as soon as it is written |
| `file` | `file`, `seconds` of sound, `segments` (how many), `text` (all of them, joined), `took_seconds` without loading. The last one of each file |
| `error` | as above. With several files, one for each unreadable file, with its name in `file`, and one at the very end without `file` |

```json
{"end":11.0,"file":"speech.wav","schema":1,"start":0.35,"text":"And so, my fellow Americans, ask not what your country can do for you, ask what you can do for your country.","type":"segment"}
{"file":"speech.wav","schema":1,"seconds":11.0,"segments":1,"text":"And so, my fellow Americans, ask not what your country can do for you, ask what you can do for your country.","took_seconds":0.03,"type":"file"}
```

With `--output` these lines go into the file. Only the error that ends the command still goes to
standard output.

### If the work breaks off

If a sound file is damaged in its middle, the disk is full, or you press Ctrl-C, what `--output` has
written by then stays in a file beside it, whose name ends in a number and `.part`. An older file with
the name that you gave is not touched, and the line `kept:` says where the text is. The same happens if
the text is complete, but the older file cannot be replaced. Nothing is left if no word was written yet.

### Notes

If nobody speaks in a file, there is no text and the exit code is 0. A `note:` on standard error says so;
with `--json` there is no note, but `segments` is 0.
A `note:` also tells when the end of a file seems to be missing, but only for files that state their length: mp4,
m4a, wma, flac, webm, mkv, plain WAV, and mp3 with a table of contents.

### A file with names

Plain text as Notepad saves it (UTF-8, or "Unicode"), one name on each line. If it is not plain how a name
is said, write that after
`=`, with commas between several ways:

```
Kaliko
Caoimhe = kweeva, keeva
```

Murmur writes such a name where it heard something that sounds like it. That can also go wrong: a
name on the list may replace another word that sounds alike. So list the names you expect, not every
name you know.

## murmur dictate

```
murmur dictate [options]
```

Speak, and the text appears in the console. The microphone is off until you press Enter, and off again
after the next Enter. `q` and Enter ends the program, and so does Ctrl-C. Sound stays in memory until
its phrase is written; nothing is saved or sent. To keep the words, mark and copy them in the window.

It works only in a console, so a file or a pipe cannot switch the microphone on by accident. A program that
controls your console could press Enter for you, as in any other program. There is no `--json`. The usual
option is `--names FILE`, as [above](#a-file-with-names). The others are for people who want to try things:

| option | without it | |
|---|---|---|
| `--keep-common` | off | needs `--names`. A common name that was heard, such as Miller, only gives way to a listed one if the sound is clear. Fewer false names if the list sounds like common names, but a few right ones less |
| `--awake SECONDS` | 0.1 | longest time without work for the card while listening. 0 lets it sleep, which saves power and makes the next text slower |
| `--rest SECONDS` | never; 120 on battery | lets the card sleep after this long without any sound |
| `--captions 0` | 1; 0 on battery | shows no text while you talk, only at pauses, to save power |
| `--instant N` | 2 | shows a draft at once if at most N blocks of sound (32 ms each) follow it, and then checks it. 0: never |
| `--deadline MS` | 70 | shows an unfinished text after this time |
| `--first-after N` | 1 | quiet blocks of 32 ms before the first text |
| `--pad N` | 0 | lets the first text hear N more blocks like the last quiet one |
| `--normal` | off | does not raise Murmur above other programs when the computer is busy |

A first text may be put right a moment later. That is meant to be so.

## murmur doctor

```
murmur doctor [--json]
```

Checks Windows, the card, its driver and free memory, every file of the model and the compiler, and
writes a short built-in recording. It downloads nothing and never opens the microphone. The exit code
is that of the first trouble, or 0.

```
ok     murmur       0.1.0
ok     windows      Windows 11, build 26300
ok     card         NVIDIA GeForce RTX 5070 Laptop GPU, 8123 MB, sm_120, driver 617.42 (CUDA 13.4)
ok     card memory  7013 MB free, Murmur needs 1300
ok     model        all files are right, in %LOCALAPPDATA%\Murmur\model
ok     compiler     NVRTC 12.9, all files are right
ok     test         11 s of speech written in 32 ms, after 1.6 s to load
Murmur works.
```

You can paste the report into an issue: it shows `%LOCALAPPDATA%`, `%USERPROFILE%` or `%USERNAME%` in place
of your own folders and your user name. If you moved Murmur's folders elsewhere, look at their names before
you paste.

The last line is one of:

- `Murmur works.`
- `Murmur works, but not all is as it should be.` For example, the compiler is missing, but the
  prepared kernels are still there.
- `Murmur does not work yet.`

| JSON type | fields |
|---|---|
| `check` | `name` (`murmur`, `windows`, `card`, `card memory`, `model`, `compiler`, `test`), `ok`, `value`, `next` (null if all is well). `card memory` is left out if `card` failed, and `test` if `card`, `card memory` or `model` failed |
| `result` | `ok`, `code`. The last line |

## murmur uninstall

```
murmur uninstall [--yes] [--keep-model] [--dry-run]
```

Shows the files that Murmur made in its own folder, asks, and deletes them. It deletes nothing else,
also not your files in the same folder. The program itself stays; it says where that is.
[Removing all of Murmur](install.md#remove-murmur) has the second step.

| option | |
|---|---|
| `--yes` | does not ask. For programs, after the person has seen the list and agreed |
| `--keep-model` | leaves the speech model, the largest part |
| `--dry-run` | only shows what it would delete |

It writes to standard error only and has no `--json`.

## Folders

| folder | what is in it | size |
|---|---|---|
| `%LOCALAPPDATA%\Programs\Murmur` | the program, put there by the installer | a few MB |
| `%LOCALAPPDATA%\Murmur\model` | the speech model and its licences | 922 MB |
| `%LOCALAPPDATA%\Murmur\compiler` | two files of NVIDIA's compiler, and NVIDIA's licence | 97 MB |
| `%LOCALAPPDATA%\Murmur\kernels` | what was prepared for your card and driver. May be deleted; it is made again | about 6 MB |

`%LOCALAPPDATA%\Murmur\murmur-files.txt` lists what Murmur made there. `uninstall` goes by it, so please
leave it.

## Variables

| variable | |
|---|---|
| `MURMUR_HOME` | another folder in place of `%LOCALAPPDATA%\Murmur`, for example on another disk |
| `MURMUR_MODEL` | a folder with the speech model. Then `setup` does not fill it and `uninstall` does not touch it |
| `MURMUR_NVRTC` | the same for a folder with NVIDIA's compiler (`nvrtc64_*.dll`) |
| `MURMUR_CACHE` | another folder for the prepared kernels |
| `MURMUR_DOWNLOADS` | `setup` takes every file from this address instead, NVIDIA's package too. It must begin with `https://`; `http://` works only for this computer itself. The checksums stay the same, so a mirror cannot slip in other files |

An empty variable counts as none. The last three folder variables win over `MURMUR_HOME`. To set one
for good, in PowerShell:

```powershell
[Environment]::SetEnvironmentVariable('MURMUR_HOME', 'D:\Murmur', 'User')
```

New windows know it. Set it before `murmur setup`; what is already in the old folder is not moved.

## For people who work on Murmur

`murmur dev-list FOLDER` prints the list of files, sizes and checksums for a model folder, and
`murmur dev-compile 86 120` compiles the kernels for other cards without running them. They are not in
the help and may change at any time.
