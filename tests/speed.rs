//! Whether large input is still hashed with vector instructions.
//!
//! Nothing in the code asks for them: the compiler makes them of plain loops, and a different
//! compiler can do otherwise. The hashes would stay right and only get slower, so no other test
//! would notice.

use std::hint::black_box;
use std::time::Instant;

use rblake3::hash;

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
/// this compiler only. Without optimization there is nothing to prove.
#[test]
fn many_chunks_are_hashed_side_by_side() {
    if cfg!(debug_assertions) {
        return;
    }
    let input = vec![0x5a; 1024 * 1024];
    // One chunk, which nothing can be put beside.
    let (alone, together) = (fastest(&input[..1024], 1024), fastest(&input, 1));
    assert!(
        together < alone * 2.0 / 3.0,
        "side by side took {:.2} of the time",
        together / alone
    );
}
