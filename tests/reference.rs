//! Agreement with the reference implementation by BLAKE3's authors.

#[allow(dead_code, missing_docs, unreachable_pub, clippy::all, clippy::pedantic)]
#[path = "blake3/reference_impl.rs"]
#[rustfmt::skip]
mod reference;

use rblake3::{Hasher, derive_key, hash, keyed_hash};

/// A part: 64 chunks, whose values the crate joins into one. It could go wrong where input is
/// cut into such parts, and where a part is cut into groups of 8 and 4 chunks.
const PART: usize = 64 * 1024;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.next() >> 33).expect("31 bits") % limit
    }

    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next().to_le_bytes()[7]).collect()
    }
}

/// The hash of each kind by the reference, at the length `len`.
fn by_reference(key: &[u8; 32], context: &str, input: &[u8], len: usize) -> [Vec<u8>; 3] {
    [
        reference::Hasher::new(),
        reference::Hasher::new_keyed(key),
        reference::Hasher::new_derive_key(context),
    ]
    .map(|mut hasher| {
        hasher.update(input);
        let mut output = vec![0; len];
        hasher.finalize(&mut output);
        output
    })
}

/// Checks one input, given all at once and in pieces.
fn check(random: &mut Random, len: usize) {
    let input = random.bytes(len);
    let key: [u8; 32] = random.bytes(32).try_into().expect("32 bytes");
    let context = format!("a context {}", random.below(1000));
    let long = 32 + random.below(200);
    let wanted = by_reference(&key, &context, &input, long);

    let at_once = [
        hash(&input),
        keyed_hash(&key, &input),
        derive_key(&context, &input),
    ];
    let hashers = [
        Hasher::new(),
        Hasher::new_keyed(&key),
        Hasher::new_derive_key(&context),
    ];
    for ((mut hasher, at_once), wanted) in hashers.into_iter().zip(at_once).zip(wanted) {
        assert_eq!(at_once, wanted[..32], "{len} bytes at once");
        // First something else, which is then forgotten.
        if random.below(4) == 0 {
            hasher.update(&input[..random.below(len + 1)]).reset();
        }
        // In pieces of made-up sizes, from single bytes to more than a part.
        let mut rest = &input[..];
        while !rest.is_empty() {
            let most = [1, 64, 1024, 8 * 1024, PART, 3 * PART][random.below(6)];
            let (now, later) = rest.split_at((1 + random.below(most)).min(rest.len()));
            hasher.update(now);
            rest = later;
            // A hash taken on the way changes nothing.
            if random.below(8) == 0 {
                let _ = hasher.finalize();
            }
        }
        let mut output = vec![0; long];
        hasher.finalize_into(&mut output);
        assert_eq!(output, wanted, "{len} bytes in pieces");
    }
}

/// Proves that all three kinds of hash, at lengths from 32 to 231 bytes, are what the reference
/// gives. The input is given at once and in pieces, also after a hasher was used for something
/// else. Its lengths are:
///
/// - Every length up to a chunk
/// - Lengths next to every multiple of a chunk up to 70, which is every way a part is cut into
///   groups
/// - Made-up lengths up to 200 chunks
/// - Lengths next to every multiple of a part up to 5
///
/// It doesn't prove anything about input longer than that, where only the height of the tree
/// differs.
#[test]
fn holds_for_lengths_around_every_boundary() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for len in (0..=1100).chain((1100..=3 * 1024).step_by(13)) {
        check(&mut random, len);
    }
    for chunks in 4..=70 {
        for len in [
            chunks * 1024 - 1,
            chunks * 1024,
            chunks * 1024 + 1,
            chunks * 1024 + 65,
        ] {
            check(&mut random, len);
        }
    }
    for _ in 0..300 {
        let len = random.below(200 * 1024);
        check(&mut random, len);
    }
    for parts in 2..=5 {
        for len in [
            parts * PART - 1,
            parts * PART,
            parts * PART + 1,
            parts * PART + 9 * 1024,
        ] {
            check(&mut random, len);
        }
    }
}

/// Proves that a hash of any length from none to 200 bytes is what the reference gives. It does
/// so for three inputs: one of a block, one of some chunks, and one of more than a part.
#[test]
fn holds_for_every_length_of_hash() {
    let mut random = Random(11);
    for len in [64, 5000, PART + 3000] {
        let input = random.bytes(len);
        let key: [u8; 32] = random.bytes(32).try_into().expect("32 bytes");
        for long in 0..=200 {
            let wanted = by_reference(&key, "a context", &input, long);
            let hashers = [
                Hasher::new(),
                Hasher::new_keyed(&key),
                Hasher::new_derive_key("a context"),
            ];
            for (mut hasher, wanted) in hashers.into_iter().zip(wanted) {
                let mut output = vec![0; long];
                hasher.update(&input).finalize_into(&mut output);
                assert_eq!(output, wanted, "{long} bytes of the hash of {len}");
            }
        }
    }
}

/// Proves that hashing goes on correctly after a hash was taken, at places where everything
/// given so far was a whole number of parts.
#[test]
fn a_hash_can_be_taken_on_the_way() {
    let mut random = Random(7);
    let input = random.bytes(5 * PART);
    let mut hasher = Hasher::new();
    for (at, piece) in input.chunks(PART).enumerate() {
        hasher.update(piece);
        assert_eq!(hasher.finalize(), hash(&input[..(at + 1) * PART]));
    }
}
