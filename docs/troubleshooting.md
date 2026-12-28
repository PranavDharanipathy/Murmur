# When something does not work

**First run `murmur doctor`.** It downloads nothing, does not open the microphone, and says for each
trouble what to do next. Every error of Murmur has a line `next:` too. This page is for what is left.

The numbers in brackets are [exit codes](commands.md#exit-codes).

## Installing

### "murmur" is not recognized

The window was open before Murmur was installed. Open a new one. If that does not help, use the full path:

```powershell
& "$env:LOCALAPPDATA\Programs\Murmur\murmur.exe" doctor
```

### Running scripts is disabled on this system

Windows says that when you start the saved `install.ps1` directly. Start it like this. It changes no
setting:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File install-murmur.ps1
```

### The list of versions could not be downloaded

If the message has the number 403 or 429: GitHub answers a limited number of such questions in an hour for one
internet address, which people in an office or school share. Try again later, or name the version, which needs
no list:

```powershell
& ([scriptblock]::Create((irm https://pranavdharanipathy.github.io/Murmur/install.ps1))) -Version 0.1.0
```

### The checksum is wrong

Nothing was installed. Try once more: the download may have been damaged. If it stays wrong, do not use the
file, and please [tell us](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).

### The folder has files in it that this script did not put there

You probably unpacked a Murmur there by hand. Delete that folder, or choose another one with `-To FOLDER`.

### Windows protected your PC, or Windows does not let murmur.exe start

Murmur is not signed. [What to do then](install.md#if-windows-warns-you).

### A double click opens a window that only shows help

Murmur works in a console. Right-click in a folder, choose "Open in Terminal", and type `murmur`.

## The card (3)

### No NVIDIA card or driver is found

- Murmur needs an NVIDIA RTX card of the 30, 40 or 50 series. It cannot use AMD or Intel graphics.
- Get the newest driver from <https://www.nvidia.com/drivers> and restart the computer.
- Some laptops switch the NVIDIA card off to save power. `nvidia-smi` in a console shows whether it is on.
- Through a remote desktop or in a virtual machine there is often no card. Nobody has tested that.

### The card is too old

RTX 20, GTX and older cards lack an instruction that Murmur's kernels use. No setting helps.
[Older cards are on the roadmap](../ROADMAP.md).

### Too little free memory on the card

Murmur needs about 1.3 GB of the card's memory. Games, browsers and other AI programs use it as well.
`nvidia-smi` shows who has how much. Close one, then try again.

### There are several NVIDIA cards

Murmur takes the first one. NVIDIA's own variable chooses another, here the second:

```powershell
$env:CUDA_VISIBLE_DEVICES = '1'
murmur doctor
```

Nobody has tested this with two cards.

## Downloading (6)

### The download stops, or is slow

Run `murmur setup` again. It goes on where it was. While it runs it also tries again by itself.

### There is no direct way to the internet

`setup` uses the proxy that is set in Windows. If GitHub or PyPI is blocked, somebody can put the files on a
server that you can reach, and you name its address, which must begin with `https://`:

```powershell
$env:MURMUR_DOWNLOADS = 'https://files.example.com/murmur'
murmur setup
```

It needs all files of the release
[`model-1`](https://github.com/PranavDharanipathy/Murmur/releases/tag/model-1) and NVIDIA's package. Their
names, addresses, sizes and checksums are in
[`crates/murmur/data/files.txt`](../crates/murmur/data/files.txt).

### The disk is full

`setup` needs about 1.1 GB. To use another disk, before you run it:

```powershell
[Environment]::SetEnvironmentVariable('MURMUR_HOME', 'D:\Murmur', 'User')
```

Then open a new window.

### A file is not Murmur's

In Murmur's folder lies a file that has the name of one of its files, or of a half-finished download, but that Murmur did not make. It never replaces such a
file. Move it away, then run `murmur setup`.

## The model or the compiler (4)

`murmur setup` checks every file and gets again what is missing or damaged. If you set `MURMUR_MODEL` or
`MURMUR_NVRTC` yourself, the folder is yours: correct the variable, or remove it and run `murmur setup`.

## Sound files (5)

### There is no file ...

The name may be right, but the console looks in another folder, or the name has a space in it. Right-click the
file, choose "Copy as path", and paste that after the command. Keep the quotation marks:

```powershell
murmur transcribe "D:\Talks\My talk.mp3"
```

### Windows does not know this kind of file

.ogg, .opus and .aiff were refused on the test laptop. Windows without media features (the N editions) may
refuse mp3 and others too, until you add the Media Feature Pack in Windows' optional features. A WAV file
always works. With [ffmpeg](https://ffmpeg.org), if you have it:

```powershell
ffmpeg -i talk.ogg -ar 16000 -ac 1 talk.wav
```

### The file is there, but Windows cannot read it

Another program may have it open, or it is damaged: try it in a media player. If its whole path is longer than
about 250 letters, copy it to a shorter folder.

### There is no text

Murmur says `nobody speaks in ...` if it heard no speech. Listen to the file: is anybody speaking English in
it?

## The text

### Names are wrong

Give Murmur a [list of names](commands.md#a-file-with-names), with how they are said.

### There are words that nobody said

That can happen with noise, music or voices in the background. If you can share such a recording, because it
is your own voice or free for everybody, it helps us. Please tell us in an
[issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).

### Letters with accents come out wrong

You see `Zo├½` in place of `Zoë`. Murmur writes UTF-8, but Windows PowerShell 5.1 reads the output of programs in
an older encoding when you use `>`, `|` or `$text = murmur ...`. The simplest cure:

```powershell
murmur transcribe talk.mp3 --output talk.txt
```

Or tell PowerShell, for this window:

```powershell
[Console]::OutputEncoding = [Text.UTF8Encoding]::new()
```

`--json` is safe either way.

### The output file could not be replaced

Another program, such as Word, has the old one open. The new text is not lost: the line `kept:` of the
error names the file that it is in. Close the other program, then give that file the name you want.

## Dictation

### The microphone does not work (7)

- Windows' settings: System, Sound, Input. Is the right microphone chosen, and does its bar move?
- Windows' settings: Privacy & security, Microphone. "Let desktop apps access your microphone" must be on.
- Another program may have the microphone for itself. Close it.

### "dictate only works in a console"

It must run in a window where you can press Enter: Windows Terminal or PowerShell, not inside another program
and not with input from a file.

### The first text is slow

After a rest the card must wake up. On battery Murmur lets it sleep sooner, and shows text only at pauses.
Plug the laptop in, or see `--rest` and `--captions` in [the commands](commands.md#murmur-dictate).

## Still stuck

Ask in the [discussions](https://github.com/PranavDharanipathy/Murmur/discussions), or open an
[issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose) with what you typed, the whole
message and the report of `murmur doctor`.
