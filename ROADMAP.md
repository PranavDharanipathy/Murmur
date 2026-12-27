# Where Murmur could go

These are directions and not promises, and there are no dates. What happens first depends on who
helps. Each one is explained in [docs/porting.md](docs/porting.md) or in an issue.

## Now

Works on Windows 11 with an NVIDIA card, in English, tested on one computer.

1. **Know more cards.** Reports from RTX 30, 40 and 50 cards, desktops and laptops, and block shapes
   that suit them. You can help in ten minutes with the hardware form under
   [New issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).
2. **Make the first steps easy**: clearer messages, fewer surprises, better pages.

## Next

3. **Linux with an NVIDIA card.** Everything compiles there, and the code that loads the driver is
   written, but no card has seen it. Then the microphone, setup and a download.
4. **Dictating into other programs**, not only in the console window. Not begun; how it should feel
   needs talk first.
5. **Older NVIDIA cards** (RTX 20 and before), which lack an instruction that the kernels use.

## Later, and bigger

6. **AMD, Intel and Apple.** A second graphics layer with its own kernels. We look for people who
   have such a card and like this kind of work.
7. **No graphics card at all.** Much slower for sure; how slow, nobody has measured.
8. **More languages.** The model that Murmur's comes from was made for 14 languages. But the engine
   asks it for English, and Murmur's further training, names, numbers and tests are for English
   only. How well it does in others has not been tested.

## Not planned

- Sending sound to a server. Murmur stays on your computer.
- Speed that costs accuracy, or numbers that only hold for chosen recordings.

Something missing? [Tell us your idea](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).
