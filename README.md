# rblake3

BLAKE3 in safe Rust, built from the reference implementation, with no dependencies and no build
script.

```rust
let hash = rblake3::hash(b"some bytes");

let mut hasher = rblake3::Hasher::new();
hasher.update(b"some ").update(b"bytes");
assert_eq!(hasher.finalize(), hash);
```

It does everything the [specification] defines: plain hashing, hashing with a key, deriving keys,
output of any length, and input that arrives in pieces.

## When to use it

The [`blake3`] crate by BLAKE3's authors is the fastest, and the one to use if speed comes first.
It gets there with code written for each processor, in assembly, C or Rust's intrinsics. That
means `unsafe`, and as it comes, a C compiler when it is built.

This crate is for when you want neither:

- `#![forbid(unsafe_code)]`, in about 750 lines
- no dependencies
- no build script, so nothing runs while it is built
- the same code on every target, WebAssembly included

## Where the confidence comes from

It follows the reference implementation that BLAKE3's authors publish, which is written to be
read, and changes only how much is hashed at once. Its tests hold:

- the authors' 35 test vectors, for all three kinds of hash, at 131 bytes of output
- their reference implementation, compared on lengths around every boundary, with the input given
  at once and cut into pieces of many sizes, and at every length of output up to 200 bytes

It has not been audited.

## Speed

On one thread of a desktop processor of 2021 (AMD Zen 3), with Rust 1.100, in December 2026:

| | 1 MiB | 16 KiB | 4 KiB | 64 bytes |
|---|---:|---:|---:|---:|
| `rblake3`, built for any x86-64 | 2,400 MiB/s | 6.6 us | 1.7 us | 0.07 us |
| `rblake3`, built with `-C target-cpu=x86-64-v3` | 4,700 MiB/s | 3.9 us | 1.6 us | 0.07 us |
| The reference implementation | 620 MiB/s | 24 us | 6.2 us | 0.12 us |
| `blake3` 1.8.9 with its `pure` feature | 5,300 MiB/s | 3.1 us | 1.4 us | 0.06 us |
| SHA-256 from `sha2` 0.11.3, with the processor's SHA instructions | 2,300 MiB/s | 6.7 us | 1.7 us | 0.05 us |

`cargo run --release --example speed` prints the first row for your machine.

Input of four chunks or more is hashed several chunks at a time, in plain loops that the compiler
turns into vector instructions: four at a time, or eight if the program is built with AVX2.

Three things follow from leaving that to the compiler:

- *Newer instructions need a build for them.* Nothing here asks which processor it runs on, since
  that takes `unsafe`. AVX2 is used if the program is built with `-C target-cpu=x86-64-v3` or
  `native`, and not otherwise.
- *A compiler may decide differently.* Small changes to how the loops are written halved the
  speed more than once. The hashes stay right whatever it does. `tests/speed.rs` fails if many
  chunks stop being faster than one, so that a slower build is noticed.
- *The two builds take different paths,* so the tests are worth running in both:
  `RUSTFLAGS="-C target-cpu=x86-64-v3" cargo test --release`.

A `Hasher` hashes pieces of 4 KiB or more where they are, and copies only an end that isn't a
whole chunk. Smaller pieces are gathered, up to 16 KiB. In pieces of 8 KiB it reached 2,250 MiB/s,
and 4,000 with AVX2.

## What it doesn't do

- Check a part of a file against the file's hash, which BLAKE3's tree allows.
- Use more than one thread.
- Clear a key from memory, or compare keyed hashes in constant time.

## Credits and license

BLAKE3 and its reference implementation are by Jack O'Connor, Jean-Philippe Aumasson, Samuel Neves
and Zooko Wilcox-O'Hearn. The copy of the reference implementation and the test vectors in
`tests/blake3` are theirs, released under CC0 1.0 or the Apache License 2.0.

This crate is licensed under either of the Apache License, Version 2.0 or the MIT license, at your
option.

[specification]: https://github.com/BLAKE3-team/BLAKE3-specs/blob/master/blake3.pdf
[`blake3`]: https://crates.io/crates/blake3
