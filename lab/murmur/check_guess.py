"""Step 0 of the checked draft: is a checked guess the same text, and what does a step cost?

usage (openai environment): check_guess.py ACFT.pt SET.pkl COUNT
The guess is made worse on purpose: words are dropped, changed and added.
"""
import pickle
import random
import sys
import time

import numpy as np
import torch

from draft import RATE
from joining import key
from murmur_checked import Checked

model, path, count = sys.argv[1], sys.argv[2], int(sys.argv[3])
e = Checked(model, device="cuda", dtype=torch.float16, margin_s=1.0, fill=False)
with open(path, "rb") as f:
    items = pickle.load(f)
clips = [i["audio"][a:b] for i in items for a, b in i["phrases"]]
random.Random(0).shuffle(clips)
rng, same, exact, steps_plain, steps_guess = random.Random(1), 0, 0, [], []


def words(tokens):
    """Words without case or punctuation, so a final full stop does not count."""
    return [w for w in map(key, e.tok.decode(tokens).split()) if w]


def ms(f, n=9):
    times = []
    for _ in range(n):
        torch.cuda.synchronize()
        t = time.perf_counter()
        f()
        torch.cuda.synchronize()
        times.append(1e3 * (time.perf_counter() - t))
    return float(np.median(times[2:]))


for x in clips[:3]:
    e.write(*e.hear(x), 60)
for x in clips[:count]:
    memory, cap = e.hear(x), int(16 + 8 * len(x) / RATE)
    plain, _ = e.write(*memory, cap)
    steps_plain.append(e.steps)
    guess = list(plain)
    for _ in range(max(1, len(guess) // 8)):
        k = rng.randrange(len(guess)) if guess else 0
        kind = rng.choice(["drop", "change", "add"])
        if kind == "drop" and guess:
            guess.pop(k)
        elif kind == "change" and guess:
            guess[k] = rng.randrange(1000, 40000)
        else:
            guess.insert(k, rng.randrange(1000, 40000))
    checked, _ = e.write(*memory, cap, guess)
    steps_guess.append(e.steps)
    exact += checked == plain
    if words(checked) == words(plain):
        same += 1
    else:
        print("differs:", e.tok.decode(plain), "|", e.tok.decode(checked))
print(f"same words on {same} of {count} phrases with a damaged guess, {exact} exactly")
print(
    f"decoder steps: {np.mean(steps_plain):.1f} without, {np.mean(steps_guess):.1f} with"
)
for seconds in (1, 2, 4, 7):
    x = max(clips, key=len)[: seconds * RATE]
    print(f"encoder, {seconds} s of sound: {ms(lambda: e.hear(x)):.1f} ms")
x = max(clips, key=len)[: 7 * RATE]
memory = e.hear(x)
full, _ = e.write(*memory, 72)
total = ms(lambda: e.write(*memory, 72))
print(f"no guess: {total:.1f} ms for {e.steps} steps = {total / e.steps:.2f} ms each")
for words in (1, 8, 24):
    guess = full[:words]
    one = ms(lambda: e.write(*memory, len(guess), guess))
    print(f"one step checking {len(guess)} tokens: {one:.1f} ms ({e.steps} steps)")
print(f"graphics memory at peak: {torch.cuda.max_memory_reserved() / 2**20:.0f} MB")
