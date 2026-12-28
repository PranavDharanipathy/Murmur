# Security

Please report security problems privately, not in a public issue. Use [Report a
vulnerability](https://github.com/PranavDharanipathy/Murmur/security/advisories/new) on the Security page of
this repository. Only you and the maintainer can see the report.

Describe what an attacker could do and how to reproduce it, and include the version (`murmur --version`).
Please leave out private recordings.

I work on Murmur alone in my free time. I try to answer within a week, but I cannot promise it. When there is
a fix, I will credit you by name if you would like that.

Only the newest release gets security fixes.

## What counts as a security problem

For example:

- a sound file, names file or damaged model file that makes Murmur run someone else's code
- a way to make `murmur setup` accept files that do not match the checksums it knows
- anything that sends sound or text to another computer, or opens the microphone without being asked
- a way to tamper with a release, or with the checks that run on a pull request

Wrong or made-up words in a transcript are ordinary bugs. Please report them as an
[issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).

## Checking a download

Releases are not signed with a Windows certificate, but each one has checksums and a build attestation from
GitHub. [How to check them](docs/evidence.md#is-the-download-genuine).
