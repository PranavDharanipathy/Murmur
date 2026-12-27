# Security

**Please tell us about a security problem in private**, not in a public issue: use
[Report a vulnerability](https://github.com/PranavDharanipathy/Murmur/security/advisories/new) on
the Security page of this repository. Only you and the maintainer can read it.

Helpful: what somebody could do with it, how to see it, and the version (`murmur --version`).
Please leave out private recordings.

You get an answer as soon as the maintainer can, usually within a week. Murmur is made by one
person in free time, so this is a goal and not a promise. When there is a fix, it is published with
your name if you like that.

**Which versions get fixes:** only the newest release.

## What counts

For example:

- a sound file, a names file or a damaged model file that makes Murmur run foreign code
- a way to make `murmur setup` accept other files than the ones whose checksums it knows
- anything that sends sound or text away, or opens the microphone without the person asking for it
- a way to change what a release or a pull request's checks run

Wrong or made-up words in a text are bugs. They belong in an
[issue](https://github.com/PranavDharanipathy/Murmur/issues/new/choose).

## Checking a download

Releases are not signed with a Windows certificate. Each one has checksums, and GitHub's proof of
where it was built:

    Get-FileHash murmur-VERSION-x86_64-pc-windows-msvc.zip
    gh attestation verify murmur-VERSION-x86_64-pc-windows-msvc.zip --repo PranavDharanipathy/Murmur

The first must be the number in `SHA256SUMS.txt`. The second needs
[GitHub's program](https://cli.github.com) and says that the file was built from this repository.
