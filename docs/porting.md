# Porting Murmur

This guide is for anyone who wants to bring Murmur to another operating system or graphics card. That would be
very welcome, whether as a contribution or in a fork. It describes what the engine needs from a graphics card,
where that is in the code, what is missing for each platform, and which tests show that a port works.

Today Murmur runs on 64-bit Windows 11 with an NVIDIA card. It has been tested on one computer, a laptop with
an RTX 5070 (8 GB). Unless this page says otherwise, everything about other platforms is a plan that nobody
has tried.

Please open an issue before you start, so that two people do not write the same thing. You do not have to do a
whole port: a single kernel, a microphone driver, or a report of what fails first is already useful.

## The parts

| part | where | depends on |
|---|---|---|
| driver and compiler | `crates/nano/src/gpu.rs` | NVIDIA's driver (CUDA) and NVRTC, loaded at run time |
| kernels | `crates/nano/src/kernels.cu` | CUDA C++, and NVIDIA's matrix instructions |
| weights, memory, order in which kernels run | `crates/nano/src/model.rs` | the layout and shapes of those kernels |
| layout of the weights | `crates/nano/src/weights.rs` | the same layout |
| phrases, drafts, checks, texts | `engine.rs`, `draft.rs`, `forecast.rs` | nothing, except that work is queued in an order that suits a graphics card |
| speech detector, tokenizer | `voice.rs`, `tokenizer.rs` | nothing: they run on the processor |
| full speed for the engine's thread | `raised.rs` | Windows. Does nothing elsewhere |
| microphone | `crates/live/src/mic.rs` | Windows (winmm). Elsewhere `listen` returns an error |
| console, timers, battery, state of the card | `crates/live/src/system.rs` | Windows. Simple stand-ins elsewhere |
| pauses, first texts, screen | the rest of `crates/live` | nothing |
| names, numbers | `crates/words` | nothing |
| setup, sound files, folders | `crates/murmur` | Windows |

All crates are meant to compile on Linux, and CI runs the tests that do not need a card there. `crates/check`,
a tool for the maintainer, compiles there too but only works on Windows.

## What the engine needs from a graphics layer

Only `gpu.rs` calls the driver. The rest of the engine uses the types below, and a new layer has to provide
the same guarantees:

| what | guarantee |
|---|---|
| `Gpu::open` | one card and one queue, used only from the thread that opened it |
| `alloc`, `upload` -> `Buffer` | memory on the card, filled with zeros or with data. It has an **address**, and kernels take addresses in the middle of a buffer (`Buffer::plus`, `Span` in `model.rs`) |
| `pinned` -> `Pinned<T>` | memory that the processor and the card share, at one address, without copying. Inputs go to the card and results come back this way. The engine never writes to it while the card may be reading |
| `compile` -> `Module`, `kernel` -> `Kernel` | kernels from source, kept in a cache file whose name is a hash of source, options and driver |
| `launch(kernel, blocks, threads, args)` | queues `blocks` groups of `threads` threads in one dimension. Every argument takes 8 bytes: an address, an integer or a float. Work in the queue runs strictly in order, and each kernel sees everything that the previous one wrote |
| `record`, `replay` -> `Recording` | starts many launches at once. The engine records once for each phrase length and replays from then on. A layer without this can launch them one by one, which is correct but slower |
| `mark`, `wait_for_mark` | waits for the work up to a point in the queue while later work continues. The engine prepares the first check of a text while the card is still working |
| `write`, `read`, `wait` | copies in queue order, and a wait until the queue is empty. The wait must return immediately when the work is done, so the CUDA layer spins |
| `profile` | times single kernels, for tuning. You can leave it out at first |

Freeing a buffer, a module or a recording first waits for the queue.

### What the kernels need

- **Matrix instructions for bfloat16.** Every product goes through `mma` in `kernels.cu`: a 16 x 16 matrix
  times a 16 x 8 matrix in bfloat16, accumulated in float32. Values are rounded to bfloat16 where the original
  model does so. Otherwise the text would differ.
- **Groups of 32 threads** that together hold a tile of 16 x 16 numbers, 16 bytes per thread. The layout
  described at the top of `kernels.cu` is the order that NVIDIA's instruction expects. For hardware with
  another order or group size, change `mma`, the layout and `tiled` in `weights.rs` together. `place`, `tiled`
  and `in_turns` there, and `thin` in `model.rs`, are the only places outside the kernels that depend on it.
- **Shared memory** inside a block (`__shared__`), and barriers for a block and for 32 threads.
- **Memory prefetching** (`prefetch.global.L2`). It only saves time, so a layer can leave it out.
- **12-bit weights** for the decoder (`ThinTile`, `whole`), unpacked as they are read.
- **About 1.2 GB of graphics memory**, as measured for the whole card in one benchmark run on the RTX 5070.

The block shapes (`fastest` in `model.rs`) were chosen on one card. They affect the speed, and sometimes the
last bits of a number, because the order of additions changes. To choose them again for another card, run
`cargo run --release -p nano --example engine -- MODEL_FOLDER shapes`. With `profile` instead of `shapes` it
shows how long each kernel takes.

## 1. Linux with an NVIDIA card

This is the easiest port, because the kernels stay as they are.

1. **Driver and compiler.** `gpu.rs` has a Linux part. It opens `libcuda.so.1` through `dlopen`, and NVIDIA's
   compiler (`libnvrtc-builtins.so.12.*` first, then `libnvrtc.so.12`) from the folder in `MURMUR_NVRTC`. **It
   was written from the documentation. CI compiles it on Linux, but nobody has run it on a card.** The two files
   are in NVIDIA's package [nvidia-cuda-nvrtc-cu12](https://pypi.org/project/nvidia-cuda-nvrtc-cu12/) for
   Linux.
2. **First test:** with the model in a folder and both variables set, run
   `cargo test -p nano --locked --test engine -- --include-ignored --show-output`. If it passes, the engine
   works, and most of the port is done. Please report the result either way.
3. **Speed.** `raised.rs` does nothing on Linux yet. Measure first whether it is needed. `Monitor` in
   `crates/live/src/system.rs` could read the card's state from `libnvidia-ml.so.1`, with the same functions
   as on Windows. On the test laptop under Windows, the card goes to sleep between phrases (see `awake.rs`).
   Whether that also happens on Linux is not known.
4. **Microphone.** `listen` in `mic.rs` receives blocks of 16-bit samples, 16 kHz, mono, and reports when the
   last sample of each block arrived. `Take` and the trait `Device` do the counting and are tested without a
   microphone. What is missing is a `Device` for ALSA or PipeWire, loaded like the driver above, without a new
   crate. The microphone must only open after the user presses Enter.
5. **Console.** On Linux `console_width` always returns 80, and `prepare_console` makes no checks. Reading the
   real width is a small task.
6. **The program.** `crates/murmur` needs a folder for its files (`XDG_DATA_HOME`), a way to download, support
   for sound formats other than WAV, and NVIDIA's package for Linux in `setup`.
7. **The release.** Add a download to `release.yml` and instructions to the installation page.

## 2. Other NVIDIA cards

- **RTX 30, 40 and 50, and the workstation cards of those generations**, have the bfloat16 instruction
  (compute capability 8.0 and up). The kernels are compiled for the card in the computer, so they should run,
  but only the RTX 5070 Laptop has been tested. The most useful contribution is a [hardware
  report](https://github.com/PranavDharanipathy/Murmur/issues/new?template=3-hardware.yml).
- **RTX 20** has matrix instructions, but not for bfloat16. The products could run in float16 with scaled
  weights, or without those instructions. Both change the numbers slightly, so the resulting texts must be
  compared.
- **Older cards and GTX 16** have no matrix instructions at all. `mma` would have to be written with ordinary
  arithmetic, and Murmur would lose much of its speed.
- On any other card, different block shapes in `fastest` may be faster. Trying two or three of them on a 3060
  or a 4090 would already help.

## 3. AMD, Intel and Apple

This needs a second layer next to `gpu.rs`, with its own kernels. A possible order:

1. Choose the API. For AMD, HIP is close to the current code. Vulkan with cooperative matrices could cover
   AMD, Intel and NVIDIA together, on Windows and Linux. Apple needs Metal. First check on a real card that it
   supports bfloat16 products with float32 accumulation, and how large the tiles are. **This has not been
   checked for any card.**
2. Write one kernel, `multiply_whole`, and compare its results with a calculation on the processor. Continue
   with the first layer of the encoder, then all 24, then the decoder. `Model::matrix` and `Model::logits`
   read results back for this.
3. When there are two layers, turn `crates/nano/src/gpu.rs` into a folder with one file for each, behind the
   same types. It is not split yet, because an abstraction with a single user is mostly guesswork. Choose the
   layer at compile time, or once when opening the card: dynamic dispatch costs time in a loop where
   microseconds count.
4. The current code needs shared memory with the same address for the processor and the card. If an API only
   offers handles, `Arg` has to carry a handle and an offset.
5. NVIDIA's compiler may only be used with NVIDIA's cards. A build for others must not ask for it.

## 4. No graphics card

The model has 24 encoder layers with about 700 MB of weights, so a processor will be many times slower. How
much slower has not been measured. Two options are a second set of kernels in Rust that use the processor's
bfloat16 or 8-bit instructions, or a smaller model. `model.rs` cannot be reused as it is, because its tiles
are designed for a graphics card, but everything above it (drafts, pauses, names) can stay. A good first step
is to run only the encoder on one phrase and measure the time.

## How to show that it works

Run these in order. Each step is worth its own pull request or issue.

| test | shows |
|---|---|
| `cargo test --workspace --locked` | everything around the engine works on the new system |
| `cargo test -p nano --test engine -- --include-ignored --show-output` | drafts do not change the text: a phrase gets the same text as when the model writes it token by token. Also covers limits, silence and unusual lengths |
| `cargo test -p nano --test made_up_words -- --include-ignored --show-output` | no made-up words for noise, and no lost or reversed answers |
| compare the texts of the same recordings on a supported card and the new one | different rounding does no harm. A different text is not always wrong, but look at each one |
| `bench run`, see [CONTRIBUTING.md](https://github.com/PranavDharanipathy/Murmur/blob/main/CONTRIBUTING.md#testing-the-engine-on-a-card) | median and slowest times, and word errors |

Small differences in punctuation are acceptable if you report them. More word errors are not, however fast the
port is.
