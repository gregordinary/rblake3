//! Prints how fast this machine hashes input of a few sizes, on one thread.
//!
//!     cargo run --release -p rblake3 --example speed

use std::hint::black_box;
use std::time::Instant;

/// The time one hash takes, in seconds: the median of many.
fn time(input: &[u8]) -> f64 {
    let repeat = ((1 << 20) / input.len().max(1 << 10)).max(1);
    let mut times: Vec<f64> = (0..200)
        .map(|_| {
            let start = Instant::now();
            for _ in 0..repeat {
                black_box(rblake3::hash(black_box(input)));
            }
            start.elapsed().as_secs_f64() / f64::from(u32::try_from(repeat).unwrap_or(u32::MAX))
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn main() {
    let input = vec![0x5a; 16 << 20];
    for (name, len) in [
        ("64 bytes", 64),
        ("4 KiB", 4 << 10),
        ("16 KiB", 16 << 10),
        ("1 MiB", 1 << 20),
        ("16 MiB", 16 << 20),
    ] {
        let seconds = time(&input[..len]);
        let mib = f64::from(u32::try_from(len).unwrap_or(u32::MAX)) / f64::from(1 << 20);
        println!(
            "{name:>8}: {:>9.2} microseconds, {:>5.0} MiB/s",
            seconds * 1e6,
            mib / seconds
        );
    }
}
