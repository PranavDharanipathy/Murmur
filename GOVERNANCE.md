# Who decides, and how

Murmur was created by [PranavDharanipathy](https://github.com/PranavDharanipathy), who is its
maintainer now. Everybody can propose and discuss. The maintainer decides what comes in, makes the
releases, and says why when something is declined.

- **Changes** come as pull requests. Each needs the maintainer's approval and green checks.
- **Bigger questions**, such as a new system, a new model or another way to use Murmur, are talked
  over in an issue or a discussion first. Good reasons and measurements count, not votes.
- **Speed claims** follow the rules in [CONTRIBUTING.md](CONTRIBUTING.md), also those of the
  maintainer.

## Running a stranger's change

A pull request is code, and its tests run as you. Before a maintainer builds or tests one on their own
computer:

1. Read the whole diff first, above all `.github`, `.cargo`, `rust-toolchain.toml`, `Cargo.toml`,
   `Cargo.lock`, `build.rs`, tests, scripts, `AGENTS.md` and `skills`.
2. Run it in a Windows account of its own, without sign-ins and private files.
3. Let no software agent work in a checkout that nobody has read.

## Becoming a maintainer

There is no fixed number of contributions. Somebody who has

- made several good changes, or looked after one part for a while (say, Linux or AMD cards),
- helped others kindly and reviewed with care, and
- kept to the rules for measurements and private data

can be invited, or ask. A new maintainer gets one part first and is then named in
`.github/CODEOWNERS` for it. Two-factor sign-in on GitHub is needed. Maintainers can step back at
any time, with thanks. After a year without a sign of life the rights end, and come back on request.

If maintainers do not agree, they talk; if that does not help, the project's creator decides. This
page changes by pull request like everything else.
