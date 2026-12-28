# What the runs were made with

From the output of `check_yourself.py`, which was the same in all parts of all runs, and the versions of the
packages.

    Windows-11-10.0.26300-SP0, AMD Ryzen AI 9 HX 370 w/ Radeon 890M
    NVIDIA GeForce RTX 5070 Laptop GPU, 617.42, 8151 MiB
    murmur 0.1.0
    0f782392ded20a3cdb2b77fdd15cd2c4736d78842b03a24b29f205758e4b5ff2  murmur.exe
    9a6703e3614577dc8d3eea4bea757c056449f12c64df58310d82196285702a9d  guess.safetensors
    b47fa4e6516746121fffc3755706693ff535264b396b0be931b8225cbb03c2c8  model.safetensors
    e1d0e811976d86979b8d4320d26b52c626b45588b1d9bb39846613bdb054fee5  tokenizer.json
    e76620f83d5f5b69efd3d87e3dc180c1bd21df9fbebacfd4335e5e1efcc018da  model.bin
    faster-whisper 1.2.1 from commit 6195942, CTranslate2 4.9.4, PyAV 19.1.0
    check_yourself.py from commit 085f7b0

`murmur.exe` was built on the test laptop. The files with sentences were put together from the parts of each
run, in the order of the readers' names. Their checksums, with
LF at the end of each line:

    77ea7d2895aadb697446ce9ad81a418efd30384275e312d0bbbc153a403c45c2  dev-other-beam-1.csv
    8ddd900ab1e23b8c9c79ba5a0ab323852e0ce23c2abdde625bdb8f66d5cac206  dev-other-joined-quickest.csv
    cfede53f7bc8269d12bc05a8dd64b2c74f80b24f9ec43b36b32cd81d74eec7e2  dev-other-joined.csv
    c32ff25afffef211837b1c19772ecf2533054e7f861648f39a596df6e06fd53f  dev-other.csv
    0c1319fdb8c4903bf098a466fa964f87bae072c26082d72ae8103f8856d7989c  test-clean-joined-quickest.csv
    c886f197e7f3089417917d513bf63893b486f78690592537ee30e0ecf443bbe1  test-clean-joined.csv
    8c6b7a7a467f3243a20a1699158e4f91ce60519631277ab4584beadf86dde8b1  test-clean.csv
