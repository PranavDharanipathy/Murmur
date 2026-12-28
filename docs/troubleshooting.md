# Troubleshooting

**Run `murmur doctor` first.** It checks everything, downloads nothing, and tells you what to do about each
problem. Murmur's error messages also have a line that starts with `next:`. This page covers what is left.

The numbers in brackets are [exit codes](commands.md#exit-codes).

## Installing

### "murmur" is not recognized

This happens if the window was already open when you installed Murmur. Open a new one. If that does not help,
use the full path:

```powershell
& "$env:LOCALAPPDATA\Programs\Murmur\murmur.exe" doctor
```

### Running scripts is disabled on this system

Windows says this when you start the saved `install.ps1` directly. Start it like this instead. It does not
change any setting:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File install-murmur.ps1
```

### The list of versions could not be downloaded

If the message contains 403 or 429, you have reached GitHub's hourly limit. The limit applies to an IP
address, so people in the same office or school share it. Try again later, or name the version, which does not
need the list:

```powershell
& ([scriptblock]::Create((irm https://pranavdharanipathy.github.io/Murmur/install.ps1))) -Version 0.1.0
```

### The checksum is wrong

Nothing was installed. The download may have been damaged, so try once more. If the checksum is still wrong,
do not use the file, and please [open an
issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).

### The folder contains files that this script did not put there

You probably unpacked Murmur there by hand earlier. Delete that folder, or choose another one with
`-To FOLDER`.

### Windows protected your PC, or Windows does not let murmur.exe start

Murmur is not signed. See [If Windows warns you](install.md#if-windows-warns-you).

### Double-clicking only opens a window with help

Murmur is a console program. Right-click in a folder, choose "Open in Terminal", and type `murmur`.

## The graphics card (3)

### No NVIDIA card or driver is found

- Murmur needs an NVIDIA RTX card of the 30, 40 or 50 series. It cannot use AMD or Intel graphics.
- Install the newest driver from <https://www.nvidia.com/drivers> and restart the computer.
- Some laptops turn the NVIDIA card off to save power. Run `nvidia-smi` in a console to see whether it is on.
- The card is often not available in a remote desktop session or a virtual machine. Nobody has tested Murmur
  there.

### The card is too old

RTX 20, GTX and older cards lack an instruction that Murmur uses, and no setting can change that. Support for
older cards is an idea on the [roadmap](../ROADMAP.md).

### Not enough free memory on the card

Murmur needs about 1.3 GB of graphics memory. Games, browsers and other AI programs use it too. `nvidia-smi`
shows how much each one takes. Close one and try again.

### There is more than one NVIDIA card

Murmur uses the first one. To choose another, set NVIDIA's own variable. This selects the second card:

```powershell
$env:CUDA_VISIBLE_DEVICES = '1'
murmur doctor
```

Nobody has tested this with two cards.

## Downloading (6)

### The download stops or is slow

Setup retries by itself. If it gives up, run `murmur setup` again, and it will continue where it stopped.

### There is no direct internet connection

Setup uses the proxy that is set in Windows. If GitHub or PyPI is blocked, someone can put the files on a
server that you can reach. Give setup its address, which must start with `https://`:

```powershell
$env:MURMUR_DOWNLOADS = 'https://files.example.com/murmur'
murmur setup
```

The server needs all files of the release
[`model-1`](https://github.com/PranavDharanipathy/Murmur/releases/tag/model-1) and NVIDIA's package, all in
one folder: setup downloads each file from `ADDRESS/NAME`. The package keeps the name it has on PyPI,
`nvidia_cuda_nvrtc_cu12-12.9.86-py3-none-win_amd64.whl`. The names, addresses, sizes and checksums are listed
in [`crates/murmur/data/files.txt`](../crates/murmur/data/files.txt).

### The disk is full

Setup needs about 1.1 GB. To use another disk, run this first and then open a new window:

```powershell
[Environment]::SetEnvironmentVariable('MURMUR_HOME', 'D:\Murmur', 'User')
```

### "... is not Murmur's file"

Murmur's folder contains a file with a name that Murmur needs, but Murmur did not create it. Murmur never
replaces such a file. Move it somewhere else and run `murmur setup` again.

## The model or the compiler (4)

`murmur setup` checks every file and downloads the ones that are missing or damaged. If you set `MURMUR_MODEL`
or `MURMUR_NVRTC`, Murmur does not change the files in that folder. Correct the variable, or remove it and run
`murmur setup`.

## Sound files (5)

### There is no file ...

Either the console is in a different folder, or the name contains a space. Right-click the file, choose "Copy
as path", and paste that after the command, with the quotation marks:

```powershell
murmur transcribe "D:\Talks\My talk.mp3"
```

### No file matches ...

You used `*` or `?`, and no file in that folder has such a name. Without a folder, Murmur looks in the one that
the console is in. To name another one, write it before the pattern: `"D:\Talks\*.mp3"`.

### Windows cannot read this type of file

The test laptop could not read .ogg, .opus and .aiff files. The N editions of Windows may not read mp3 and
other formats either, until you add the Media Feature Pack in Windows' optional features. WAV files always
work. If you have [ffmpeg](https://ffmpeg.org), you can convert a file like this:

```powershell
ffmpeg -i talk.ogg -ar 16000 -ac 1 talk.wav
```

### The file exists, but Windows cannot read it

Another program may have it open, or it may be damaged. Try to play it in a media player. If its full path is
longer than about 250 characters, copy the file to a folder with a shorter path.

### There is no text

If Murmur heard no speech, it says `no speech found in ...`. Play the file and check that someone is speaking
English.

## The text

### Names are wrong

Give Murmur a [list of names](commands.md#a-file-with-names) and how they are pronounced.

### There are words that nobody said

This can happen with noise, music or background voices. A recording that shows the problem would help, if you
are allowed to share it, for example because it is your own voice. Please open an
[issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).

### Accented letters come out wrong

You see `Zo├½` instead of `Zoë`. Murmur writes UTF-8, but Windows PowerShell 5.1 reads it in an older encoding
when you use `>`, `|` or `$text = murmur ...`. The simplest solution is to let Murmur write the file:

```powershell
murmur transcribe talk.mp3 --output talk.txt
```

You can also change the encoding for the current window:

```powershell
[Console]::OutputEncoding = [Text.UTF8Encoding]::new()
```

`--json` is not affected.

### The output file could not be replaced

Another program, such as Word, has the old file open. Your new text is not lost: the line that starts with
`kept:` says which file it is in. Close the other program and rename that file.

## Dictation

### The microphone does not work (7)

- In Windows' settings, open System, Sound, Input. Check that the right microphone is selected and that its
  level moves when you speak.
- In Windows' settings, open Privacy & security, Microphone. "Let desktop apps access your microphone" must be
  on.
- Close other programs that may be using the microphone.

### "dictate only works in a console"

Run it in a window where you can press Enter, such as Windows Terminal or PowerShell. It does not work inside
another program or with input from a file.

### The first text is slow

The card needs a moment to wake up after a pause. On battery, Murmur lets it sleep sooner and only shows text
at pauses. Plug the laptop in, or see `--rest` and `--captions` in [the commands](commands.md#murmur-dictate).

## Still stuck?

Ask in the [discussions](https://github.com/PranavDharanipathy/Murmur/discussions), or open an
[issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose). Include what you typed, the whole
error message and the output of `murmur doctor`. Both places are public, so leave out private recordings,
private text and your user name. Murmur has only one maintainer, so an answer can take a while.

Questions about faster-whisper itself belong in [that project](https://github.com/SYSTRAN/faster-whisper).
