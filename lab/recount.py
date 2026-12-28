"""Recomputes the published numbers from the raw files in lab/results.

    python lab/recount.py            fails if a page disagrees with the raw files
    python lab/recount.py --write    writes the tables into the pages

It needs only Python 3.9 or newer: no card, no model, no recordings. The tables in the pages are
between <!-- counted: NAME --> and <!-- end -->. Sentences with numbers are listed in SENTENCES, and
any other time in ms on a page must be one of the computed ones.
"""

import csv
import difflib
import hashlib
import random
import re
import sys
from pathlib import Path
from statistics import median

from check_yourself import differences, slowest, table, words

ROOT = Path(__file__).resolve().parent.parent
RESULTS = ROOT / "lab" / "results"
PAGES = ["README.md", "CHANGELOG.md", "docs/benchmarks.md", "docs/evidence.md"]
PAGES += ["docs/index.html"]
SETS = {
    "unscripted": "Business calls",
    "other": "Books read aloud, 33 readers",
    "final3": "Books read aloud, 9 other readers",
}
ENGINES = {"faster_whisper": "fw", "murmur": "murmur"}  # names in the two kinds of file


def rows(name):
    with open(RESULTS / name, encoding="utf-8", newline="") as f:
        return list(csv.DictReader(f))


def percentile(values, percent):
    values = sorted(values)
    at = (len(values) - 1) * percent / 100
    low = int(at)
    high = min(low + 1, len(values) - 1)
    return values[low] + (values[high] - values[low]) * (at - low)


def phrase_times():
    """Per set: number of phrases, and typical and slowest 5% from the middle run of each."""
    runs = {}
    for r in rows("forecast-benchmark.csv"):
        times = tuple(float(r[e + "_ms"]) for e in ENGINES)
        runs.setdefault(r["set"], {}).setdefault(int(r["phrase"]), []).append(times)
    found = {}
    for name, phrases in runs.items():
        assert all(len(p) == 3 for p in phrases.values())
        middle = [
            [median(run[e] for run in p) for p in phrases.values()] for e in (0, 1)
        ]
        found[name] = dict(
            phrases=len(phrases),
            typical=[median(m) for m in middle],
            slow=[percentile(m, 95) for m in middle],
            least=min(a / b for p in phrases.values() for a, b in p),
        )
    return found


def wrong_words():
    """Per set and engine: [all, replaced, left out, added], and the range of the difference."""
    found = {}
    for name in SETS:
        own = [r for r in rows("forecast-words.csv") if r["set"] == name]
        kinds = ("replaced", "left_out", "added")
        counts = {
            e: [[int(r[f"{e}_{k}"]) for k in kinds] for r in own]
            for e in ENGINES.values()
        }
        spoken = [int(r["words"]) for r in own]
        gaps = [sum(m) - sum(f) for f, m in zip(counts["fw"], counts["murmur"])]
        dice, seen = random.Random(1), []
        for _ in range(2000):
            drawn = dice.choices(range(len(own)), k=len(own))
            all_words = sum(spoken[i] for i in drawn)
            seen.append(100 * sum(gaps[i] for i in drawn) / all_words)
        found[name] = dict(
            words=sum(spoken),
            recordings=len(own),
            worse=sum(g > 0 for g in gaps),
            once=[sum(int(r[k]) for r in own) for k in ("fw_once", "murmur_once")],
            range=(percentile(seen, 2.5), percentile(seen, 97.5)),
            **{e: [sum(map(sum, c)), *map(sum, zip(*c))] for e, c in counts.items()},
        )
    return found


def texts_fit(counted):
    """The words of the LibriSpeech sets, counted again from the published texts."""
    for name in ("other", "final3"):
        own = [r for r in rows("forecast-librispeech-texts.csv") if r["set"] == name]
        for column, e in ENGINES.items():
            again = sum(
                differences(r["truth_cleaned"].split(), r[column + "_cleaned"].split())[
                    0
                ]
                for r in own
            )
            if again != counted[name][e][0]:
                sys.exit(f"{name}, {e}: {again} word errors in the texts")


def marked(text, others):
    """The words of a text that the other one does not have at this place, in bold."""
    raw = [w for w in text.split() if words(w)]
    clean = [(w, i) for i, r in enumerate(raw) for w in words(r)]
    same = difflib.SequenceMatcher(None, [w for w, _ in clean], others, autojunk=False)
    right = {b.a + k for b in same.get_matching_blocks() for k in range(b.size)}
    wrong = {i for k, (_, i) in enumerate(clean) if k not in right}
    return " ".join(f"**{r}**" if i in wrong else r for i, r in enumerate(raw))


def samples(items):
    """The first ten sentences in the order of the SHA-256 of their names, and the five worst."""

    def lines(some):
        out = ["| recording | correct text | Murmur wrote |", "|---|---|---|"]
        for s in some:
            truth, text = s["truth"].lower(), s["murmur"]
            out.append(
                f"| {s['name']} | {marked(truth, words(text))} "
                f"| {marked(text, words(truth)) or '(nothing)'} |"
            )
        return "\n".join(out)

    order = sorted(items, key=lambda s: hashlib.sha256(s["name"].encode()).digest())
    worst = sorted(order, key=lambda s: -s["murmur_wrong"][0])
    return lines(order[:10]), lines(worst[:5])


def example(items, name="1650-173552-0009"):
    """One of the ten samples, for the README and the website."""
    order = sorted(items, key=lambda s: hashlib.sha256(s["name"].encode()).digest())
    s = next(s for s in order[:10] if s["name"] == name)
    truth, text = s["truth"].lower(), s["murmur"]
    both = marked(truth, words(text)), marked(text, words(truth))
    truth, text = (t.replace("** **", " ") for t in both)
    site = [
        f"<div><dt>{head}</dt><dd>"
        + re.sub(r"\*\*(.+?)\*\*", r"<mark>\1</mark>", t)
        + "</dd></div>"
        for head, t in (("Read aloud", truth), ("Murmur wrote", text))
    ]
    return f"> Read aloud: {truth}\n>\n> Murmur wrote: {text}", "\n".join(site)


def number(x):
    return f"{x:.1f}"


def pair(values):
    return " / ".join(map(number, values)) + " ms"


def everything():
    """The tables by name, and the values that sentences may use."""
    times, wrong = phrase_times(), wrong_words()
    texts_fit(wrong)
    speed = ["| | median | 95% within | speedup, median | speedup, 95% |"]
    speed[0] += " smallest speedup in any run |"
    speed.append("|---|---|---|---|---|---|")
    count = ["| | words | faster-whisper | Murmur | difference (95% interval) |"]
    count.append("|---|---|---|---|---|")
    kinds = ["| | faster-whisper | Murmur |", "|---|---|---|"]
    v = {}
    for name, title in SETS.items():
        t, w = times[name], wrong[name]
        ratio = [t[k][0] / t[k][1] for k in ("typical", "slow")]
        speed.append(
            f"| {title}, {t['phrases']} phrases | {pair(t['typical'])} | {pair(t['slow'])} "
            f"| {ratio[0]:.1f} | {ratio[1]:.1f} | {t['least']:.1f} |"
        )
        share = [
            f"{w[e][0]} ({100 * w[e][0] / w['words']:.1f}%)" for e in ("fw", "murmur")
        ]
        low, high = w["range"]
        count.append(
            f"| {title} | {w['words']} | {share[0]} | {share[1]} "
            f"| {low:+.1f} to {high:+.1f} points |"
        )
        split = [" / ".join(map(str, w[e][1:])) for e in ("fw", "murmur")]
        kinds.append(f"| {title} | {split[0]} | {split[1]} |")
        v[name] = dict(**w)
    live = [[float(r[k]) for r in rows("forecast-live.csv")] for k in LIVE]
    first = ["| | median | 95% within | slowest |", "|---|---|---|---|"]
    for label, x in zip(("faster-whisper, final text", "Murmur, first draft"), live):
        cells = (median(x), percentile(x, 95), max(x))
        first.append(
            f"| {label} | " + " | ".join(f"{number(c)} ms" for c in cells) + " |"
        )
    tables = dict(speed=speed, words=count, kinds=kinds, first=first)
    tables = {k: "\n".join(x) for k, x in tables.items()}
    for path in sorted((RESULTS / "check-yourself").glob("*.csv")):
        items = rows(f"check-yourself/{path.name}")
        tables[path.stem] = table(items)
        v[path.stem.replace("-", "_")] = facts(items)
        if path.stem == "dev-other":
            tables["samples"], tables["worst"] = samples(items)
            tables["example"], tables["site-example"] = example(items)
    tables["site-files"] = site_files(v)
    tables["site-bars"] = site_bars(v["dev_other"])
    tables["files"] = files(v)
    return tables, v


LIVE = ("faster_whisper_first_ms", "murmur_first_ms")


def facts(items):
    """What sentences need of one run of check_yourself.py. `table` has counted the words."""
    found = dict(files=len(items), minutes=sum(float(s["seconds"]) for s in items) / 60)
    found["words"] = sum(len(words(s["truth"])) for s in items)
    for who in ("murmur", "other"):
        times = [float(s[who + "_s"]) for s in items]
        wrong = sum(s[who + "_wrong"][0] for s in items)
        found[who] = dict(
            typical=1000 * median(times),
            slow=1000 * slowest(times),
            total=sum(times),
            share=100 * wrong / found["words"],
        )
    found["ratio"] = found["other"]["total"] / found["murmur"]["total"]
    return found


def files(v):
    """For the README: whole files, timed from outside."""
    out = ["| | | faster-whisper | Murmur |", "|---|---|---|---|"]
    s, j, b = v["dev_other"], v["dev_other_joined"], v["dev_other_joined_batches"]
    o, m = s["other"], s["murmur"]
    head = f"**{s['files']} short files**, one sentence each"
    out.append(
        f"| {head} | median time | {o['typical']:.0f} ms | {m['typical']:.0f} ms |"
    )
    out.append(f"| | 95% within | {o['slow']:.0f} ms | {m['slow']:.0f} ms |")
    out.append(f"| | word errors | {o['share']:.1f}% | {m['share']:.1f}% |")
    o, m = j["other"], j["murmur"]
    head = f"**{j['files']} long files**, {j['minutes']:.0f} minutes in total"
    both = f"{o['total']:.0f} s, or {b['other']['total']:.0f} s in batches"
    out.append(f"| {head} | total time | {both} | {m['total']:.1f} s |")
    both = f"{o['share']:.1f}%, or {b['other']['share']:.1f}% in batches"
    out.append(f"| | word errors | {both} | {m['share']:.1f}% |")
    return "\n".join(out)


def site_files(v):
    """The table of the README as HTML."""
    out = []
    for line in files(v).splitlines()[2:]:
        head, label, *times = [c.strip() for c in line.strip("|").split("|")]
        if head:
            title, _, rest = head.replace("**", "").partition(",")
            out += ["</tbody>"] if out else []
            out += ["<tbody>", '<tr class="set"><th colspan="3" scope="rowgroup">']
            out[-1] += f"{title} <small>{rest.strip()}</small></th></tr>"
        cells = "".join(f"<td>{c}</td>" for c in times)
        out.append(f'<tr><th scope="row">{label}</th>{cells}</tr>')
    return "\n".join([*out, "</tbody>"])


def site_bars(s, top=500):
    """The bars of the website, from 0 to `top` ms."""
    lines = []
    for name, who, mine in (
        ("faster-whisper", "other", ""),
        ("Murmur", "murmur", " mine"),
    ):
        typical, slow = s[who]["typical"], s[who]["slow"]
        assert slow < top
        lines.append(
            f'<div class="bar{mine}"><p><b>{name}</b> <span>median {typical:.0f} ms, '
            f'95% within {slow:.0f} ms</span></p><div class="track">'
            f'<i style="width:{100 * slow / top:.2f}%"></i>'
            f'<i style="width:{100 * typical / top:.2f}%"></i></div></div>'
        )
    return "\n".join(lines)


# Sentences that the pages must contain, with the computed values filled in.
LONG = (
    "{dev_other_joined[minutes]:.0f} minutes of audiobooks in "
    "{dev_other_joined[murmur][total]:.0f} seconds, not counting the time to load. faster-whisper "
    "needed {dev_other_joined_batches[other][total]:.0f} to "
    "{dev_other_joined[other][total]:.0f} seconds"
)
OUTSIDE = (
    "Murmur was {dev_other[ratio]:.0f} times as fast as faster-whisper on short files, and "
    "{dev_other_joined_batches[ratio]:.0f} to {dev_other_joined[ratio]:.0f} times as fast on "
    "long ones"
)
SPLIT = (
    "faster-whisper leaves out more words ({unscripted[fw][2]} against {unscripted[murmur][2]}), "
    "and Murmur adds more ({unscripted[murmur][3]} against {unscripted[fw][3]})"
)
ONCE = (
    "If a word said twice in a row is counted once in all texts, the errors fall to "
    "{unscripted[once][0]} and {unscripted[once][1]}"
)
WORSE = (
    "{unscripted[recordings]} business calls, and Murmur did worse on "
    "{unscripted[worse]} of them"
)
SENTENCES = {
    "README.md": [LONG],
    "CHANGELOG.md": [LONG],
    "docs/benchmarks.md": [OUTSIDE, SPLIT, ONCE, WORSE],
    "docs/index.html": [LONG],
}


def main():
    tables, v = everything()
    bad = []
    counted = set(re.findall(r"\d+(?:\.\d+)?(?= ms)", "\n".join(tables.values())))
    counted |= set(re.findall(r"\d+\.\d(?= / \d+\.\d ms)", tables["speed"]))
    for page in PAGES:
        path = ROOT / page
        old = path.read_text(encoding="utf-8")

        def fill(found):
            return f"{found[1]}\n{tables[found[2]]}\n{found[4]}"

        block = r"([ \t]*<!-- counted: ([\w-]+) -->)\n(.*?)([ \t]*<!-- end -->)"
        new = re.sub(block, fill, old, flags=re.S)
        if new != old and "--write" in sys.argv:
            path.write_text(new, encoding="utf-8", newline="\n")
        elif new != old:
            bad.append(f"{page}: a table does not match the raw files")
        plain = " ".join(
            re.sub(r"<!--.*?-->|<[^>]+>|\*\*", "", new, flags=re.S).split()
        )
        for sentence in SENTENCES.get(page, []):
            if (wanted := sentence.format(**v)) not in plain:
                bad.append(f'{page}: does not contain "{wanted}"')
        for ms in (
            set(re.findall(r"\d+(?:\.\d+)?(?=(?:\u00a0| )ms\b)", plain)) - counted
        ):
            if ms not in NOT_COUNTED.get(page, {}):
                bad.append(f"{page}: {ms} ms is not in the raw files")
    if bad:
        sys.exit("\n".join(bad))
    print(f"{len(tables)} tables and all sentences match the raw files.")


# Times in ms that do not come from these files, and what they are.
NOT_COUNTED = {
    "README.md": {"5": "the median for one phrase, 4.3 to 4.7 ms, rounded"},
    "docs/index.html": {
        "32": "an example of the output of doctor",
        "500": "the scale of the bars",
    },
    "docs/benchmarks.md": {
        "320": "the pause, section 17 of the report",
        "300": "a setting of the voice detector",
        "200": "a setting of the voice detector",
        "232": "section 15 of the report",
        "92": "section 15 of the report",
        "356": "section 15 of the report",
    },
}


if __name__ == "__main__":
    main()
