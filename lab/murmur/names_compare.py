"""The names methods on the same engine, phrases and session. Use the openai environment.

usage: names_compare.py OUT.jsonl SET[+N] ...      (+200 adds 200 names nobody says)
Methods: none | sound (sound_names.SoundNames) | step (names_step.NamesStep, text only)
    | fit (SoundNames, then the model scores looser matches against the sound)
Each phrase goes through all methods in turn, and the order rotates, so a busy laptop hurts
all alike. Times include the engine. The printed changes contain words from the recordings:
keep the output of unscripted speech out of the repository.
"""
import json
import pickle
import sys
import time

import jiwer
import names
import numpy as np

from murmur_nano import MurmurNano
from names_step import NamesStep, sound, whole_words
from sound_names import Lookalikes, SoundNames
from whisper.normalizers import EnglishTextNormalizer
from whisper.tokenizer import get_tokenizer

# Public given names and surnames, to make a list long. Those spoken in a set are left out.
EXTRA = """Abernathy Achebe Adebayo Adelaide Agnieszka Ahmed Aisling Akira Alasdair Alejandro
Alvarez Amara Anand Anders Andromeda Anneliese Antonov Aparicio Araminta Arjun Armitage
Astrid Atkinson Aurelio Aziz Bannerman Barnaby Bartholomew Baskerville Beatriz Bengtsson
Benoit Bertrand Bhattacharya Bianchi Blanchard Bogdan Bonaventure Branagh Brigitte Bronwyn
Caitlin Calloway Camilla Caoimhe Cardenas Carmichael Castellanos Cecilia Chandra Chatterjee
Chinwe Christensen Claudette Clementine Constantin Cordelia Cormac Cresswell Cunningham
Dagmar Dalgleish Damaris Delacroix Demetrius Desdemona Dietrich Dimitri Dominika Donatella
Dubois Eamonn Ebenezer Eleanora Eleftheria Emeka Engelbert Eriksson Esperanza Eugenia
Evangeline Fairweather Farrokh Fatima Federico Ferreira Fionnuala Fitzwilliam Florentina
Fujimoto Galbraith Gallagher Genevieve Gerhardt Ghislaine Gianluca Gillespie Giuseppe
Gonzalez Gottfried Gowrie Greta Grimaldi Guinevere Gustavo Hadley Hakimi Hallgrimur Hamish
Harkness Hashimoto Hathaway Heathcliff Hendrika Hernandez Hidalgo Hiroshi Hollingsworth
Horatio Hortensia Ibrahim Ignacio Ilaria Imogen Ingrid Isambard Ishikawa Isolde Jacinta
Jagdish Jaroslav Jedediah Jerzy Jocasta Johannes Kaczmarek Kalinda Kamala Karolina Kasimir
Katarzyna Kavanagh Kazimierz Kenichi Khadija Kirsten Klaus Kobayashi Kovacs Krishnan
Kristoffer Kumar Lachlan Lakshmi Lancaster Leocadia Leopold Letitia Lindqvist Lorenzo
Lucinda Ludovic Lysander Macallister Magdalena Mahalia Malachi Mandela Marguerite Marisol
Mathilde Matsumoto Maximilian Mehmet Mercedes Mikhail Miroslav Montgomery Moriarty
Muhammad Nakamura Natasha Nicolette Nikolai Octavia Odhiambo Olufemi Ophelia Oswaldo""".split()
METHODS = ("none", "sound", "step", "fit")
norm = EnglishTextNormalizer()
common = whole_words(get_tokenizer(True, num_languages=100).encode)


def lists(dataset, more):
    listed, said = names.expected_names(dataset), names.pronunciations(dataset)
    used = {w for ref in REFS[dataset] for w in ref.split()} | {norm(n) for n in listed}
    extra = [n for n in dict.fromkeys(EXTRA) if norm(n) not in used][:more]
    if len(extra) < more:
        raise SystemExit(f"only {len(extra)} extra names")
    return listed + extra, said


def run(e, dataset, items, more):
    listed, said = lists(dataset, more)
    exact = SoundNames(listed, said)
    step = NamesStep({n: as_list(said.get(n)) for n in listed}, common=common)
    fit = (Lookalikes(listed, said, e._rare), exact)
    after = dict(none=lambda t: t, sound=exact, step=step, fit=lambda t: t)
    phrases = [i["audio"][a:b] for i in items for a, b in i["phrases"]]
    texts = {m: [] for m in METHODS}
    took = {m: np.zeros((REPEATS, len(phrases))) for m in METHODS}
    for r in range(REPEATS):
        fit[0].done.clear()  # in real use a phrase is new, so no answers are remembered
        sound.cache_clear()
        for k, x in enumerate(phrases):
            for j in range(len(METHODS)):
                m = METHODS[(j + k + r) % len(METHODS)]
                e.names = fit if m == "fit" else None
                t = time.perf_counter()
                text = after[m](e.clip(x))
                took[m][r, k] = 1000 * (time.perf_counter() - t)
                if r == 0:
                    texts[m].append(text)
    refs = REFS[dataset]
    for m in METHODS:
        hyps, at = [], 0
        for i in items:
            n = len(i["phrases"])
            hyps.append(norm(" ".join(texts[m][at : at + n])))
            at += n
        words = jiwer.process_words(refs, hyps)
        ms = took[m].min(0)  # other programs only ever add time
        d = dict(
            set=dataset,
            extra=more,
            listed=len(listed),
            method=m,
            wrong=words.substitutions + words.deletions + words.insertions,
            wer=round(100 * words.wer, 2),
            ms_median=round(float(np.median(ms)), 1),
            ms_p95=round(float(np.percentile(ms, 95)), 1),
            **names.score(dataset, refs, hyps, norm),
        )
        # extra names count as false names too: score() only knows the usual list
        for ref, hyp in zip(refs, hyps):
            r, h = ref.split(), hyp.split()
            for n in {norm(x) for x in listed[len(listed) - more :]} if more else ():
                d["names_false"] += max(0, h.count(n) - r.count(n))
        with open(OUT, "a", encoding="utf-8") as f:
            f.write(json.dumps(d, ensure_ascii=False) + "\n")
        print(
            f"{dataset}+{more} {m:5s} names {d['names_right']}/{d['names_total']} "
            f"false {d['names_false']} wrong words {d['wrong']} ({d['wer']}%) "
            f"typical {d['ms_median']} slowest 5% {d['ms_p95']} ms (best of {REPEATS})",
            flush=True,
        )
    for m in METHODS[1:]:
        changed = [(a, b) for a, b in zip(texts["none"], texts[m]) if a != b]
        print(f"  {m}: {len(changed)} phrases changed")
        for a, b in changed:
            a, b = a.split(), b.split()
            p = 0
            while p < min(len(a), len(b)) and a[p] == b[p]:
                p += 1
            print(
                "    ", " ".join(a[max(0, p - 2) : p + 3]), "->", " ".join(b[p : p + 2])
            )


def as_list(ways):
    return [ways] if isinstance(ways, str) else list(ways or [])


REPEATS, OUT, REFS = 2, sys.argv[1], {}
engine = MurmurNano("../models/nano", listed=["Kasplo"])
for job in sys.argv[2:]:
    name, _, extra = job.partition("+")
    with open(f"../speech/{name}.pkl", "rb") as file:
        data = pickle.load(file)
    REFS[name] = [norm(i["ref"]) for i in data]
    engine.clip(data[0]["audio"][:16000])  # warm up
    run(engine, name, data, int(extra or 0))
