---
name: murmur
description: Turns speech in audio files into text on this Windows PC with the local program Murmur, and installs, checks or repairs Murmur. Use when the user wants a recording, voice memo, meeting or video transcribed locally, wants to dictate, or mentions Murmur. English only; needs an NVIDIA RTX card.
license: MIT
compatibility: Windows 11 64-bit, NVIDIA RTX 30, 40 or 50 series card, about 1 GB of downloads the first time
---

# Murmur

Speech to text on the person's own computer. Sound and text are not sent anywhere by Murmur.

## Rules

- **Ask before you download.** Installing and `murmur setup` fetch about 1 GB, and NVIDIA's terms apply to
  a part of it. Run `setup --yes` only after the person agreed to both, also when Murmur's own `next` names it. Only an
  adult may accept NVIDIA's terms.
- **Ask before you remove.** Show the person what `uninstall --dry-run` lists before you run
  `uninstall --yes`. `--keep-model` spares a new download.
- **Never start `murmur dictate`.** It opens the microphone. Tell the person to type it in a new window.
- Do not switch off Windows' protection, and do not run Murmur as administrator.
- The text may be private. Show it to the person, and send it nowhere else without asking.

## Find it

```powershell
$murmur = (Get-Command murmur -ErrorAction SilentlyContinue).Source
if (-not $murmur) { $murmur = "$env:LOCALAPPDATA\Programs\Murmur\murmur.exe" }
& $murmur doctor --json
```

If each of your commands starts a new shell, set `$murmur` again in each one. Exit code 0 and a last line with `"type":"result"` and `"ok":true`: it works. Otherwise follow `next` in
the lines with `"ok":false`, but ask before `murmur setup`. If there is no such program, ask whether Murmur is
in another folder. If not, read
https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/docs/install.md in full and follow it.

## Transcribe

```powershell
& $murmur transcribe "talk.mp3" --output "talk.txt"
& $murmur transcribe "talk.mp3" --json --output "talk.jsonl"
```

- Several files in one command load the model only once.
- WAV, mp3, m4a, aac, flac, wma, and the sound of mp4. For .ogg, .opus or .aiff make a WAV copy first.
- `--names names.txt` helps with names: one on each line, and `Caoimhe = kweeva` for how it is said.
- Use `--output` for long recordings and for letters with accents.
- The text has mistakes, above all in names, numbers and calls with bad sound. Say so when it matters. It
  does not say who spoke.

JSON, one object on each line: `segment` has `file`, `start`, `end` (seconds) and `text`; `file` has `file`,
`seconds`, `segments`, `text` (all of it) and `took_seconds`; `error` has `code`, `message` and `next`.

## Exit codes

0 ok (no text means that nobody speaks), 1 unexpected, 2 wrong arguments or no `--yes`, 3 no suitable NVIDIA card or
driver, or too little free memory on it, 4 model or compiler missing or damaged (`murmur setup`, after
asking), 5 sound missing or unreadable, 6 network (run `setup` again, it goes on where it was), 7
microphone, 130 stopped.

More: https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/docs/commands.md
