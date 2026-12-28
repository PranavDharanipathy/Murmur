# Check it yourself

Murmur is new, you do not know who made it, and the program is not signed. You should not have to rely on what
this project says about itself, so this page shows how to test each claim, and what each test does not prove.

| claim | how to check it | time needed | what the check does not prove |
|---|---|---|---|
| Your recordings stay on your computer | [use Murmur offline](#use-it-offline) | 5 minutes | that nothing would be sent later, when you are online again. For that, [watch its connections](#watch-its-connections) |
| The download was built from the public source code | [checksum and build attestation](#is-the-download-genuine) | 2 to 10 minutes | that the code is harmless, or that anyone else has reviewed it |
| It works on your card | `murmur doctor` | 1 minute | how good the text is. For that, transcribe a recording you know well and count the mistakes |
| It is faster than faster-whisper, and made fewer word errors in these tests | [run one Python file on public recordings](#speed-and-word-errors) | a few minutes for Murmur alone, after a 350 MB download. The comparison downloads several GB more, and nobody has timed the whole of it | the same for your kind of recordings, or in comparison with other programs |
| The published numbers match the measurements | [recompute them](#recompute-the-published-numbers) | a few minutes | that the measurements themselves were done well. Some numbers are not covered |
| It reports failures instead of hiding them | [three quick tests](#three-quick-tests) | 2 minutes | that it notices every wrong word. It does not |
| It can be removed completely | [uninstall it](install.md#uninstall) and check that both Murmur folders in `%LOCALAPPDATA%` are gone | 2 minutes | |

## Who has checked this

So far there are only tests on the maintainer's laptop (RTX 5070 Laptop with 8 GB, Windows 11). There is no
independent check yet.

If you try Murmur, please [send a
report](https://github.com/PranavDharanipathy/Murmur/issues/new?template=3-hardware.yml), especially if it
went badly. All reports, good and bad, are [listed
here](https://github.com/PranavDharanipathy/Murmur/issues?q=is%3Aissue+label%3Ahardware).

## Use it offline

1. Run `murmur setup` once. This needs the network.
2. Turn on airplane mode, and unplug the network cable if there is one.
3. Run `murmur doctor`, and then transcribe a recording of your own.

You should see `Murmur works.` and your text. This is the strongest of these tests, but it has not been done on
the test laptop yet: that computer was online during all tests so far.

### Watch its connections

[`lab/watch_connections.py`](../lab/watch_connections.py) starts Murmur and asks Windows for its TCP
connections and UDP ports, hundreds of times a second, until it has finished. It is a short file that needs
only Python:

```powershell
curl.exe -fsSLO https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/lab/watch_connections.py
python watch_connections.py murmur transcribe "D:\Talks\My talk.mp3" --output talk.txt
```

At the end it should say `Found no TCP connection and no UDP port of this program.` With `--control` in place
of the command, it shows what it can detect: on the test laptop it saw 100 of 100 connections that were open
for 5 ms each. To see what a connection looks like, use a program that does go online in place of `murmur`.

On the test laptop, Murmur 0.1.0 transcribed all 2864 recordings of LibriSpeech dev-other while the script
looked 203233 times in 94 seconds. It found nothing ([its
output](../lab/results/connections.txt)).

Without Python, PowerShell can do a rougher version:

```powershell
$m = Start-Process murmur -ArgumentList 'transcribe "D:\Talks\My talk.mp3"' -PassThru -NoNewWindow
while (-not $m.HasExited) { Get-NetTCPConnection -OwningProcess $m.Id -ErrorAction SilentlyContinue }
```

You should only see the text. This loop looks only about twice a second and shows only TCP, so it can easily
miss a short connection.

Neither method sees traffic that Windows handles for a program, such as looking up the address of a server, or
anything that happens at another time. That is why being offline is the stronger test.

## Is the download genuine

The release page has the zip and a file called `SHA256SUMS.txt`. In PowerShell:

```powershell
Get-FileHash murmur-0.1.0-x86_64-pc-windows-msvc.zip
```

If the result matches the number in `SHA256SUMS.txt`, the file is not damaged. That alone does not show where
it came from, because someone who can replace the zip can also replace the checksum. For that, use the [GitHub
CLI](https://cli.github.com):

```powershell
gh attestation verify murmur-0.1.0-x86_64-pc-windows-msvc.zip --repo PranavDharanipathy/Murmur
```

This asks GitHub whether its own servers built this file from this repository, using the public [release
workflow](../.github/workflows/release.yml). `murmur setup` compares the speech model with checksums that are
[part of the source code](../crates/murmur/data/files.txt).

## Speed and word errors

[`lab/check_yourself.py`](../lab/check_yourself.py) is a single file that you can read before you run it. It
starts the `murmur.exe` you installed and times it from outside with its own clock. Murmur never sees the
correct texts. It only gets the audio, copied to a separate folder as `1.flac`, `2.flac` and so on.

1. Download the script:
   `curl.exe -fsSLO https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/lab/check_yourself.py`
2. Download `test-clean.tar.gz` from [LibriSpeech](https://www.openslr.org/12), about 350 MB of audiobooks
   read by volunteers, and unpack it: `tar -xf test-clean.tar.gz`
3. To test Murmur alone, you only need Python 3.9 or newer:

   ```powershell
   python check_yourself.py LibriSpeech/test-clean --minutes 5 --seed "a word of your own"
   ```

   Five minutes of speech are enough for a look at the speed, but not for judging the word errors.

4. To compare it with faster-whisper, use an hour of speech:

   ```powershell
   pip install faster-whisper "av<19" nvidia-cublas-cu12 "nvidia-cudnn-cu12==9.*"
   python check_yourself.py LibriSpeech/test-clean --minutes 60 --compare large-v3-turbo
   ```

   This downloads faster-whisper, NVIDIA's libraries and the model large-v3-turbo (1.6 GB), several GB in
   total. For 60 minutes of speech, faster-whisper needed about 128 seconds on the test laptop, and Murmur about
   17. Loading comes on top, and the first run also has to download the model.

   This `pip` command has not been tested on a clean computer: the published runs used faster-whisper from its
   source code. Without `"av<19"`, faster-whisper 1.2.1 could not open files on the test laptop.

The script writes a table, and a file with the correct text, both transcripts and both times for every
sentence. Your seed decides which sentences are used. Without `--minutes` it uses all of them.

**With little speech, chance decides who has fewer word errors.** This can be seen in the published run with
all of test-clean, in which Murmur made fewer. In 67 of 400 samples of 5 minutes, Murmur made more word errors
than faster-whisper. With 60 minutes this happened in 0 of 400. The script prints a 95% interval
for the difference. If it includes zero, that run does not show which program makes fewer word errors, and the
script says so.

The script also asks Windows for full processor speed and a higher priority for faster-whisper, because Murmur
does that for itself. Without this, faster-whisper took about 6% longer on short files. In each turn both
programs get the first file twice, and only the second time counts: [more about
that](benchmarks.md#whole-files).

The project had not used test-clean for anything, neither testing nor training, until the final program was
measured on it once. The [plan](../lab/results/check-yourself/PLAN.md) for that run was committed before, and
[the results](benchmarks.md#whole-files) are published as they came out. The dates in the git history come
from the computer that made the commits, so they do not prove this order. You have to take this project's word
for it, or repeat the measurement. With all of test-clean you should get about the same word errors for
Murmur. The times depend on your computer. Whether the original models had seen these recordings [is not
known](benchmarks.md#whole-files).

[Every sentence of the published runs](../lab/results/README.md) is in the repository. The runs with dev-other
are less independent: earlier versions of Murmur were compared on some of those recordings, so the word errors
there may look slightly better than they are. The further training of Murmur's model used other readers, from
the part train-other-500.

## What it gets wrong

These ten sentences come from the run with all 2864 recordings of LibriSpeech dev-other. They were not picked
by hand: they are the first ten when the recordings are sorted by the SHA-256 of their names, the same way
`check_yourself.py` does it. Words that do not match are in **bold**.

<!-- counted: samples -->
| recording | correct text | Murmur wrote |
|---|---|---|
| 1650-157641-0015 | both queen victoria and the prince consort detested it so tobacco was taboo wherever the court was | Both Queen Victoria and the Prince Consort detested it, so tobacco was taboo wherever the court was. |
| 4153-185072-0000 | he tarried at **genishau** a few days and came up **to** **gardow** where i then resided he was apparently without any business that would support him but he soon became acquainted with my son thomas with whom he hunted for a long time and made his home with him at my house winter came on and he continued his stay | He tarried at **Genneshaw** a few days and came up **the** **Gardot** where I then resided. He was apparently without any business that would support him, but he soon became acquainted with my son Thomas. With whom he hunted for a long time and made his home with him at my house. Winter came on, and he continued his stay. |
| 6455-67804-0011 | and turning about she walked out of the room | And turning about, she walked out of the room. |
| 6841-88291-0011 | homer wooden and old california john rode in among the cattle | Homer Wooden and Old California John rode in among the cattle. |
| 1686-142278-0006 | she forgot that he had not made them an offer | She forgot that he had not made them an offer. |
| 4515-11057-0090 | is it in my power to make you happy | Is it in my power to make you happy? |
| 8173-294714-0015 | in such a position as mine | In such a position as mine. |
| 1650-173552-0009 | a single report of a signaling gun followed and the troops who were already spread out on different sides of moscow moved into the city through **tver** **kaluga** and **dorogomilov** gates | A single report of a signaling gun followed, and the troops who were already spread out on different sides of Moscow moved into the city through **Ver,** **Koluga,** and **Dargomolev** gates. |
| 4515-11057-0038 | i couldn't go about declaring that i was heartbroken in any event i must be content for people to judge me according to their disposition and judgments are pretty sure to be **unfavourable** what can i do | I couldn't go about declaring that I was heartbroken in any event. I must be content for people to judge me according to their disposition, and judgments are pretty sure to be **unfavorable.** What can I do? |
| 2506-11278-0034 | but are there no kindly natures no tender hearts no souls humble simple and truth loving | But are there no kindly natures, no tender hearts, no souls humble, simple, and truth-loving? |
<!-- end -->

Out of all 2864, these are the three sentences with the most errors. The [complete
list](../lab/results/check-yourself/dev-other.csv) has every sentence:

<!-- counted: worst -->
| recording | correct text | Murmur wrote |
|---|---|---|
| 6123-59150-0027 | on two opposite pages of the idiot one finds the following characters brought in by name general **epanchin** prince s adelaida ivanovna lizaveta **prokofyevna** yevgeny pavlovitch **radomsky** princess **byelokonsky** **aglaia** prince **myshkin** kolya **ivolgin** **ippolit** **varya** **ferdyshchenko** **nastasya** **filippovna** nina alexandrovna ganya **ptitsyn** and general **ivolgin** | On two opposite pages of the Idiot, one finds the following characters brought in by name General **Lipanchin,** Prince S, Adelaida Ivanovna, Lizaveta **Prokofievna,** Yevgeny Pavlovitch **Radonsky,** Princess **Bielekwonsky,** **Aglaya,** Prince **Mishkin,** Kolya **Ivogon,** **Hippolyte,** **Vaja,** **Ferdishchenko,** **Nastasia** **Philipovna,** Nina Alexandrovna, Ganya, **Titsin,** and General **Ivogon.** |
| 4572-112375-0009 | restored to fame by rama's grace to empire **o'er** the **vanar** race from ceaseless dread and toil set free restored to **ruma** and to me by grief and care and exile tried **new** to the bliss so long **denied** like **visvamitra** once **alas** he marks not how the seasons pass | Restored to fame by Rama's grace, to empire **over** the **Barna** race, from ceaseless dread and toil set free, restored to **rumor** and to me. By grief and care and exile tried, **kneel** to the bliss so long **did** **night,** like **Vishamitra** once **allows,** he marks not how the seasons pass. |
| 6267-53049-0019 | penelope was surprised as much as the tender sisterly heart could **wish** when doris flashed out upon her triumphantly **on** the evening **of** the party with the black skirt nicely pressed and **re** **hung** and the prettiest waist imaginable a waist that was a positive creation of dainty rose **besprinkled** silk with a girdle and **knots** of black velvet | Penelope was surprised as much as the tender, sisterly heart could **wished** when Doris flashed out upon her. Triumphantly, **and** the evening **on** the party with the black skirt nicely pressed and **rehung,** and the prettiest waist imaginable, a waist that was a positive creation. Of dainty rose, **best** **sprinkled** silk, with a girdle and **nods** of black velvet. |
<!-- end -->

The recordings and correct texts are from [LibriSpeech](https://www.openslr.org/12) by V. Panayotov, G. Chen,
D. Povey and S. Khudanpur ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)). The originals are in
capitals. They are shown here in lower case, with the mismatches marked.

## Recompute the published numbers

In a copy of the repository, run:

```powershell
python lab/recount.py
```

It reads the [raw files](../lab/results/README.md) and rebuilds the marked tables in the README, on the
website, on this page and in the [benchmarks](benchmarks.md). It also checks every time in milliseconds, and a
list of sentences such as the ones about seconds and word errors at the top of the README. If one of them says
something different, it fails. It prints nothing until it has finished. CI runs it for every change.

It does not check everything. The table of [other engines](benchmarks.md#other-engines) comes from an older
part of the lab report, and other numbers in the text, such as sizes, are not compared with anything. The
script prints this list at the end.

For audiobooks it also counts the word errors again from the texts. **For the business calls this is not
possible**, because the words of those calls are not published here, only the counts.

## Three quick tests

**A file that is not audio.** Murmur should refuse it with exit code 5 (see `$LASTEXITCODE`) and say
`Windows cannot read this type of file, or it is not a sound file`:

```powershell
"this is not a sound file" > trap.wav
murmur transcribe trap.wav
```

**Silence.** A recording of a silent room should give no text, only the note `no speech found in ...`. Thirty
seconds of digital silence did that on the test laptop. With background noise, Murmur can still write words
that nobody said. Please report it if you see that.

**A missing model file.** Rename `guess.safetensors` in `%LOCALAPPDATA%\Murmur\model` and run `murmur doctor`.
The line `model` should say `WRONG`, followed by `next: murmur setup`. Then change the name back.

## What has not been shown

- That Murmur works on more than one computer.
- That it is better than faster-whisper for other accents, noisy rooms, other microphones or your subject.
- That it is the fastest program of its kind. [Other engines](benchmarks.md#other-engines) come much closer to
  it than faster-whisper does.
- That this page is easy to follow. If you get stuck, please open an issue.
