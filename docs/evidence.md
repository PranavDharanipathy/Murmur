# Do not take our word for it

Murmur is new, its maker is unknown to you, and the program is not signed. So here is each claim with a way to
check it yourself, and what the check does not prove.

| what we say | how you check it | your time | what that does not prove |
|---|---|---|---|
| Your sound stays on your computer | [use Murmur with the network off](#with-the-network-off) | 5 minutes | that a program would send nothing later, when the network is back. For that, [look at its connections](#look-at-its-connections) |
| The download was built from the code you can read | [checksum and build attestation](#is-the-download-the-right-one) | 2 to 10 minutes | that the code is harmless, or that anybody else has read it |
| It works on your card | `murmur doctor` | 1 minute | that it works well. For that, take a recording that you know and count the mistakes |
| It is faster than faster-whisper, with fewer wrong words in our tests | [one Python file, with public recordings and its own clock](#speed-and-wrong-words) | 15 minutes, and a download of about 350 MB | the same for your kind of recordings, or against other programs |
| The numbers on our pages are those that we measured | [count them again](#count-our-numbers-again) | 1 minute | that we measured well. For that, measure yourself |
| It says so when it fails | [three small traps](#three-small-traps) | 2 minutes | that it notices each wrong word. It does not |
| It can be removed | `murmur uninstall --dry-run`, then [remove it](install.md#remove-murmur) and look for the two folders in `%LOCALAPPDATA%` | 2 minutes | |

## Who has checked this

| who | computer | what |
|---|---|---|
| the maker's own tests | one laptop, RTX 5070 Laptop (8 GB), Windows 11 | the numbers, the look at the connections, and the three traps |

Nobody else yet. If you try it, [tell us how it
went](https://github.com/PranavDharanipathy/Murmur/issues/new?template=3-hardware.yml), above all if it went
badly. All such reports, good and bad, are [in this
list](https://github.com/PranavDharanipathy/Murmur/issues?q=is%3Aissue+label%3Ahardware), in the words of
those who wrote them.

## With the network off

1. Run `murmur setup` once. It needs the network.
2. Turn on airplane mode, and pull out the network cable if there is one.
3. Run `murmur doctor`, and then `murmur transcribe` with a recording of your own.

You should see `Murmur works.` and your text. Only `murmur setup` needs a network. We have not made this
test with the network of the test laptop switched off. What we did there is the next one.

### Look at its connections

This starts Murmur with a recording of yours, and asks Windows for its connections until it has finished.
Give it a long recording, or it is done before Windows was asked often:

```powershell
$m = Start-Process murmur -ArgumentList 'transcribe "D:\Talks\My talk.mp3"' -PassThru -NoNewWindow
while (-not $m.HasExited) { Get-NetTCPConnection -OwningProcess $m.Id -ErrorAction SilentlyContinue }
```

You should see only the text. A connection would be a line with addresses and ports. To see that this works,
put a program that does use the network in place of `murmur`. On the test laptop, a build from shortly
before the release worked for 25 seconds while the list of all connections was read 992 times. murmur.exe was
never in it.

In the code, only [`http.rs`](../crates/murmur/src/http.rs) uses the network, and only
[`mic.rs`](../crates/live/src/mic.rs) opens the microphone.

## Is the download the right one

The release page has the zip and a file `SHA256SUMS.txt`. In PowerShell:

```powershell
Get-FileHash murmur-0.1.0-x86_64-pc-windows-msvc.zip
```

If this is the number in `SHA256SUMS.txt`, the file is not damaged. More it does not say: who can exchange the
one file can exchange the other. The next line says more. It needs [GitHub's program](https://cli.github.com):

```powershell
gh attestation verify murmur-0.1.0-x86_64-pc-windows-msvc.zip --repo PranavDharanipathy/Murmur
```

It asks GitHub whether its own computers built this file from this repository, by the public
[release workflow](../.github/workflows/release.yml). `murmur setup` compares the model with checksums that
are [in the code](../crates/murmur/data/files.txt).

## Speed and wrong words

[`lab/check_yourself.py`](../lab/check_yourself.py) is one file, made to be read before you run it. It
starts the `murmur.exe` that you installed and measures from outside, with its own clock. The right texts
never reach Murmur: it gets only the sound, in a folder of its own, as `1.flac`, `2.flac` and so on.

1. Get the file: `curl.exe -fsSLO https://raw.githubusercontent.com/PranavDharanipathy/Murmur/main/lab/check_yourself.py`
2. Get `test-clean.tar.gz` from [LibriSpeech](https://www.openslr.org/12), about 350 MB of books read aloud by
   volunteers, and unpack it: `tar -xf test-clean.tar.gz`
3. Without faster-whisper, only Murmur, with any Python from 3.9 on:

   ```powershell
   python check_yourself.py LibriSpeech/test-clean --minutes 5 --seed "a word of your own"
   ```

4. With faster-whisper beside it. This downloads some GB:

   ```powershell
   pip install faster-whisper "av<19" nvidia-cublas-cu12 "nvidia-cudnn-cu12==9.*"
   python check_yourself.py LibriSpeech/test-clean --minutes 5 --compare large-v3-turbo
   ```

   We ran faster-whisper from its public code and have not tested this install line on an empty computer. Without
   `"av<19"`, faster-whisper 1.2.1 could not open a file here.

It writes a table, and a file with each sentence: the right text, both texts, both times. Your seed decides
which sentences are taken, not we. Without `--minutes` it takes all.

We have not used test-clean for anything so far, neither for tests nor for training, so we do not know what
you will get. What Cohere and OpenAI trained their models on is not fully known.

### What it gave here

All 2864 sentences of another part, dev-other, on the test laptop. Some of them were used earlier to compare
versions of Murmur, so its result may be a little flattering. Murmur's further training used another part,
train-other-500, with other readers.

<!-- counted: dev-other -->
2864 recordings, 33 readers, 307.3 minutes, 50948 words.

| | typical | slowest 5% begin at | all together | words that differ | replaced / left out / added |
|---|---|---|---|---|---|
| Murmur | 19.8 ms | 44.7 ms | 70.0 s | 1727 (3.39%) | 1426 / 163 / 138 |
| faster-whisper | 248.5 ms | 330.6 ms | 750.6 s | 2237 (4.39%) | 1675 / 203 / 359 |

Difference in words, Murmur minus faster-whisper: 95% range -1.56 to -0.49 points, by drawing whole readers again and again.
<!-- end -->

Measured like this, Murmur was 11 times as fast as faster-whisper for short files, and 6 to 10 times for
long ones. That is much less than the engine alone reaches: these times also contain opening and decoding
the file, looking for speech, and handing over the text.

The whole output with every sentence: [`dev-other.csv`](../lab/results/check-yourself/dev-other.csv).
[More runs](benchmarks.md#whole-files-with-a-clock-outside).

## What it gets wrong

Ten sentences of that run, not chosen by us: the first in the order of the SHA-256 of their names, as in
`check_yourself.py`. Words that do not fit are **bold**, on the left if they are missing or replaced, on the
right if they are wrong or added.

<!-- counted: samples -->
| | read aloud | Murmur wrote |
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

And the five sentences of all 2864 with the most wrong words:

<!-- counted: worst -->
| | read aloud | Murmur wrote |
|---|---|---|
| 6123-59150-0027 | on two opposite pages of the idiot one finds the following characters brought in by name general **epanchin** prince s adelaida ivanovna lizaveta **prokofyevna** yevgeny pavlovitch **radomsky** princess **byelokonsky** **aglaia** prince **myshkin** kolya **ivolgin** **ippolit** **varya** **ferdyshchenko** **nastasya** **filippovna** nina alexandrovna ganya **ptitsyn** and general **ivolgin** | On two opposite pages of the Idiot, one finds the following characters brought in by name General **Lipanchin,** Prince S, Adelaida Ivanovna, Lizaveta **Prokofievna,** Yevgeny Pavlovitch **Radonsky,** Princess **Bielekwonsky,** **Aglaya,** Prince **Mishkin,** Kolya **Ivogon,** **Hippolyte,** **Vaja,** **Ferdishchenko,** **Nastasia** **Philipovna,** Nina Alexandrovna, Ganya, **Titsin,** and General **Ivogon.** |
| 4572-112375-0009 | restored to fame by rama's grace to empire **o'er** the **vanar** race from ceaseless dread and toil set free restored to **ruma** and to me by grief and care and exile tried **new** to the bliss so long **denied** like **visvamitra** once **alas** he marks not how the seasons pass | Restored to fame by Rama's grace, to empire **over** the **Barna** race, from ceaseless dread and toil set free, restored to **rumor** and to me. By grief and care and exile tried, **kneel** to the bliss so long **did** **night,** like **Vishamitra** once **allows,** he marks not how the seasons pass. |
| 6267-53049-0019 | penelope was surprised as much as the tender sisterly heart could **wish** when doris flashed out upon her triumphantly **on** the evening **of** the party with the black skirt nicely pressed and **re** **hung** and the prettiest waist imaginable a waist that was a positive creation of dainty rose **besprinkled** silk with a girdle and **knots** of black velvet | Penelope was surprised as much as the tender, sisterly heart could **wished** when Doris flashed out upon her. Triumphantly, **and** the evening **on** the party with the black skirt nicely pressed and **rehung,** and the prettiest waist imaginable, a waist that was a positive creation. Of dainty rose, **best** **sprinkled** silk, with a girdle and **nods** of black velvet. |
| 1585-131718-0030 | to sigmund **bergmann** who had worked previously with **edison** on telephone **apparatus** and phonographs and was already making **edison** **specialties** in a small way in a loft on **wooster** street new york was assigned the task of constructing sockets fixtures meters safety fuses and numerous other details | To Sigmund **Bergman,** who had worked previously with **Addison** on telephone **paradise** and phonographs. and was already making **out** **of** **some** **specialities** in a small way in a loft on **Worcester** Street, New York, was assigned the task of constructing sockets, fixtures, meters, safety fuses, and numerous other details. |
| 5849-50964-0005 | come **nellie** called **missus** **mc** **laughlin** **i** **am** ready **where** **is** your hat | Come, **Nelly,** called **misses** **McLaughlin.** **I'm** ready. **Where's** your hat? |
<!-- end -->

The recordings and the texts on the left are from [LibriSpeech](https://www.openslr.org/12) by V. Panayotov, G. Chen,
D. Povey and S. Khudanpur ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)). There they are in
capitals; here in small letters, and with the marking.

## Count our numbers again

```powershell
python lab/recount.py
```

Run this in a copy of the repository. It reads the [raw files](../lab/results/README.md), counts each table
of the README, the website and [benchmarks.md](benchmarks.md) again, and fails if a page says something
else. GitHub runs it for each change. For the phrases from books it also counts the wrong words again, from
the texts of both programs. **For the business calls you cannot do that:** we do not publish what people
said there, only the counts for each call.

## Three small traps

```powershell
"this is no sound" > trap.wav
murmur transcribe trap.wav
```

It must refuse: `Windows does not know this kind of file, or it is no sound`, exit code 5 (`$LASTEXITCODE`).

A recording of a silent room should give no text and the note `nobody speaks in ...`. Thirty seconds of
exact silence did that here. With noise it can still write words that nobody said; please report that.

Rename `guess.safetensors` in `%LOCALAPPDATA%\Murmur\model`, and run `murmur doctor`. It should say `WRONG`
in the line `model`, and `next: murmur setup`. Then give the file its name back.

## What we have not proved

- That Murmur works on any computer but one.
- That it is better than faster-whisper for other accents, noisy rooms, other microphones or your subject.
- That it is the fastest there is. [Other engines](benchmarks.md#other-engines) are much closer to it than
  faster-whisper is.
- That a stranger can follow this page without help. If you get stuck, that is our mistake, and worth a report.
