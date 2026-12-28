"""Check Murmur yourself, on your own computer, with recordings that anybody can download.

You need: Python 3.9 or newer, a Murmur that works, and a part of LibriSpeech as it comes from
https://www.openslr.org/12 (for example test-clean.tar.gz), unpacked. This file needs no other
package. With --compare it also runs faster-whisper on the card, if that is installed:

    pip install faster-whisper "av<19" nvidia-cublas-cu12 "nvidia-cudnn-cu12==9.*"

    python check_yourself.py LibriSpeech/test-clean --minutes 5
    python check_yourself.py LibriSpeech/test-clean --compare large-v3-turbo
    python check_yourself.py --recount sentences.csv

What it does, in this order:
1. Picks sentences. --minutes takes them in the order of the SHA-256 of --seed and the sentence's
   name, so nobody can choose nice ones. Choose a seed of your own. Without --minutes: all of them.
2. Copies only the sound to an empty folder, as 1.flac, 2.flac and so on. The right texts stay here.
3. Starts murmur.exe as you would, and notes with its own clock when each text arrives. What Murmur
   says about its own speed is not used. faster-whisper gets the same files, in turns of 100, so
   that both have the same if the computer gets busy or hot.
4. Counts the words that differ, and writes sentences.csv (every sentence: the right text, both
   texts, both times) and summary.md (the table, your computer, checksums of what was run).

What is in a time: opening the file, decoding it, and writing the text; for Murmur also the way of
the text to this program. Loading is apart: in each turn both get the first file twice, and the
first time does not count. --join makes one long WAV file of all sentences of a reader (needs
faster-whisper, which decodes them), because long files are another matter than single sentences.
"""

import argparse
import csv
import hashlib
import importlib.util
import json
import os
import platform
import random
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unicodedata
import wave
from pathlib import Path
from statistics import median

SPELLINGS = {"mr": "mister", "mrs": "missus", "dr": "doctor", "st": "saint"}
FIELDS = "name speaker seconds truth murmur murmur_s other other_s".split()


def words(text):
    """The same clean-up for the right text and for both programs: small letters, no marks, no
    accents, and four short forms written out. Numbers stay as they are, so "20" for "twenty"
    counts as wrong, for both."""
    text = unicodedata.normalize("NFKD", text.lower().replace("\u2019", "'"))
    text = "".join(c for c in text if not unicodedata.combining(c))
    found = re.findall(r"[a-z0-9]+(?:'[a-z0-9]+)*", text)
    return [SPELLINGS.get(w, w) for w in found]


def differences(truth, written):
    """The fewest changes that make one list of words the other (Levenshtein's distance), as
    (all, replaced, left out, added)."""
    row = [(i, 0, 0, i) for i in range(len(written) + 1)]
    for t in truth:
        left_out = (row[0][0] + 1, 0, row[0][2] + 1, 0)
        new = [left_out]
        for i, w in enumerate(written):
            n, r, o, a = row[i]
            same = (n, r, o, a) if t == w else (n + 1, r + 1, o, a)
            n, r, o, a = row[i + 1]
            out = (n + 1, r, o + 1, a)
            n, r, o, a = new[i]
            new.append(min(same, out, (n + 1, r, o, a + 1)))
        row = new
    return row[-1]


def flac_seconds(path):
    """From the head of the file: 20 bits samples a second, 36 bits number of samples."""
    with open(path, "rb") as f:
        head = f.read(26)
    if head[:4] != b"fLaC":
        sys.exit(f"{path} is not a FLAC file")
    return (
        int.from_bytes(head[21:26], "big")
        % 2**36
        / (int.from_bytes(head[18:21], "big") >> 4)
    )


def sentences(folders, seed, minutes):
    found = []
    for texts in sorted(t for f in folders for t in Path(f).rglob("*.trans.txt")):
        for line in texts.read_text(encoding="utf-8").splitlines():
            name, truth = line.split(" ", 1)
            path = texts.with_name(name + ".flac")
            seconds = flac_seconds(path)
            speaker = name.split("-")[0]
            found.append(
                dict(
                    name=name, speaker=speaker, seconds=seconds, truth=truth, path=path
                )
            )
    if not found:
        sys.exit(f"no LibriSpeech texts (*.trans.txt) in {folders}")
    if minutes:
        found.sort(key=lambda s: hashlib.sha256((seed + s["name"]).encode()).digest())
        total, kept = 0, []
        while found and total < 60 * minutes:
            kept.append(found.pop(0))
            total += kept[-1]["seconds"]
        found = kept
    return found


def join(items, folder):
    """All chosen sentences of a reader, in the order of their names, as one WAV file."""
    from faster_whisper import decode_audio

    joined = []
    for speaker in sorted({s["speaker"] for s in items}):
        own = sorted(
            (s for s in items if s["speaker"] == speaker), key=lambda s: s["name"]
        )
        path = Path(folder, f"{len(joined) + 1}.wav")
        with wave.open(str(path), "wb") as f:
            f.setparams((1, 2, 16000, 0, "NONE", ""))
            for s in own:
                sound = decode_audio(str(s["path"]))
                f.writeframes((sound * 32768).clip(-32768, 32767).astype("<i2"))
        joined.append(
            dict(
                name=speaker,
                speaker=speaker,
                seconds=sum(s["seconds"] for s in own),
                truth=" ".join(s["truth"] for s in own),
                path=path,
            )
        )
    return joined


def run_murmur(program, folder, part):
    """Gives murmur.exe the files and notes when each text arrives. Returns seconds of loading."""
    command = [program, "transcribe", "--json", part[0]["file"]]
    command += [s["file"] for s in part]
    clock = time.perf_counter()
    process = subprocess.Popen(command, cwd=folder, stdout=subprocess.PIPE)
    limit = threading.Timer(300 + sum(s["seconds"] for s in part), process.kill)
    limit.start()
    times = []
    for line in process.stdout:
        now = time.perf_counter()
        answer = json.loads(line)
        if answer["type"] in ("file", "error") and "file" in answer:
            if times:  # the first file comes twice, and only its second time counts
                part[len(times) - 1]["murmur"] = answer.get("text", "")
                part[len(times) - 1]["murmur_s"] = now - clock
            times.append(now - clock)
            clock = now
    limit.cancel()
    if process.wait() not in (0, 5) or len(times) != len(part) + 1:
        sys.exit(f"Murmur stopped early, with exit code {process.returncode}")
    return times[0]


class FasterWhisper:
    def __init__(self, model, beam, batch):
        for package in importlib.util.find_spec("nvidia").submodule_search_locations:
            for libraries in Path(package).glob(
                "*/bin"
            ):  # where pip puts NVIDIA's DLLs
                os.environ["PATH"] = f"{libraries}{os.pathsep}{os.environ['PATH']}"
        import faster_whisper as fw

        clock = time.perf_counter()
        self.engine = fw.WhisperModel(model, device="cuda", compute_type="float16")
        self.settings = dict(language="en", beam_size=beam)
        self.about = f"faster-whisper {fw.__version__}, beam {beam}"
        if batch:
            self.engine = fw.BatchedInferencePipeline(self.engine)
            self.settings["batch_size"] = batch
            self.about += f", batches of {batch}"
        self.about += f", loaded in {time.perf_counter() - clock:.1f} s"

    def run(self, folder, part):
        for s in [part[0], *part]:  # the first file twice, as for Murmur
            clock = time.perf_counter()
            path = os.path.join(folder, s["file"])
            segments, _ = self.engine.transcribe(path, **self.settings)
            s["other"] = " ".join(x.text.strip() for x in segments)
            s["other_s"] = time.perf_counter() - clock


def slowest(times):
    return sorted(times)[int(0.95 * len(times))]


def table(items):
    """The table as Markdown. Everything in it comes from sentences.csv."""
    rows = []
    for who, name in (("murmur", "Murmur"), ("other", "faster-whisper")):
        if not items[0].get(who + "_s"):
            continue
        times = [float(s[who + "_s"]) for s in items]
        for s in items:
            s[who + "_wrong"] = differences(words(s["truth"]), words(s[who]))
        wrong, replaced, left, added = (
            sum(s[who + "_wrong"][i] for s in items) for i in range(4)
        )
        spoken = sum(len(words(s["truth"])) for s in items)
        rows.append(
            f"| {name} | {1000 * median(times):.1f} ms | {1000 * slowest(times):.1f} ms "
            f"| {sum(times):.1f} s | {wrong} ({100 * wrong / spoken:.2f}%) "
            f"| {replaced} / {left} / {added} |"
        )
    sound = sum(float(s["seconds"]) for s in items)
    lines = [
        f"{len(items)} recordings, {len({s['speaker'] for s in items})} readers, "
        f"{sound / 60:.1f} minutes, {spoken} words.",
        "",
        "| | typical | slowest 5% begin at | all together | words that differ "
        "| replaced / left out / added |",
        "|---|---|---|---|---|---|",
        *rows,
    ]
    if len(rows) == 2 and len({s["speaker"] for s in items}) >= 5:
        low, high = by_chance(items)
        lines += [
            "",
            f"Difference in words, Murmur minus faster-whisper: 95% range {low:+.2f} to "
            f"{high:+.2f} points, by drawing whole readers again and again.",
        ]
    return "\n".join(lines)


def by_chance(items, draws=2000):
    """How far the difference could move with other readers of the same kind."""
    readers = {}
    for s in items:
        r = readers.setdefault(s["speaker"], [0, 0])
        r[0] += s["murmur_wrong"][0] - s["other_wrong"][0]
        r[1] += len(words(s["truth"]))
    dice, all_, seen = random.Random(1), list(readers.values()), []
    for _ in range(draws):
        drawn = dice.choices(all_, k=len(all_))
        seen.append(100 * sum(r[0] for r in drawn) / sum(r[1] for r in drawn))
    seen.sort()
    return seen[int(0.025 * draws)], seen[int(0.975 * draws)]


def checksum(path):
    whole = hashlib.sha256()
    with open(path, "rb") as f:
        while part := f.read(1 << 20):
            whole.update(part)
    return f"{whole.hexdigest()}  {Path(path).name}"


def computer(program, whisper):
    """Facts for the reader of the result. No name of a user or folder."""
    import winreg

    key = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"
    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, key) as k:
        processor = winreg.QueryValueEx(k, "ProcessorNameString")[0]
    ask = "--query-gpu=name,driver_version,memory.total"
    card = ["nvidia-smi", ask, "--format=csv,noheader"]
    home = os.environ.get("MURMUR_HOME") or os.path.join(
        os.environ.get("LOCALAPPDATA", ""), "Murmur"
    )
    model = Path(os.environ.get("MURMUR_MODEL") or os.path.join(home, "model"))
    files = [program, *sorted(p for p in model.glob("*") if p.suffix != ".txt")]
    if whisper and os.path.isdir(whisper):
        files.append(Path(whisper, "model.bin"))
    return [
        platform.platform() + ", " + processor.strip(),
        subprocess.run(card, capture_output=True, text=True).stdout.strip(),
        subprocess.run(
            [program, "--version"], capture_output=True, text=True
        ).stdout.strip(),
        *map(checksum, files),
    ]


def main():
    p = argparse.ArgumentParser(description="Checks Murmur on LibriSpeech.")
    p.add_argument("speech", nargs="*", help="folders of LibriSpeech")
    p.add_argument("--murmur", default=shutil.which("murmur"), help="murmur.exe")
    p.add_argument("--minutes", type=float, help="only so much speech")
    p.add_argument("--seed", default="", help="any word: another choice of sentences")
    p.add_argument("--join", action="store_true", help="one long file for each reader")
    p.add_argument(
        "--compare", metavar="MODEL", help="faster-whisper's model, name or folder"
    )
    p.add_argument(
        "--beam", type=int, default=5, help="faster-whisper's own default: 5"
    )
    p.add_argument("--batch", type=int, default=0, help="its mode for long files: 8")
    p.add_argument("--out", default="murmur-check", help="a folder for the results")
    p.add_argument("--recount", metavar="CSV", help="only count again, without a card")
    o = p.parse_args()
    if o.recount:
        with open(o.recount, encoding="utf-8", newline="") as f:
            print(table(list(csv.DictReader(f))))
        return
    if not (o.speech and o.murmur):
        p.error("give a folder of LibriSpeech, and --murmur if it is not in your PATH")
    program = os.path.abspath(o.murmur)
    items = sentences(o.speech, o.seed, o.minutes)
    with tempfile.TemporaryDirectory() as folder:
        if o.join:
            items = join(items, folder)
        for i, s in enumerate(items):
            s["file"] = f"{i + 1}{s['path'].suffix}"
            if not o.join:
                shutil.copyfile(s["path"], os.path.join(folder, s["file"]))
        other = FasterWhisper(o.compare, o.beam, o.batch) if o.compare else None
        size, loading = 1 if o.join else 100, []
        for start in range(0, len(items), size):
            part = items[start : start + size]
            loading.append(run_murmur(program, folder, part))
            if other:
                other.run(folder, part)
        notes = [f"Murmur loaded in {median(loading):.1f} s, with the first text."]
        notes += [other.about + f", in turns of {size}"] if other else []
    os.makedirs(o.out, exist_ok=True)
    chosen = f"--minutes {o.minutes or 'all'} --seed '{o.seed}' --join {o.join}"
    facts = [" ".join(Path(f).name for f in o.speech) + ", " + chosen, *notes]
    facts += computer(program, o.compare)
    summary = table(items) + "\n\n" + "\n".join("    " + f for f in facts) + "\n"
    print(summary)
    Path(o.out, "summary.md").write_text(summary, encoding="utf-8")
    with open(
        os.path.join(o.out, "sentences.csv"), "w", encoding="utf-8", newline=""
    ) as f:
        out = csv.DictWriter(f, FIELDS, extrasaction="ignore", lineterminator="\n")
        out.writeheader()
        for s in items:
            s.update({k: f"{s[k]:.4f}" for k in s if k.endswith("_s")})
            out.writerow(s)


if __name__ == "__main__":
    main()
