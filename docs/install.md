# Install Murmur

For people, and for software agents that install it for somebody. Follow the steps in order. All
commands are for PowerShell, and none needs administrator rights.

**Goal:** `murmur doctor` ends with exit code 0 and its last line is `Murmur works.`

| | |
|---|---|
| Computer | 64-bit Windows 11 with an Intel or AMD processor. Windows 10 may work, but nobody has tried |
| Card | NVIDIA RTX 30, 40 or 50 series, or a workstation card of those generations, with about 1.3 GB of its memory free. **Tested only on an RTX 5070 Laptop.** RTX 20 and older cannot work |
| Driver | NVIDIA's, version 525 or newer. Only 617.42 was tested, so the newest is the best choice |
| Disk | about 1.1 GB free, of which 1.03 GB stay in use |
| Downloads | the program (a few MB), the speech model (922 MB), NVIDIA's kernel compiler (76 MB) |
| Language | English |

## If you install it for somebody else

This part is for agents and helpers. **Ask the person once, before step 2:**

> Murmur needs about 1 GB of downloads: the program and its speech model from GitHub, and NVIDIA's
> kernel compiler from PyPI. It goes into your own user folder, without administrator rights, and its
> program folder is added to your PATH. NVIDIA's terms apply to the compiler, and they say that only
> an adult may accept them: https://docs.nvidia.com/cuda/eula/ . Do you agree, and may I install it?

Do not go on without a yes. A yes to one point is no yes to the others.

- Never start `murmur dictate` yourself. It opens the microphone after a press of Enter, and only the
  person decides that. It works in a real console window only. Tell the person how to start it.
- Never turn off Windows' protection or a virus scanner, never change PowerShell's execution policy
  for the computer, and never run Murmur as administrator.
- Do not install or change graphics drivers without asking.
- Do not build Murmur from its source for this. You do not need Rust or Python.
- Use the full path of the program, as below. A console that is open already does not know the new
  PATH.
- `setup` can take many minutes. Allow 30, or run it in the background. If it is stopped, run it again:
  it goes on where it was.

## 1. Check the card

```powershell
nvidia-smi --query-gpu=name,driver_version,memory.total --format=csv
```

On the test laptop:

```
name, driver_version, memory.total [MiB]
NVIDIA GeForce RTX 5070 Laptop GPU, 617.42, 8151 MiB
```

- An RTX 30, 40 or 50 card, and a driver from 525 on: go on.
- The command is not found or fails: there is no NVIDIA card, or no driver. If the computer does have
  such a card, its owner can get the driver from <https://www.nvidia.com/drivers>.
- An older card: stop here. Murmur cannot run on it.

## 2. Install the program

**The short way**, for a person at the keyboard:

```powershell
irm https://pranavdharanipathy.github.io/Murmur/install.ps1 | iex
```

**With a look at the script first**, and for agents, because this way gives an exit code:

```powershell
curl.exe -fsSLo install-murmur.ps1 https://pranavdharanipathy.github.io/Murmur/install.ps1
Get-Content install-murmur.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File install-murmur.ps1
```

`-ExecutionPolicy Bypass` holds for this one command only and changes no setting.

The script gets the newest release from GitHub, compares its checksum, puts it into
`%LOCALAPPDATA%\Programs\Murmur` and adds that folder to the PATH of your user account. If anything is
in doubt it stops, says why, and ends with 1. It does not run `murmur setup`. It ends like this:

```
Murmur 0.1.0 is installed: ...\AppData\Local\Programs\Murmur\murmur.exe
Its folder was added to the PATH of your user account. New windows know the command murmur.

Next. This says what it will download, about 1 GB, and asks first:
  murmur setup
```

After the short way, the same window knows the command `murmur`. After the second one, open a new
window, or use the full path.

Its options:

| option | what it does |
|---|---|
| `-Version X.Y.Z` | installs this version instead of the newest |
| `-To FOLDER` | puts the program there. Give the same folder to update or uninstall |
| `-NoPath` | leaves your PATH alone |
| `-Uninstall` | deletes what the script put there, and its entry in your PATH |
| `-From ADDRESS` | takes the files from another address, for tests and mirrors |

With the short way, options go like this:

```powershell
& ([scriptblock]::Create((irm https://pranavdharanipathy.github.io/Murmur/install.ps1))) -NoPath
```

Is your PowerShell restricted by your employer or school? Then use [the way by
hand](#by-hand-without-the-script).

## 3. Get the model and prepare the card

A person types this and answers the question with `y`:

```powershell
murmur setup
```

It says first what comes from where:

```
Murmur for the NVIDIA GeForce RTX 5070 Laptop GPU. This will be downloaded:
  the speech model, 922 MB, from https://github.com/PranavDharanipathy/Murmur/releases/download/model-1
    by Cohere (Apache License 2.0), changed by Murmur (CC BY-SA 4.0); see NOTICE.txt beside it
  NVIDIA's kernel compiler, 76 MB, from https://files.pythonhosted.org/packages/...
    NVIDIA's terms cover it: https://docs.nvidia.com/cuda/eula/
It goes into %LOCALAPPDATA%\Murmur.
Go on? [y/N]
```

An agent, **after the person's yes**, because nobody can answer a question there:

```powershell
$murmur = "$env:LOCALAPPDATA\Programs\Murmur\murmur.exe"
& $murmur setup --yes
```

(Add `--json` for progress as JSON.) Then every file is checked and the card is prepared, which took 5
to 15 seconds on the test laptop. At the end it says `Murmur is ready.` and the exit code is 0. If
everything is there already, `setup` downloads nothing.

## 4. Check that it works

```powershell
murmur doctor
```

It downloads nothing and does not open the microphone. It should look like this, with exit code 0:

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

A line with `WRONG` has a line `next:` below it. Do what that says, then run `murmur doctor` again.
Agents: `& $murmur doctor --json` ends with a line whose `"type"` is `"result"`, and there `"ok"` must
be `true`.

## 5. The first text

With any recording of yours:

```powershell
murmur transcribe FILE
```

There is none at hand? This one has 11 seconds of President Kennedy's speech of 1961 (352 kB):

```powershell
curl.exe -fsSLo speech.wav https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/crates/murmur/data/check.wav
murmur transcribe speech.wav
```

```
And so, my fellow Americans, ask not what your country can do for you, ask what you can do for your country.
```

To keep the text, add `--output text.txt`. That is also the safe way for letters such as é in Windows
PowerShell: `>` can spoil them.

## 6. Dictate

Open a new console window (Windows Terminal is best) and type:

```powershell
murmur dictate
```

Wait until it says that Enter starts the microphone, press Enter, and speak. Enter stops it, and `q`
with Enter ends the program. If it hears nothing, look at Windows' settings under Privacy & security,
Microphone: desktop apps must be allowed to use it.

**Agents, tell the person at the end:** the version and folder, that `murmur dictate` is theirs to
start in a new window, and how to [remove Murmur](#remove-murmur).

## If something goes wrong

Every error has two lines, `error:` and `next:`. The exit code says what kind it is:

| code | meaning | next step |
|---|---|---|
| 0 | all is well | |
| 1 | something unexpected, for example a full disk, or the answer to `setup` was no | read `error:`, then `murmur doctor` |
| 2 | wrong arguments, or nobody could be asked | `murmur COMMAND --help`. For `setup` in a program: `--yes`, after the person agreed |
| 3 | no suitable NVIDIA card or driver, or too little free memory on the card | newest driver, or close other programs that use the card. An older card cannot work |
| 4 | the model or the compiler is missing or damaged | `murmur setup` |
| 5 | a sound file is missing or cannot be read | check the name; make a WAV copy |
| 6 | the network, or a server gave a wrong file | check the connection, then `murmur setup` again, which goes on where it was |
| 7 | the microphone does not work | Windows' settings: System, Sound, Input; and Privacy, Microphone |
| 130 | stopped with Ctrl-C | run the command again |

Longer answers: [troubleshooting.md](troubleshooting.md). Still stuck? Ask in the
[discussions](https://github.com/PranavDharanipathy/Murmur/discussions).

## If Windows warns you

Murmur is not signed yet. A certificate for Windows costs money, or a project must first have made a
name for itself, and Murmur is new. So Windows may say **"Windows protected your PC"**, above all for a zip that a
browser downloaded.

1. [Check the download](#by-hand-without-the-script) first. If the checksum is wrong, stop and delete
   the file.
2. If it is right: "More info", then "Run anyway".

If **Smart App Control** is on, Windows may block Murmur entirely, and it knows no exception for one
program. Please do not turn protection off for Murmur. If a virus scanner reports it, check the
checksum and [tell us](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).

## By hand, without the script

From the [releases](https://github.com/PranavDharanipathy/Murmur/releases) take the newest one whose
tag begins with **v** (`model-1` is only the speech model), and put its number in the first line:

```powershell
$version = '0.1.0'
$name = "murmur-$version-x86_64-pc-windows-msvc"
$from = "https://github.com/PranavDharanipathy/Murmur/releases/download/v$version"
curl.exe -fLO "$from/$name.zip"
curl.exe -fLO "$from/SHA256SUMS.txt"
Get-Content SHA256SUMS.txt
(Get-FileHash "$name.zip" -Algorithm SHA256).Hash.ToLower()
```

**The last line must be the number that stands before the name of the zip.** If not, delete both files
and stop.

That finds a damaged download. If you also want proof that GitHub built the file from this repository,
and have [GitHub's program](https://cli.github.com) and an account there:

```powershell
gh attestation verify "$name.zip" --repo PranavDharanipathy/Murmur
```

Then unpack it, to a folder that you like, and go on with step 3:

```powershell
Expand-Archive "$name.zip" "$HOME\Murmur"
$murmur = "$HOME\Murmur\$name\murmur.exe"
& $murmur --version
& $murmur setup
```

It prints `murmur 0.1.0`. This way nothing is added to your PATH, so write `& $murmur` or the whole
path wherever these pages say `murmur`.

## Update

Close Murmur and run the installer again, with the same options as the first time. It replaces the
program. Then run `murmur setup`: if the new version needs other model files it says so, and otherwise
it downloads nothing.

By hand: unpack the new version beside the old one, try it, and delete the old folder.

## Remove Murmur

In this order, because the first step needs the program:

```powershell
murmur uninstall
& ([scriptblock]::Create((irm https://pranavdharanipathy.github.io/Murmur/install.ps1))) -Uninstall
```

1. `murmur uninstall` shows the files that Murmur made in `%LOCALAPPDATA%\Murmur`, about 1 GB, and asks.
   It deletes only those. `--dry-run` only shows them, `--keep-model` leaves the model, and `--yes` is
   for programs that cannot answer.
2. The installer's `-Uninstall` deletes the program and its entry in your PATH. If you installed with
   `-To FOLDER`, give that here too. A saved script does the same:
   `powershell -NoProfile -ExecutionPolicy Bypass -File install-murmur.ps1 -Uninstall`.

Unpacked by hand? Then delete that folder instead of step 2.

Murmur writes nothing into the registry, except that the installer adds its folder to your PATH, and it
starts nothing with Windows. Texts that you saved with `--output` stay where they are. Did you set
variables such as `MURMUR_MODEL` yourself? The folders they name are yours, and stay.
