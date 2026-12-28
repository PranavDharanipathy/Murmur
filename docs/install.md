# Installing Murmur

This page explains each step in detail. The [README](../README.md#install) has the short version. No command
here needs administrator rights.

If you are an AI agent, or are installing Murmur on someone else's computer, please read [this
section](#for-agents-and-helpers) first.

## Requirements

| | |
|---|---|
| Computer | 64-bit Windows 11 with an Intel or AMD processor. Windows 10 may work, but nobody has tried it |
| Graphics card | NVIDIA RTX 30, 40 or 50 series, or a workstation card of the same generations, with about 1.3 GB of free memory. **Only the RTX 5070 Laptop has been tested.** RTX 20 and older do not work |
| Driver | NVIDIA driver 525 or newer. Only 617.42 has been tested, so the newest one is the best choice |
| Disk space | about 1.1 GB during setup, 1.03 GB afterwards |
| Downloads | the program (a few MB), the speech model (922 MB), and NVIDIA's kernel compiler (76 MB), which prepares Murmur for your card |
| Language | English speech |

## 1. Check the card

You can skip this step, because `murmur setup` also checks the card before it downloads anything.

```powershell
nvidia-smi --query-gpu=name,compute_cap,driver_version,memory.free --format=csv
```

On the test laptop this prints:

```
name, compute_cap, driver_version, memory.free [MiB]
NVIDIA GeForce RTX 5070 Laptop GPU, 12.0, 617.42, 7062 MiB
```

- If `compute_cap` is 8.0 or higher and the driver is 525 or newer, continue. If less than 1300 MiB of memory
  is free, close other programs that use the card.
- If `compute_cap` is below 8.0, the card is too old for Murmur.
- An old driver may not know `compute_cap`. Leave it out of the command and go by the name: RTX 30, 40 or 50.
- If the command is not found or fails, there is no NVIDIA card or no driver. You can get the driver from
  <https://www.nvidia.com/drivers>.

## 2. Install the program

The short way:

```powershell
irm https://pranavdharanipathy.github.io/Murmur/install.ps1 | iex
```

If you want to read the script before you run it, download it first. Agents should use this way too, because
it returns an exit code:

```powershell
curl.exe -fsSLo install-murmur.ps1 https://pranavdharanipathy.github.io/Murmur/install.ps1
Get-Content install-murmur.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File install-murmur.ps1
```

`-ExecutionPolicy Bypass` applies only to this one command. It does not change any setting.

The script downloads the newest release from GitHub, verifies its checksum, puts it in
`%LOCALAPPDATA%\Programs\Murmur` and adds that folder to your user PATH. If anything looks wrong, it stops,
explains why, and returns exit code 1. It does not run `murmur setup`. At the end it prints:

```
Murmur 0.1.0 is installed: ...\AppData\Local\Programs\Murmur\murmur.exe
Its folder was added to your user PATH. New windows will find the command murmur.

Next, run this. It shows what it will download, about 1 GB, and asks first:
  murmur setup
```

After the short way, `murmur` works in the same window. After the second way, open a new window or use the
full path.

The script has these options:

| option | what it does |
|---|---|
| `-Version X.Y.Z` | installs this version instead of the newest |
| `-To FOLDER` | installs to this folder. Use the same folder again to update or uninstall |
| `-NoPath` | leaves your PATH alone |
| `-Uninstall` | deletes what the script installed, and its entry in your PATH |
| `-From ADDRESS` | downloads from another address, for tests and mirrors: the zip and `SHA256SUMS.txt` from `ADDRESS/vX.Y.Z/`, and the list of versions from `ADDRESS/releases.json`, which has the same form as [GitHub's list](https://api.github.com/repos/PranavDharanipathy/Murmur/releases). With `-Version` the list is not needed |

To use an option with the short way, write it like this:

```powershell
& ([scriptblock]::Create((irm https://pranavdharanipathy.github.io/Murmur/install.ps1))) -NoPath
```

If your employer or school restricts PowerShell, you can [install by hand](#by-hand-without-the-script).

## 3. Download the model

```powershell
murmur setup
```

Setup first lists the downloads and where they come from:

```
Graphics card: NVIDIA GeForce RTX 5070 Laptop GPU
Murmur needs to download:
  the speech model, 922 MB, from https://github.com/PranavDharanipathy/Murmur/releases/download/model-1
    by Cohere (Apache License 2.0), modified by Murmur (CC BY-SA 4.0); see NOTICE.txt next to it
  NVIDIA's kernel compiler, 76 MB, from https://files.pythonhosted.org/packages/...
    covered by NVIDIA's terms, which only an adult may accept: https://docs.nvidia.com/cuda/eula/
The files will be stored in %LOCALAPPDATA%\Murmur.
Do you accept NVIDIA's terms and want to continue? [y/N]
```

Answer `y` to continue. This also accepts NVIDIA's terms for the compiler, and you must be an adult to accept
them.

Setup then verifies every file and prepares Murmur for your card. On the test laptop the preparation usually
took 5 to 15 seconds, but the first one can take a minute or longer: one took 55 seconds, and another more
than a minute while the laptop was busy. When it says `Murmur is ready.`, you are done. If this
window does not find the command `murmur`, the last lines show the full path. If you run setup again later, it
only checks the files and downloads nothing.

## 4. Check that it works

```powershell
murmur doctor
```

This downloads nothing and does not use the microphone. The output should look like this:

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

If a line says `WRONG`, the line below it starts with `next:` and tells you what to do. Do that, then run
`murmur doctor` again.

## 5. Transcribe something

Right-click a recording, choose "Copy as path", and paste it after `murmur transcribe`. Keep the quotation
marks:

```powershell
murmur transcribe "D:\Talks\My talk.mp3"
```

If you have no recording at hand, you can use this 11-second clip from President Kennedy's 1961 inaugural
address (352 kB):

```powershell
curl.exe -fsSLo speech.wav https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/crates/murmur/data/check.wav
murmur transcribe speech.wav
```

```
And so, my fellow Americans, ask not what your country can do for you, ask what you can do for your country.
```

This only tests the installation. The clip is famous and easy, so it says little about how well Murmur does on
your recordings.

To save the text, add `--output text.txt`. In Windows PowerShell this is safer than `>`, which can garble
letters such as é.

## 6. Dictate

Open a new console window (Windows Terminal works best) and type:

```powershell
murmur dictate
```

When it says `Press Enter to start it`, press Enter and speak. Press Enter again to stop. `q` and Enter ends
the program. The text appears only in this window, so select it there and copy it.

If Murmur hears nothing, open Windows' settings, go to Privacy & security, then Microphone, and check that
desktop apps may use it.

## If something goes wrong

When a command fails, Murmur prints a line starting with `error:` and a line starting with `next:`, which says
what to do. If part of a transcript was saved, a third line, `kept:`, says where. The [exit
codes](commands.md#exit-codes) tell programs what kind of error it was. An error without these lines comes
from PowerShell, not from Murmur, for example because the path is wrong.

[Troubleshooting](troubleshooting.md) covers the common problems. If you are still stuck, ask in the
[discussions](https://github.com/PranavDharanipathy/Murmur/discussions).

## If Windows warns you

Murmur is not signed yet. A certificate costs money, or requires a project that is already well known, and
Murmur is new. So Windows may say **"Windows protected your PC"**, especially for a zip file downloaded with a
browser.

1. [Verify the download](#by-hand-without-the-script) first. If the checksum is wrong, delete the file.
2. If the checksum is right, choose "More info" and then "Run anyway".

If **Smart App Control** is turned on, Windows may block Murmur completely, and there is no way to allow a
single program. Please do not turn off protection for Murmur. If a virus scanner reports Murmur, verify the
checksum and [open an issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).

## By hand, without the script

Open the [releases](https://github.com/PranavDharanipathy/Murmur/releases) and find the newest one whose tag
starts with **v** (`model-1` contains only the speech model). Put its number in the first line:

```powershell
$version = '0.1.0'
$name = "murmur-$version-x86_64-pc-windows-msvc"
$from = "https://github.com/PranavDharanipathy/Murmur/releases/download/v$version"
curl.exe -fLO "$from/$name.zip"
curl.exe -fLO "$from/SHA256SUMS.txt"
Get-Content SHA256SUMS.txt
(Get-FileHash "$name.zip" -Algorithm SHA256).Hash.ToLower()
```

**The last line must match the checksum next to the name of the zip.** If it does not, delete both files and
stop.

A checksum only detects a damaged download. If you also want proof that GitHub built the file from this
repository, and you have the [GitHub CLI](https://cli.github.com) and a GitHub account:

```powershell
gh attestation verify "$name.zip" --repo PranavDharanipathy/Murmur
```

Then unpack the zip to any folder and continue with step 3:

```powershell
Expand-Archive "$name.zip" "$HOME\Murmur"
$murmur = "$HOME\Murmur\$name\murmur.exe"
& $murmur --version
& $murmur setup
```

The third line prints `murmur 0.1.0`. This way does not change your PATH, so use `& $murmur` or the full path
wherever these pages say `murmur`.

## Update

Close Murmur and run the installer again, with the same options as the first time. Then run `murmur setup`. If
the new version needs different model files, setup asks before it downloads them. Otherwise it only checks the
files.

If you installed by hand, unpack the new version next to the old one, try it, and then delete the old folder.

## Uninstall

Run these in this order, because the first one needs the program:

```powershell
murmur uninstall
& ([scriptblock]::Create((irm https://pranavdharanipathy.github.io/Murmur/install.ps1))) -Uninstall
```

1. `murmur uninstall` lists the files that setup downloaded or created in `%LOCALAPPDATA%\Murmur`, about 1 GB,
   and asks before it deletes them. It leaves all other files alone. `--dry-run` only shows the list, and
   `--keep-model` keeps the speech model.
2. The installer's `-Uninstall` deletes the program and its entry in your PATH. If you installed with `-To
   FOLDER`, add that here too. After deleting files, `murmur uninstall` prints the right command. If it says "Murmur is
   not installed in", nothing was deleted, even though the exit code is 0: check which folder you chose with
   `-To`.

If you still have the script, this does the same as step 2:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File install-murmur.ps1 -Uninstall
```

If you unpacked Murmur by hand, delete that folder instead of step 2.

Transcripts that you saved with `--output` stay where they are. So do folders that you chose yourself with
variables such as `MURMUR_MODEL`. Apart from the PATH entry, Murmur writes nothing to the registry.

## Install with an AI agent

If you use an AI agent that can run commands on your computer, you can give it this:

```
Install Murmur on this computer. Fetch https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/docs/install.md, read all of it, and follow it. Ask me before you download anything or use the microphone.
```

### For agents and helpers

The goal is that `murmur doctor --json` returns exit code 0. **Ask the person once, before step 2:**

> Murmur needs to download about 1 GB: the program and its speech model from GitHub, and NVIDIA's kernel
> compiler from PyPI. It installs into your user folder, without administrator rights, and adds its program
> folder to your PATH. NVIDIA's terms apply to the compiler, and you must be an adult to accept them:
> https://docs.nvidia.com/cuda/eula/ . Do you accept these terms, and may I install Murmur?

A clear yes to the whole question is enough. If they do not want the PATH changed, use `-NoPath` in step 2. If
they decline the downloads or NVIDIA's terms, or are not an adult, stop and install nothing.

1. Download and run `install-murmur.ps1`, as shown under [2. Install the program](#2-install-the-program).
2. From then on use the full path that the installer printed after `is installed:`, because an open console does
   not see the new PATH. The commands here have the usual path; with `-To` it is different. After the person has
   agreed, run setup with `--yes`, because nobody can answer the question there:

   ```powershell
   & "$env:LOCALAPPDATA\Programs\Murmur\murmur.exe" setup --yes
   ```

   This can take many minutes, so allow 30 or run it in the background. If it is interrupted, run it again and
   it will continue where it stopped. `--json` reports progress as JSON.
3. Check the result. The last line must have `"type":"result"` and `"ok":true`:

   ```powershell
   & "$env:LOCALAPPDATA\Programs\Murmur\murmur.exe" doctor --json
   ```

4. Tell the person which version you installed and where, that they can start `murmur dictate` in a new
   window, and [how to uninstall it](#uninstall). Then delete `install-murmur.ps1`.

Please also follow these rules:

- Never start `murmur dictate`. It uses the microphone, and only the person should decide that.
- Do not turn off Windows' protection or a virus scanner, do not change PowerShell's execution policy for the
  computer, and do not run Murmur as administrator.
- Do not install or change graphics drivers without asking.
- Do not build Murmur from source for this. Rust and Python are not needed.
- Ask before you run `murmur setup` again, even if a `next:` line suggests it.
- Before you uninstall, show the person the output of `murmur uninstall --dry-run` and ask. Only then use
  `uninstall --yes`. Offer `--keep-model`, because the model is a large download.
