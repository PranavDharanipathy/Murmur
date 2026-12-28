---
name: murmur
description: Transcribes audio files to text on this Windows PC with the local program Murmur, and installs, checks or repairs Murmur. Use when the user wants a recording, voice memo, meeting or video transcribed locally, wants to dictate, or mentions Murmur. English only; needs an NVIDIA RTX card.
license: MIT
compatibility: Windows 11 64-bit, NVIDIA RTX 30, 40 or 50 series card, about 1 GB of downloads the first time
---

# Murmur

Murmur is a speech-to-text program that runs on the user's own computer. It does not send audio or text
anywhere.

## Rules

- **Ask before you download.** Installing Murmur and running `murmur setup` download about 1 GB, and NVIDIA's
  terms cover part of it. Run `setup --yes` only after the person has agreed to both, even if a `next` message
  suggests it. Only an adult may accept NVIDIA's terms.
- **Ask before you uninstall.** Show the person the output of `uninstall --dry-run` before you run
  `uninstall --yes`. `--keep-model` avoids downloading the model again.
- **Never start `murmur dictate`.** It opens the microphone. Tell the person to run it in a new window.
- Do not turn off Windows' protection, and do not run Murmur as administrator.
- The transcript may be private. Show it to the person, and do not send it anywhere else without asking.

## Find Murmur

```powershell
$murmur = (Get-Command murmur -ErrorAction SilentlyContinue).Source
if (-not $murmur) { $murmur = "$env:LOCALAPPDATA\Programs\Murmur\murmur.exe" }
& $murmur doctor --json
```

If each of your commands runs in a new shell, set `$murmur` again every time.

Murmur works if the exit code is 0 and the last line has `"type":"result"` and `"ok":true`. Otherwise follow
`next` in the lines with `"ok":false`, but ask before you run `murmur setup`. If the program is not there, ask
whether Murmur is installed in another folder. If it is not installed, read all of
https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/docs/install.md and follow it.

## Transcribe

```powershell
& $murmur transcribe "talk.mp3" --output "talk.txt"
& $murmur transcribe "talk.mp3" --json --output "talk.jsonl"
```

- Put several files in one command, so the model is loaded only once.
- Murmur reads WAV, mp3, m4a, aac, flac, wma and mp4. Convert .ogg, .opus and .aiff files to WAV first.
- `--names names.txt` helps with names. Write one per line, with the pronunciation if needed:
  `Caoimhe = kweeva`.
- Use `--output` for long recordings and for text with accented letters.
- Transcripts contain mistakes, especially in names, numbers and calls with poor sound. Say so when it
  matters. They do not show who is speaking.

With `--json`, each line is one object. `segment` has `file`, `start`, `end` (in seconds) and `text`. `file`
has `file`, `seconds`, `segments`, `text` (the whole transcript) and `took_seconds`. `error` has `code`,
`message` and `next`.

## Exit codes

| code | meaning |
|---|---|
| 0 | success. No text means that nobody speaks in the file |
| 1 | unexpected error |
| 2 | wrong arguments, or `--yes` is missing |
| 3 | no suitable NVIDIA card or driver, or not enough free memory on the card |
| 4 | model or compiler missing or damaged. Run `murmur setup`, after asking |
| 5 | sound file missing or unreadable |
| 6 | network. Run `setup` again; it continues where it stopped |
| 7 | microphone |
| 130 | stopped with Ctrl-C |

More: https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/docs/commands.md
