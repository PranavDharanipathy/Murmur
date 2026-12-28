# Roadmap

These are ideas, not promises, and there are no dates. What happens first depends on who wants to help.
[docs/porting.md](docs/porting.md) has the details for other systems and graphics cards.

## Now

Murmur works on Windows 11 with an NVIDIA card, in English. It has been tested on one computer.

1. **Test more cards.** Murmur needs reports from RTX 30, 40 and 50 cards, in desktops and laptops, and kernel
   settings that suit them. The hardware form under [New
   issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose) should take about ten minutes.
2. **Make the first steps easier**, with clearer messages and better documentation.

## Next

3. **Linux with an NVIDIA card.** The code that loads the driver is written, and CI compiles
   everything on Linux, but it has never run on a card. After that come the microphone, setup and a download.
4. **Dictating into other programs.** This has not been started. How it should work needs discussion first.
5. **Older NVIDIA cards** (RTX 20 and earlier), which lack an instruction that the kernels use.

## Later

6. **AMD, Intel and Apple graphics.** This needs a second graphics layer with its own kernels, and people who
   have such a card and enjoy this kind of work.
7. **Running without a graphics card.** It would be much slower. Nobody has measured how much.
8. **More languages.** The model that Murmur is based on supports 14 languages, but the engine asks it for
   English, and Murmur's further training, name matching, number rules and tests are all English. Other
   languages have not been tested.

## Not planned

- Sending audio to a server.
- Speed at the cost of accuracy.

If something is missing here, please [suggest
it](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).
