//! Whether large input is still hashed with vector instructions.
//!
//! Nothing in the code asks for them: the compiler makes them of plain loops, and a different
//! compiler can do otherwise. The hashes would stay right and only get slower, so no other test
//! would notice.
//!
//! The tests are ignored in a build without optimization, where there is nothing to prove.
//! They are also ignored on a processor other than x86-64, where the speed hasn't been measured.

use std::hint::black_box;
use std::time::Instant;

use rblake3::{Hasher, hash};

/// The fastest of several runs, in seconds.
fn fastest(input: &[u8], repeat: usize) -> f64 {
    (0..30)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..repeat {
                black_box(hash(black_box(input)));
            }
            start.elapsed().as_secs_f64()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Proves that many chunks take less than two thirds of the time that as many bytes take a
/// chunk at a time. Measured, it was under half on x86-64, and a quarter with AVX2. Many chunks
/// are faster because they are hashed side by side. The test proves it for this machine and
/// this compiler only.
#[test]
#[cfg_attr(
    any(debug_assertions, not(target_arch = "x86_64")),
    ignore = "needs an optimized build for x86-64"
)]
fn many_chunks_are_hashed_side_by_side() {
    let input = vec![0x5a; 1024 * 1024];
    // One chunk, which nothing can be put beside.
    let (alone, together) = (fastest(&input[..1024], 1024), fastest(&input, 1));
    assert!(
        together < alone * 2.0 / 3.0,
        "side by side took {:.2} of the time",
        together / alone
    );
}

/// Proves that pieces which start and end inside a chunk are hashed side by side too. Each
/// arrangement takes less than two thirds of the time that as many bytes take a chunk at a
/// time. The test proves it for this machine and this compiler only, and for the two
/// arrangements it tries.
#[test]
#[cfg_attr(
    any(debug_assertions, not(target_arch = "x86_64")),
    ignore = "needs an optimized build for x86-64"
)]
fn pieces_that_split_chunks_are_hashed_side_by_side() {
    let input = vec![0x5a; 1024 * 1024];
    let alone = fastest(&input[..1024], 1024);
    // A first piece of a few bytes, then pieces of a size a reader would use, and pieces of a
    // size that is no multiple of a chunk.
    for (head, piece) in [(1, 4096), (0, 5000)] {
        let together = (0..30)
            .map(|_| {
                let start = Instant::now();
                let mut hasher = Hasher::new();
                hasher.update(&input[..head]);
                for piece in input[head..].chunks(piece) {
                    hasher.update(black_box(piece));
                }
                black_box(hasher.finalize());
                start.elapsed().as_secs_f64()
            })
            .fold(f64::INFINITY, f64::min);
        assert!(
            together < alone * 2.0 / 3.0,
            "pieces of {piece} after {head} took {:.2} of the time",
            together / alone
        );
    }
}
