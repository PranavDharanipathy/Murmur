"""Recomputes published numbers from the raw files in lab/results.

    python lab/recount.py            fails if a page disagrees with the raw files
    python lab/recount.py --write    writes the tables into the pages, and the list for the search

It needs only Python 3.9 or newer: no card, no model, no recordings. It checks four things:

- the tables between <!-- counted: NAME --> and <!-- end -->. TABLES says which ones each page must
  have, exactly once.
- the sentences in SENTENCES, which must stand in the page with the computed numbers.
- every time in ms on a page in TABLES. It must be one of the computed times, or be listed in
  NOT_COUNTED with the place that it comes from.
- the website: that docs/site/find.json, the list for its search, was made from the present pages,
  that each address has the hash of its file, that every link into a page leads somewhere, and that
  no file is larger than LIMITS allows.

It does not check any other number: see NOT_CHECKED, which it prints at the end.
"""

import csv
import difflib
import gzip
import hashlib
import json
import random
import re
import sys
import unicodedata
from html.parser import HTMLParser
from pathlib import Path
from statistics import median

from check_yourself import differences, slowest, table, words

ROOT = Path(__file__).resolve().parent.parent
RESULTS = ROOT / "lab" / "results"
# The tables that each page must have
TABLES = {
    "README.md": ["example", "files"],
    "CHANGELOG.md": [],
    "docs/benchmarks.md": [
        *["test-clean", "test-clean-joined", "test-clean-joined-quickest", "openai"],
        *["dev-other", "dev-other-beam-1"],
        *["dev-other-joined", "dev-other-joined-quickest"],
        *["speed", "words", "kinds", "first"],
    ],
    "docs/evidence.md": ["samples", "worst"],
    "docs/index.html": ["site-example", "site-bars", "site-files"],
}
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
            runs=sum(map(len, phrases.values())),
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
            words_once=sum(int(r["words_once"]) for r in own),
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
    """The first ten sentences in the order of the SHA-256 of their names, and the three worst."""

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
    return lines(order[:10]), lines(worst[:3])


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
        gap = w["fw"][0] - w["murmur"][0]
        shrinks = 1 - (w["once"][0] - w["once"][1]) / gap
        v[name] = dict(
            **w,
            ratio=ratio[0],
            least_ms=t["typical"][1],
            one_in=IN_WORDS.get(round(w["words"] / w["murmur"][0])),
            shrinks="a third" if 0.3 < shrinks < 0.37 else f"{100 * shrinks:.0f}%",
        )
    v["phrases"] = dict(
        runs=sum(t["runs"] for t in times.values()),
        low=min(v[n]["ratio"] for n in SETS),
        high=max(v[n]["ratio"] for n in SETS),
        low_ms=min(v[n]["least_ms"] for n in SETS),
        high_ms=max(v[n]["least_ms"] for n in SETS),
    )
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
        if path.stem == "test-clean":
            v["by_chance"] = {f"m{m}": small_samples(items, m) for m in (5, 60)}
        if path.stem == "dev-other":
            tables["samples"], tables["worst"] = samples(items)
            tables["example"], tables["site-example"] = example(items)
    # all audiobooks: the runs of whole files, and the two sets of phrases
    books = [x["one_in"] for x in v.values() if "minutes" in x]
    books += [v[n]["words"] / v[n]["murmur"][0] for n in ("other", "final3")]
    v["books"] = dict(least=min(books), most=max(books))
    joined, quickest = v["test_clean_joined"], v["test_clean_joined_quickest"]
    v["long"] = dict(
        hours=joined["minutes"] / 60,
        files=joined["files"],
        murmur=sorted(r["murmur"]["total"] for r in (joined, quickest)),
        default=joined["other"]["total"] / 60,
        quickest=quickest["other"]["total"] / 60,
    )
    v["loading"] = loading()
    tables["openai"] = openai()
    v["watched"] = watched()
    tables["site-files"] = site_files(v)
    tables["site-bars"] = site_bars(v["test_clean"])
    tables["files"] = files(v)
    return tables, v


LIVE = ("faster_whisper_first_ms", "murmur_first_ms")
IN_WORDS = {8: "eight", 9: "nine", 10: "ten", 11: "eleven", 12: "twelve"}
SEEDS = 400


def small_samples(items, minutes):
    """In how many samples of this size Murmur has more word errors. They are picked as in
    check_yourself.py, with the numbers from 0 to SEEDS - 1 as seeds."""
    all_ = [
        (s["name"], float(s["seconds"]), s["murmur_wrong"][0] - s["other_wrong"][0])
        for s in items
    ]
    more = 0
    for seed in range(SEEDS):
        total = gap = 0
        for _, seconds, wrong in sorted(
            all_, key=lambda s: hashlib.sha256(f"{seed}{s[0]}".encode()).digest()
        ):
            if total >= 60 * minutes:
                break
            total += seconds
            gap += wrong
        more += gap > 0
    return more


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
            hour=sum(times) / found["minutes"] * 60,
            share=100 * wrong / found["words"],
        )
    found["one_in"] = found["words"] / sum(s["murmur_wrong"][0] for s in items)
    found["shortest"], found["longest"] = (
        f(float(s["seconds"]) for s in items) / 60 for f in (min, max)
    )
    found["ratio"] = found["other"]["total"] / found["murmur"]["total"]
    return found


def loading():
    """The time from starting a program to the text of an 11-second file."""
    times = rows("loading.csv")
    return {
        who: dict(
            typical=median(float(r[who + "_s"]) for r in times),
            low=min(float(r[who + "_s"]) for r in times),
            high=max(float(r[who + "_s"]) for r in times),
        )
        for who in ("murmur", "faster_whisper")
    }


def openai():
    """The word errors of the runs with test-clean, counted with OpenAI's normalizer."""
    out = ["| | words | faster-whisper | Murmur |", "|---|---|---|---|"]
    for r in rows("openai-normalizer.csv"):
        n = int(r["words"])
        both = [int(r["faster_whisper_errors"]), int(r["murmur_errors"])]
        cells = " | ".join(f"{x} ({100 * x / n:.2f}%)" for x in both)
        out.append(f"| {r['run']} | {n} | {cells} |")
    return "\n".join(out)


def watched():
    """The output of watch_connections.py: first the control, then Murmur."""
    text = (RESULTS / "connections.txt").read_text(encoding="utf-8")
    _, looks = re.findall(r"Looked (\d+) times in ([\d.]+) s", text)
    assert "Found no TCP connection and no UDP port" in text
    seen = re.search(r"Saw (\d+) of 100 connections", text)[1]
    return dict(looks=looks[0], seconds=float(looks[1]), seen=seen)


def files(v):
    """For the README: whole files, timed from outside."""
    out = ["| | | faster-whisper | Murmur |", "|---|---|---|---|"]
    s, j = v["test_clean"], v["test_clean_joined"]
    q = v["test_clean_joined_quickest"]
    o, m = s["other"], s["murmur"]
    head = f"**{s['files']} short files**, one sentence each"
    out.append(
        f"| {head} | median time | {o['typical']:.0f} ms | {m['typical']:.0f} ms |"
    )
    out.append(f"| | 95% within | {o['slow']:.0f} ms | {m['slow']:.0f} ms |")
    out.append(f"| | word errors | {o['share']:.1f}% | {m['share']:.1f}% |")
    o, m = j["other"], j["murmur"]
    assert round(j["shortest"]) == round(j["longest"])
    head = (
        f"**{j['files']} long files**, about {j['longest']:.0f} minutes each, "
        "made by joining sentences"
    )
    low, high = v["long"]["murmur"]
    both = f"{q['other']['total']:.0f} to {o['total']:.0f} s"
    out.append(f"| {head} | total time | {both} | {low:.0f} to {high:.0f} s |")
    both = " to ".join(f"{x:.1f}%" for x in sorted((o["share"], q["other"]["share"])))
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


# The website: the list for its search, the versions in its addresses, and its weight
SITE = "docs/index.html"
FIND = "docs/site/find.json"
GUIDES = {  # The pages that the search knows besides index.html, and what it calls them
    "commands": "Commands",
    "install": "Installing",
    "troubleshooting": "Troubleshooting",
    "privacy": "Privacy",
    "benchmarks": "Benchmarks",
    "evidence": "Check it yourself",
    "porting": "Porting",
}
FIRST = [SITE, "docs/style.css", "docs/site/page.js", "docs/site/instrument-sans.woff2"]
FIRST += ["docs/favicon.svg"]  # what the first view loads
LIMITS = {  # bytes, compressed as GitHub Pages does it, except for the font and the recording
    SITE: 18_000,
    "docs/style.css": 12_000,
    "docs/site/page.js": 12_000,
    "docs/site/instrument-sans.woff2": 31_000,
    "docs/site/kennedy-1961.mp3": 60_000,
    FIND: 25_000,
}
FIRST_VIEW = 80_000
LITTLE = set(
    "a an and are as at be but by can do does for from has have if in into is it its of on or so "
    "than that the their them then there these they this to was were will with you your not no "
    "which when where what how one two also only more most other each every some same such".split()
)
VOID = {"br", "wbr", "img", "input", "meta", "link", "hr"}
FILES = "https://github.com/PranavDharanipathy/Murmur/blob/main/"
GITHUB = FILES + "docs/"


class Site(HTMLParser):
    """The entries of index.html: every element with an id and the attribute data-find.

    Its text is the text of its element without the entries inside. The title is its first
    heading, or else its first sentence."""

    BLOCKS = set("p li dd dt div h1 h2 h3 td th tr pre summary".split())
    TITLES = {"h1", "h2", "h3", "dt", "summary"}

    def __init__(self, text):
        super().__init__()
        self.found, self.open, self.ids, self.links = [], [], [], []
        self.places, self.lost = (
            [],
            [],
        )  # open elements with an id, places the search misses
        self.feed(text)

    def handle_starttag(self, tag, attributes):
        a = dict(attributes)
        self.ids += [a["id"]] if "id" in a else []
        if tag in ("section", "h2", "h3"):
            near = a if tag == "section" else next(filter(None, self.places[::-1]), {})
            if "data-find" not in near and near.get("id"):
                self.lost.append(near["id"])
        self.links += [a["href"]] if tag == "a" else []
        if tag in VOID:
            return self.handle_data("" if tag == "wbr" else " ")
        _, entry, silent = self.open[-1] if self.open else ("", None, False)
        silent = silent or "hidden" in a or tag in ("svg", "script", "style", "title")
        if "data-find" in a:
            entry = dict(id=a["id"], title="", text="", more=a["data-find"], head=None)
            entry["inside"] = self.open[-1][1] if self.open else None
            self.found.append(entry)
        if entry and tag in self.TITLES and entry["head"] is None:
            entry["head"] = len(self.open)
            if (
                tag == "dt" and entry["inside"]
            ):  # "No" says nothing without its question
                entry["title"] = entry["inside"]["title"] + " "
                entry["whole"] = True  # its text is the answer, so it is not cut
        self.open.append((tag, entry, silent))
        self.places.append(a if "id" in a else None)
        self.handle_data(" " if tag in self.BLOCKS else "")

    def handle_endtag(self, tag):
        last, after = "", ": " if tag == "dt" else " "
        while self.open and last != tag:
            last, entry, _ = self.open.pop()
            self.places.pop()
            if entry and entry["head"] == len(self.open):
                entry["head"], after = "done", " "
        self.handle_data(after if tag in self.BLOCKS else "")

    def handle_data(self, data):
        _, entry, silent = self.open[-1] if self.open else ("", None, True)
        if entry and not silent:
            entry["title" if isinstance(entry["head"], int) else "text"] += data


def sections(name):
    """The headings of a page in docs, with GitHub's anchors, and the text below each."""
    out, seen, code = [], {}, False
    for line in (ROOT / "docs" / f"{name}.md").read_text(encoding="utf-8").splitlines():
        code ^= line.startswith("```")
        head = None if code else re.match(r"#{1,3} (.+)", line)
        if head:
            title = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", head[1]).replace("`", "")
            anchor = re.sub(r"[^\w\- ]", "", title.lower()).replace(" ", "-")
            seen[anchor] = seen.get(anchor, -1) + 1
            anchor += f"-{seen[anchor]}" if seen[anchor] else ""
            out.append(dict(id=anchor, title=title, text="", more=""))
        elif out:
            out[-1]["text"] += line + "\n"
    return out


def listed(section):
    """The options, exit codes and variables in the tables of a section of commands.md."""
    for line in section["text"].splitlines():
        row = re.match(r"\| `?(--[\w-]+[^`|]*|MURMUR_\w+|\d+)`? \|(.*)\|\s*$", line)
        if row and (section["title"] == "Exit codes" or not row[1].isdigit()):
            title = "Exit code " * row[1].isdigit() + row[1]
            # The last cell explains an option. The one before it, if any, is its default.
            rest, _, text = (
                row[2].rpartition("|") if not row[1].isdigit() else ("", "", row[2])
            )
            more = f"{section['title']} {rest}"
            yield dict(id=section["id"], title=title, text=text, more=more)


def plain(text):
    """Markdown without its signs, on one line. What stands in code stays as it is."""
    code = []

    def keep(found):
        code.append(found[1])
        return f"\0{len(code) - 1}\0"

    text = re.sub(r"<!--.*?-->", "", text, flags=re.S)
    text = re.sub(
        r"```\w*\n(.*?)```|`([^`]+)`",
        lambda m: keep([0, m[1] or m[2]]),
        text,
        flags=re.S,
    )
    text = re.sub(r"^\s*\|?[-| :]+\|\s*$", "", text, flags=re.M)
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"[|]|^> ", " ", text.replace("*", ""), flags=re.M)
    return " ".join(re.sub(r"\0(\d+)\0", lambda m: code[int(m[1])], text).split())


def opening(text):
    """The start of a section, for its excerpt. A command and the sentence after it are not run
    together: it ends with the command if words lead to it, and leaves it out if none do.
    """
    before, block, after = re.match(
        r"(.*?)(```.*?```|$)(.*)", text, flags=re.S
    ).groups()
    if not block or len(plain(before)) >= 25:
        return before
    return before + block if before.strip() else opening(after)


def small(text):
    """The words as page.js cuts them: small letters, without accents."""
    text = unicodedata.normalize("NFKD", text).lower()
    return re.findall(
        r"[a-z0-9]+", "".join(c for c in text if not unicodedata.combining(c))
    )


def excerpt(text, most=110):
    first = re.match(r"(.{25,%d}?[.:!?])(\s|$)" % most, text)
    if first or len(text) <= most:
        return first[1] if first else text
    return text[:most].rsplit(" ", 1)[0] + " …"


def search_list(site):
    """docs/site/find.json: [page, anchor, title, first sentence, the other words once each].

    The words of data-find come first and end with a |, because they weigh more."""
    entries = []
    for number_, name in enumerate(["", *GUIDES]):
        found = sections(name) if name else site.found
        for s in found:
            both = [s, *listed(s)] if name == "commands" else [s]
            for e in both:
                text = plain(e["text"]) if name else " ".join(e["text"].split())
                title = " ".join(e["title"].split())
                if not title:  # one of the limits: its first sentence is the title
                    title, _, text = text.partition(". ")
                    title = title.rstrip(".") + "."
                line = (
                    text
                    if e.get("whole")
                    else excerpt(plain(opening(e["text"])) if name else text)
                )
                have = set(small(f"{title} {line}")) | LITTLE
                first = "" if name else " ".join(small(e["more"]))
                more = set(small(f"{text} {e['more']}")) - have - set(first.split())
                # Lone digits help nobody, nor do the many numbers of the measurements
                few = name in ("benchmarks", "evidence", "porting")
                more = {
                    w
                    for w in more
                    if len(w) > 1 and not (w.isdigit() and (few or len(w) < 3))
                }
                more = first + "|" * bool(first) + " ".join(sorted(more))
                entries.append([number_, e["id"], title, line, more])
    pages = json.dumps(list(GUIDES.items()), separators=(",", ":"))
    lines = [json.dumps(e, ensure_ascii=False, separators=(",", ":")) for e in entries]
    body = f'"p":{pages},"e":[\n' + ",\n".join(lines) + "\n]}\n"
    version = hashlib.sha256(body.encode()).hexdigest()[:8]
    return f'{{"v":"{version}",{body}', version


def website(new, write):
    """What is wrong with the website. `new` is the text of index.html with its tables."""

    def content(name):
        return (ROOT / name).read_bytes().replace(b"\r\n", b"\n")

    site, bad = Site(new), []
    found, version = search_list(site)
    versions = {"site/find.json": version}
    for name in ("style.css", "site/page.js"):
        versions[name] = hashlib.sha256(content(f"docs/{name}")).hexdigest()[:8]
    wanted = {FIND: found}
    for page, text in (
        (SITE, new),
        ("docs/404.html", content("docs/404.html").decode()),
    ):
        for name, v in versions.items():
            text = re.sub(re.escape(name) + r"(\?v=\w*)?\"", f'{name}?v={v}"', text)
        wanted[page] = text
    for page, text in wanted.items():
        path = ROOT / page
        if path.exists() and content(page) == text.encode():
            continue
        if write:
            path.write_text(text, encoding="utf-8", newline="\n")
        else:
            bad.append(
                f"{page}: does not match the pages. Run python lab/recount.py --write"
            )
    twice = {i for i in site.ids if site.ids.count(i) > 1}
    bad += [f"{SITE}: the id {i} is there twice" for i in sorted(twice)]
    bad += [f"{SITE}: the search misses {i}, it needs data-find" for i in site.lost]
    guides = {name: {s["id"] for s in sections(name)} for name in GUIDES}
    for link in dict.fromkeys(site.links):
        page, _, anchor = link.partition("#")
        name = page[len(GITHUB) :][:-3] if page.startswith(GITHUB) else None
        there = site.ids if not page else guides.get(name, [anchor])
        if anchor and anchor not in there:
            bad.append(f"{SITE}: the link {link} leads nowhere")
        elif page.startswith(FILES) and not (ROOT / page[len(FILES) :]).exists():
            bad.append(f"{SITE}: the file of the link {link} does not exist")
    size = {}
    for name in [*LIMITS, *FIRST]:
        data = wanted[name].encode() if name in wanted else content(name)
        packed = name.endswith((".woff2", ".mp3"))
        size[name] = len(data if packed else gzip.compress(data, 6))
        if size[name] > LIMITS.get(name, FIRST_VIEW):
            bad.append(f"{name}: {size[name]} bytes, more than {LIMITS[name]}")
    if sum(size[name] for name in FIRST) > FIRST_VIEW:
        bad.append(f"{SITE}: the first view is larger than {FIRST_VIEW} bytes")
    return bad


# Sentences that the pages must contain, with the computed values filled in.
LONG = (
    "{long[hours]:.1f} hours of audiobook sentences, joined into {long[files]} files, in "
    "{long[murmur][1]:.0f} seconds, not counting the time to load. faster-whisper needed "
    "{long[default]:.1f} minutes with its default settings and {long[quickest]:.1f} minutes with "
    "the quickest settings that were found"
)
MISTAKES = (
    "one word in {books[least]:.0f} to one in {books[most]:.0f} was wrong in "
    "audiobooks, and one in {unscripted[one_in]} in business calls"
)
LOADING = (
    "{loading[murmur][low]:.1f} to {loading[murmur][high]:.1f} seconds from starting Murmur to the "
    "text of an 11-second file, and {loading[faster_whisper][low]:.1f} to "
    "{loading[faster_whisper][high]:.1f} seconds for faster-whisper"
)
ENGINE = "the engine alone takes {phrases[low_ms]:.0f} to {phrases[high_ms]:.0f} ms"
OUTSIDE = (
    "Murmur was {test_clean[ratio]:.1f} times as fast as faster-whisper on short files, and "
    "{test_clean_joined_quickest[ratio]:.1f} to {test_clean_joined[ratio]:.1f} times as fast on "
    "long ones"
)
SPLIT = (
    "faster-whisper leaves out more words ({unscripted[fw][2]} against {unscripted[murmur][2]}), "
    "and Murmur adds more ({unscripted[murmur][3]} against {unscripted[fw][3]})"
)
ONCE = (
    "If a word said twice in a row is counted once in all texts, the errors fall to "
    "{unscripted[once][0]} and {unscripted[once][1]} of {unscripted[words_once]} words, and the "
    "gap shrinks by {unscripted[shrinks]}"
)
WORSE = (
    "{unscripted[recordings]} business calls, and Murmur did worse on "
    "{unscripted[worse]} of them"
)
SENTENCES = {
    "README.md": [LONG, MISTAKES, ENGINE, LOADING],
    "CHANGELOG.md": [LONG],
    "docs/benchmarks.md": [
        *[OUTSIDE, SPLIT, ONCE, WORSE, LOADING],
        "all {test_clean[files]} recordings of LibriSpeech test-clean",
        "all {dev_other[files]} recordings of LibriSpeech dev-other",
        "the worst of all {phrases[runs]} single runs",
    ],
    "docs/evidence.md": [
        "all {dev_other[files]} recordings of LibriSpeech dev-other",
        "In {by_chance[m5]} of 400 samples of 5 minutes, Murmur made more word errors than "
        "faster-whisper. With 60 minutes this happened in {by_chance[m60]} of 400",
        "For 60 minutes of speech, faster-whisper needed about "
        "{test_clean[other][hour]:.0f} seconds on the test laptop, and Murmur about "
        "{test_clean[murmur][hour]:.0f}",
        "Out of all {dev_other[files]}, these are the three",
        "transcribed all {dev_other[files]} recordings of LibriSpeech dev-other while the script "
        "looked {watched[looks]} times in {watched[seconds]:.0f} seconds",
        "it saw {watched[seen]} of 100 connections",
    ],
    "docs/index.html": [LONG, MISTAKES, LOADING],
    "lab/REPORT.md": [
        "Murmur was {phrases[low]:.0f} to {phrases[high]:.0f} times as fast",
        "On whole files it was {test_clean_joined_quickest[ratio]:.1f} to {test_clean[ratio]:.1f} "
        "times as fast",
    ],
}
NOT_CHECKED = """\
Not checked: the table of other engines in docs/benchmarks.md, which comes from section 15 of the
report; the report itself, apart from two sentences; how busy the processor was; the word counts
of the business calls, whose texts are not published; sizes of files and memory; and any other
number in a sentence that is not listed in SENTENCES."""
A_TIME = r"((?:\d+(?:\.\d+)?(?:-| / | to | and ))*\d+(?:\.\d+)?)(?:\u00a0| )ms\b"


def times_in(text):
    """Every number of ms, also the first ones in "4 to 5 ms" and "211.4 / 4.7 ms"."""
    return {
        n for t in re.findall(A_TIME, text) for n in re.findall(r"\d+(?:\.\d+)?", t)
    }


def main():
    tables, v = everything()
    bad = []
    counted = times_in("\n".join(tables.values()))
    block = r"([ \t]*<!-- counted: ([\w-]+) -->)\n(.*?)([ \t]*<!-- end -->)"
    for page in dict.fromkeys([*TABLES, *SENTENCES]):
        path = ROOT / page
        old = path.read_text(encoding="utf-8")
        there = [name for _, name, _, _ in re.findall(block, old, flags=re.S)]
        if sorted(there) != sorted(TABLES.get(page, [])):
            bad.append(f"{page}: has the tables {there}, not {TABLES.get(page, [])}")
            continue

        def fill(found):
            return f"{found[1]}\n{tables[found[2]]}\n{found[4]}"

        new = re.sub(block, fill, old, flags=re.S)
        if new != old and "--write" in sys.argv:
            path.write_text(new, encoding="utf-8", newline="\n")
        elif new != old:
            bad.append(f"{page}: a table does not match the raw files")
        if page == SITE:
            bad += website(new, "--write" in sys.argv)
        plain = " ".join(
            re.sub(r"<!--.*?-->|</?[a-z][^>]*>|\*\*", "", new, flags=re.S).split()
        )
        wanted = [s.format(**v) for s in SENTENCES.get(page, [])]
        bad += [f'{page}: does not contain "{s}"' for s in wanted if s not in plain]
        if page not in TABLES:
            continue
        for s in wanted:
            plain = plain.replace(s, "")
        for ms in sorted(times_in(plain) - counted - set(NOT_COUNTED.get(page, {}))):
            bad.append(f"{page}: {ms} ms is not in the raw files")
    if bad:
        sys.exit("\n".join(bad))
    print(
        f"{sum(map(len, TABLES.values()))} tables and {sum(map(len, SENTENCES.values()))} "
        f"sentences match the raw files, and the search list matches the pages.\n{NOT_CHECKED}"
    )


# Times in ms that do not come from these files, and what they are.
SECTION_15 = "section 15 of the report"
NOT_COUNTED = {
    "docs/index.html": {
        "32": "an example of the output of doctor",
        **dict.fromkeys(["0", "500"], "the scale of the bars"),
    },
    "docs/evidence.md": {"5": "how long a connection of the control was open"},
    "docs/benchmarks.md": {
        "320": "the pause, section 17 of the report",
        "300": "a setting of the voice detector",
        "200": "a setting of the voice detector",
        **dict.fromkeys("214 227 217 232 64 69 75 92 238 356".split(), SECTION_15),
    },
}


if __name__ == "__main__":
    main()
