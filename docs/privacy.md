# Privacy

Murmur turns speech into text on your own computer. It has no server and no accounts, and it does not collect
any statistics.

## Network connections

| when | what is downloaded | from |
|---|---|---|
| you run the install script | the list of versions, a checksum file and the program | `pranavdharanipathy.github.io`, `api.github.com`, `github.com` and GitHub's file server |
| you run `murmur setup` and the speech model is missing | the speech model, 922 MB | `github.com` and GitHub's file server |
| you run `murmur setup` and the compiler is missing | NVIDIA's kernel compiler, 76 MB | `files.pythonhosted.org` (PyPI), where NVIDIA publishes it |

As with any download, these servers see your IP address, the time, and which file you asked for. The script
identifies itself as `murmur-install` and the program as `murmur/0.1.0`. Neither sends anything else about you
or your computer. When you download the script with `irm`, PowerShell itself sends its version, your Windows
version and your language setting. If Windows is set to use a proxy, setup uses it too. If you set
`MURMUR_DOWNLOADS`, setup uses that address instead.

`transcribe`, `dictate`, `doctor` and `uninstall` do not use the network, and Murmur does not check for
updates. So Murmur should work offline after setup, but [nobody has tried that
yet](evidence.md#use-it-offline).

## What Murmur stores

| | |
|---|---|
| Sound from the microphone | in memory until its phrase has been transcribed. It is never saved to a file |
| Dictated text | only on the screen. The console may keep it in its scrollback until you close it |
| Your sound files | Murmur only reads them |
| Transcripts of sound files | on the screen, or in the file you name with `--output`. While that is being written, there is a file next to it with a name ending in `.part`. If the work is interrupted, that file stays, and Murmur tells you where it is |
| Your list of names | Murmur only reads it |
| `%LOCALAPPDATA%\Murmur` | the speech model, the compiler, and kernels prepared for your card. Nothing that you said |

To test the installation, `doctor` and `setup` write a built-in recording of a 1961 speech to Windows'
temporary folder, and delete it right afterwards. There is no log file.

## The microphone

Only `murmur dictate` can open the microphone, only in a console, and only after you press Enter. Pressing
Enter again closes it. A file or a pipe cannot start it by accident. A program that controls your console
could press Enter for you, but that is true of any console program.

## When you report a problem

Issues and discussions on GitHub are public. The output of `murmur doctor` is safe to paste there: it shows
`%LOCALAPPDATA%`, `%USERPROFILE%` or `%USERNAME%` instead of your folders and your name. Other output can
contain file names and text, so please read it before you paste it. Never attach recordings of people.

## The website

[pranavdharanipathy.github.io/Murmur](https://pranavdharanipathy.github.io/Murmur/) has no cookies and no
trackers, and loads nothing from other sites. GitHub hosts it and logs the IP addresses of visitors.

It keeps two things in your browser and sends neither of them: which installation steps you ticked, until you
press "Clear my ticks", and whether you turned off the `/` key for the search, until you turn it on again. What
you type into the search is neither kept nor sent. The search looks through a list that your browser downloads
from the same site.

## Other programs

If an AI agent runs Murmur for you, the agent sees the text and may send it to the company that runs it.
Murmur cannot detect or prevent that.

## Checking this yourself

In the source code of the program, only [`crates/murmur/src/http.rs`](../crates/murmur/src/http.rs) uses the
network, and only [`crates/live/src/mic.rs`](../crates/live/src/mic.rs) opens the microphone. The [install
script](install.ps1) uses the network only in `Get-File`. You can also [watch Murmur's
connections](evidence.md#watch-its-connections) while it works.
