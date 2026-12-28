# Bringing Murmur to other hardware and systems

This page is for people who want Murmur to run where it does not run yet. It says what the engine
asks of a graphics card, where that is in the code, what each new home needs, and which tests show
that it works.

**Where it runs today:** Windows 11, 64 bits, with an NVIDIA card. It was tested on one computer, a
laptop with an RTX 5070 (8 GB). Everything below about other systems is a plan and has not been
tried, unless it says so.

Please open an issue before you begin, so that two people do not write the same thing. Parts are
welcome: a kernel, a microphone, or only a report of what fails first.

## The parts

| part | where | bound to |
|---|---|---|
| driver and compiler | `crates/nano/src/gpu.rs` | NVIDIA's driver (CUDA) and NVRTC, loaded while running |
| kernels | `crates/nano/src/kernels.cu` | CUDA C++, and NVIDIA's matrix instructions |
| weights, memory, order of the kernels | `crates/nano/src/model.rs` | the layout and shapes of those kernels |
| layout of the weights | `crates/nano/src/weights.rs` | the same layout |
| phrases, drafts, checks, texts | `engine.rs`, `draft.rs`, `forecast.rs` | nothing, except that work is queued in the order that a card likes |
| speech detector, tokenizer | `voice.rs`, `tokenizer.rs` | nothing: they run on the processor |
| full speed for the engine's thread | `raised.rs` | Windows; does nothing elsewhere |
| microphone | `crates/live/src/mic.rs` | Windows (winmm); elsewhere `listen` says that it cannot |
| console, timers, battery, state of the card | `crates/live/src/system.rs` | Windows; harmless replacements elsewhere |
| pauses, first texts, screen | the rest of `crates/live` | nothing |
| names, numbers | `crates/words` | nothing |
| setup, sound files, folders | `crates/murmur` | Windows |

All crates compile on Linux, and CI runs the tests there that need no card. The maintainer's
`crates/check` only says there that it needs Windows.

## What the engine asks of a graphics layer

No file but `gpu.rs` calls the driver. The others use these types, and a new layer has to keep the
promises:

| what | promise |
|---|---|
| `Gpu::open` | one card, one queue. All of it stays on the thread that opened it |
| `alloc`, `upload` -> `Buffer` | memory on the card, filled with zeros or with data. It has an **address**, and kernels take addresses in the middle of a buffer (`Buffer::plus`, `Span` in `model.rs`) |
| `pinned` -> `Pinned<T>` | memory that processor and card both see, at one address, without a copy. The questions go to the card and the answers come back this way. The engine never writes while the card may read |
| `compile` -> `Module`, `kernel` -> `Kernel` | kernels from source, kept in a cache file whose name is a hash of source, options and driver |
| `launch(kernel, blocks, threads, args)` | queues `blocks` groups of `threads` threads in one dimension. Every argument takes 8 bytes: an address, a whole number or a real one. Work in the queue runs strictly in order, and each kernel sees all that the last one wrote |
| `record`, `replay` -> `Recording` | many launches started as one. The engine records once per length of phrase and replays from then on. A layer without it can launch them one by one: right, but slower |
| `mark`, `wait_for_mark` | waits for the work up to a place in the queue while later work goes on. The first check of a text is thought out while the card still works |
| `write`, `read`, `wait` | copies in order with the queue, and a wait until it is empty. Waiting must wake up at once; the CUDA layer spins |
| `profile` | times of single kernels, only for tuning. May be left out at first |

Freeing a buffer, a module or a recording first waits for the queue.

### What the kernels need

- **Matrix instructions for bfloat16.** Every product goes through `mma` in `kernels.cu`: 16 x 16
  times 16 x 8 numbers of bfloat16, added up in float32. Numbers are rounded to bfloat16 where the
  original model does that, or the text would differ.
- **Groups of 32 threads** that hold a tile of 16 x 16 numbers together, 16 bytes each. The
  layout at the top of `kernels.cu` follows the order in which NVIDIA's instruction wants them. On
  hardware with another order or group size, change `mma`, the layout and `tiled` in `weights.rs`
  together. `place`, `tiled` and `in_turns` there, and `thin` in
  `model.rs`, are the only places outside the kernels that know it.
- **Shared memory** inside a block (`__shared__`), and barriers for a block and for 32 threads.
- **Asking for memory early** (`prefetch.global.L2`). It only saves time. A layer may drop it.
- **12-bit weights** for the decoder (`ThinTile`, `whole`), unpacked while they are read.
- About 1.2 GB of the card's memory. That is what one benchmark run on the RTX 5070 showed for the
  whole card.

Block shapes (`fastest` in `model.rs`) were chosen on one card. They change the time, and through
the order of sums sometimes the last bits of a number. To choose them anew for another card, run
`cargo run --release -p nano --example engine -- MODEL_FOLDER shapes`, or `profile` to see what each
kernel takes.

## 1. Linux with an NVIDIA card

The nearest goal: the kernels stay as they are.

1. **Driver and compiler.** `gpu.rs` has a Linux part. It opens `libcuda.so.1` through `dlopen`, and
   NVIDIA's compiler (`libnvrtc-builtins.so.12.*` first, then `libnvrtc.so.12`) from the folder in
   `MURMUR_NVRTC`. **It was written from the manuals. The compiler of Rust accepts it for Linux, but
   nobody has run it on a card.** The two files are in NVIDIA's package
   [nvidia-cuda-nvrtc-cu12](https://pypi.org/project/nvidia-cuda-nvrtc-cu12/) for Linux.
2. **First test:** with the model in a folder and both variables set, run
   `cargo test -p nano --locked --test engine -- --include-ignored --show-output`. If it passes, the
   engine works, and that is most of the way. Please tell us either way.
3. **Speed.** `raised.rs` does nothing on Linux yet. Measure first whether it needs to.
   `Monitor` in `crates/live/src/system.rs` could read the card's state from `libnvidia-ml.so.1`,
   with the same functions as on Windows. Whether the card falls asleep between phrases as it does
   on the laptop under Windows (see `awake.rs`) is not known.
4. **Microphone.** `listen` in `mic.rs` gets blocks of 16-bit samples, 16 kHz, one channel, and says
   for each when its last sample arrived. `Take` and the trait `Device` do the counting and are
   tested without a microphone. Missing is a `Device` for ALSA or PipeWire, opened like the driver
   above, without a new crate. The microphone may only open after the person pressed Enter.
5. **Console.** `console_width` always says 80 there, and `prepare_console` trusts the terminal.
   Asking for the real width is a small job.
6. **The program.** `crates/murmur` needs a folder for its files (`XDG_DATA_HOME`), a way to
   download, other sound formats than WAV, and NVIDIA's package for Linux in `setup`.
7. Then a download in `release.yml`, and a line in the installation page.

## 2. Other NVIDIA cards

- **RTX 30, 40 and 50, and the workstation cards of those generations**, have the bfloat16
  instruction (compute capability 8.0 and up). The kernels are compiled for the card that is there,
  so they should run. Only the RTX 5070 Laptop was tested. A
  [hardware report](https://github.com/PranavDharanipathy/Murmur/issues/new/choose) is all we need.
- **RTX 20** has matrix instructions, but not for bfloat16. The products could run in float16 with
  scaled weights, or without those instructions. Both change numbers, so texts must be compared.
- **Older cards and GTX 16** have no matrix instructions at all. `mma` would have to be written with
  plain sums, and much of the speed would be gone.
- On all of them, the shapes in `fastest` may be the wrong ones. Two to three shapes tried on a 3060
  or a 4090 would teach us a lot.

## 3. AMD, Intel and Apple

A second layer beside `gpu.rs`, with its own kernels. The way there:

1. Choose the system: for AMD, HIP is close to the present code; Vulkan with cooperative matrices
   could serve AMD, Intel and NVIDIA together, on Windows and Linux; Apple needs Metal. Check first,
   on the real card, that bfloat16 products with float32 sums exist there and how large their tiles
   are. **We have not checked this for any card.**
2. Write one kernel, `multiply_whole`, and compare its results with the processor. Then the first
   layer of the encoder, then all 24, then the decoder. `Model::matrix` and `Model::logits` read
   results back for this.
3. When two layers exist, make the choice between them in one place: `crates/nano/src/gpu.rs` becomes
   a folder with one file for each, behind the same types. We do not do this earlier, because a
   boundary for one user is mostly guessed, and because calls through tables cost time in a loop
   where microseconds count. Choose when compiling, or once when opening.
4. Shared memory with one address for both sides is a must for the present code. If a system has only
   handles, `Arg` has to carry a handle and an offset.
5. NVIDIA's compiler may only be used with NVIDIA's cards. A build for others must not ask for it.

## 4. No graphics card

The model has 24 encoder layers with about 700 MB of weights, so a processor will be many times
slower. How many was not measured. Useful paths: a second set of kernels in Rust with the
processor's own bfloat16 or 8-bit instructions, or a smaller model for this case. `model.rs` cannot
be used as it is, because its tiles are made for a card. What stands above it (drafts, pauses,
names) can stay. A first step would be only the encoder, for one phrase, with its time.

## How to show that it works

In this order. Each one is worth a pull request or an issue of its own.

| test | shows |
|---|---|
| `cargo test --workspace --locked` | everything around the engine works on that system |
| `cargo test -p nano --test engine -- --include-ignored --show-output` | the drafts change nothing: a phrase has the text that the model writes piece by piece; limits, silence and odd lengths hold |
| `cargo test -p nano --test made_up_words -- --include-ignored --show-output` | no words for noise, no lost or turned answers |
| the texts of the same recordings on the known card and the new one | nothing is lost by other rounding. Different texts are not always wrong, but each needs a look |
| `bench run`, see [CONTRIBUTING.md](https://github.com/PranavDharanipathy/Murmur/blob/main/CONTRIBUTING.md#proving-a-change-on-a-card) | typical and slowest times, and wrong words |

Two texts that differ in a comma are fine if that is reported. Fewer right words are not, however
fast it gets.
