# Labels

| label | colour | for |
|---|---|---|
| `bug` | d73a4a | something does not work |
| `idea` | a2eeef | something new, or better |
| `hardware` | 5319e7 | how Murmur runs on some card or computer |
| `speed` | fbca04 | how long it takes |
| `accuracy` | d4c5f9 | wrong, missing or made-up words |
| `porting` | 0e8a16 | other systems and other cards |
| `documentation` | 0075ca | texts that explain Murmur |
| `good first issue` | 7057ff | small, explained, and needs no knowledge of the engine |
| `help wanted` | 008672 | the maintainer cannot do it alone, for example for want of the hardware |
| `needs a card` | c2e0c6 | can only be finished with an NVIDIA card |
| `needs information` | d876e3 | waits for an answer from the person who wrote it |

`gh label create` makes them, and `--force` changes those that are there already:

```
gh label create "bug" --force --color d73a4a --description "Something does not work"
gh label create "idea" --force --color a2eeef --description "Something new, or better"
gh label create "hardware" --force --color 5319e7 --description "How Murmur runs on some card or computer"
gh label create "speed" --force --color fbca04 --description "How long it takes"
gh label create "accuracy" --force --color d4c5f9 --description "Wrong, missing or made-up words"
gh label create "porting" --force --color 0e8a16 --description "Other systems and other cards"
gh label create "documentation" --force --color 0075ca --description "Texts that explain Murmur"
gh label create "good first issue" --force --color 7057ff --description "Small, explained, and needs no knowledge of the engine"
gh label create "help wanted" --force --color 008672 --description "The maintainer cannot do it alone"
gh label create "needs a card" --force --color c2e0c6 --description "Can only be finished with an NVIDIA card"
gh label create "needs information" --force --color d876e3 --description "Waits for an answer from the person who wrote it"
```
