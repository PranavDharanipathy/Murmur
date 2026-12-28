# Privacy

Murmur turns speech into text on your computer. There is no Murmur server, no account, and nothing that
counts or reports what you do.

## What uses the network

| when | what comes | from |
|---|---|---|
| you run the install script | the list of versions, a checksum file, the program | `pranavdharanipathy.github.io`, `api.github.com`, `github.com` and GitHub's file server |
| you run `murmur setup` and something is missing | the speech model, 922 MB | `github.com` and GitHub's file server |
| the same | NVIDIA's kernel compiler, 76 MB | `files.pythonhosted.org` (PyPI), where NVIDIA publishes it |

As with every download, those servers see your internet address, the time and what was asked for. The
script calls itself `murmur-install` and the program `murmur/0.1.0`; they send nothing else about you or
your computer. Getting the script itself with `irm` is PowerShell's own work, and PowerShell tells the server
its version, that of Windows and your language setting. If Windows is set to use a proxy, `setup` uses it too. With `MURMUR_DOWNLOADS` it asks the
address that you gave instead.

`transcribe`, `dictate`, `doctor` and `uninstall` do not use the network. Murmur does not look for new
versions. You can disconnect after `setup`, and everything goes on working.

## What Murmur keeps

| | |
|---|---|
| **Sound from the microphone** | in memory until its phrase is written. Never in a file |
| **Dictated text** | on the screen of your console, nowhere else. The console may keep it in its scrollback until you close it |
| **Your sound files** | are only read |
| **Text of sound files** | on the screen, or in the file that you name with `--output`. While that is being written, a file beside it has a name ending in `.part`. It stays if the work breaks off, and Murmur says where |
| **Your list of names** | is only read |
| **`%LOCALAPPDATA%\Murmur`** | the model, the compiler, and kernels prepared for your card. Nothing that you said |

`doctor` and `setup` write a built-in recording, a speech of 1961, into Windows' folder for temporary files
for a moment, and delete it.

There is no log file.

## The microphone

Only `murmur dictate` can open it, only in a console, and only after Enter. The next Enter closes it. A file
or a pipe cannot start it by accident. A program that controls your console could press Enter for you, as in any
other program.

## When you report something

Issues and discussions on GitHub are public. The report of `murmur doctor` is made to be pasted there: it
puts `%LOCALAPPDATA%`, `%USERPROFILE%` or `%USERNAME%` in place of your folders and your name. Other output can have file names and
text in it. Please look before you paste, and never attach recordings of people.

## The website

[pranavdharanipathy.github.io/Murmur](https://pranavdharanipathy.github.io/Murmur/) has no cookies, no
trackers and nothing from other sites. GitHub hosts it, and keeps the internet addresses of visitors in
its logs.

## Other programs

What you do with the text afterwards is yours. If a software agent runs Murmur for you, it sees the text,
and may send it to its own maker. Murmur cannot know or prevent that.

You can check all this. In the program, only [`crates/murmur/src/http.rs`](../crates/murmur/src/http.rs) uses
the network, and only [`crates/live/src/mic.rs`](../crates/live/src/mic.rs) opens the microphone. The
[install script](install.ps1) uses the network in `Get-File`.
