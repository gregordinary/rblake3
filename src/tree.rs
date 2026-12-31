//! Chunks, and the tree that joins them into one hash.
//!
//! The input is cut into chunks of 1024 bytes. Each is compressed block by block into a value.
//! Two values are compressed into one, and so on up a binary tree. Every left side of that tree
//! is full, and as large as it can be. The last compression of all is marked as the root, and
//! gives the bytes of the hash.
//!
//! Here the input is taken in trees of up to [`PART`] chunks. The number of chunks in each is a
//! power of two, and each starts at a multiple of that number. Such a tree is a full left side
//! of something larger. The tops of those that still wait for their right-hand neighbor are kept
//! on a stack. The top of the last one taken in is kept as it is, not compressed, since it is
//! the root if nothing follows.

use crate::compress::{
    BLOCK_LEN, CHUNK, CHUNK_END, CHUNK_START, ROOT, Value, chunks, compress, parents, value_of,
    words,
};

const BLOCK: usize = 64;

/// How many chunks, or pairs of values, are compressed side by side. It is as many as fit the
/// registers of the processor that the program is built for: 8 with AVX2, and 4 otherwise. In a
/// program built without AVX2, 8 at a time were an eighth slower than 4.
#[cfg(target_feature = "avx2")]
const WIDE: usize = 8;
#[cfg(not(target_feature = "avx2"))]
const WIDE: usize = 4;

/// What is compressed side by side when fewer than [`WIDE`] are left.
const NARROW: usize = 4;

/// How many chunks a part has. Enough that most of its pairs can be joined side by side.
const PART: usize = 64;

/// The length of a part in bytes.
pub(crate) const PART_LEN: usize = PART * CHUNK;

/// As many chunks as 2^64 bytes have take a stack of this height: one place for each bit of
/// their number.
const HEIGHT: usize = 64 - CHUNK.trailing_zeros() as usize;

/// A compression that hasn't been done yet, because it is done differently if it turns out to
/// be the root.
#[derive(Clone, Copy)]
pub(crate) struct Output {
    value: Value,
    block: [u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
}

impl Output {
    /// Its value, for one that isn't the root.
    fn value(&self) -> Value {
        value_of(compress(
            &self.value,
            &self.block,
            self.counter,
            self.block_len,
            self.flags,
        ))
    }

    /// The bytes of the hash, for the root. They go on for as long as `output` is.
    pub(crate) fn root(&self, output: &mut [u8]) {
        for (counter, bytes) in (0..).zip(output.chunks_mut(BLOCK)) {
            let words = compress(
                &self.value,
                &self.block,
                counter,
                self.block_len,
                self.flags | ROOT,
            );
            // Whole words first, which need no lengths looked at. A hash is rarely anything else.
            let (whole, rest) = bytes.as_chunks_mut();
            for (bytes, word) in whole.iter_mut().zip(words) {
                *bytes = word.to_le_bytes();
            }
            if let Some(word) = words.get(whole.len()) {
                rest.copy_from_slice(&word.to_le_bytes()[..rest.len()]);
            }
        }
    }
}

/// The last compression of the chunk with this number, which can be short or empty.
fn chunk(key: &Value, flags: u32, input: &[u8], number: u64) -> Output {
    debug_assert!(input.len() <= CHUNK);
    let mut value = *key;
    let mut start = CHUNK_START;
    let mut rest = input;
    while let Some((block, later)) = rest.split_first_chunk::<BLOCK>() {
        // The last block stays, even when it is full.
        if later.is_empty() {
            break;
        }
        value = value_of(compress(
            &value,
            &words(block),
            number,
            BLOCK_LEN,
            flags | start,
        ));
        start = 0;
        rest = later;
    }
    let mut last = [0; BLOCK];
    last[..rest.len()].copy_from_slice(rest);
    Output {
        value,
        block: words(&last),
        counter: number,
        // A block is 64 bytes at most.
        block_len: u8::try_from(rest.len()).map_or(BLOCK_LEN, u32::from),
        flags: flags | start | CHUNK_END,
    }
}

/// The compression that joins two values.
fn parent(key: &Value, flags: u32, left: &Value, right: &Value) -> Output {
    Output {
        value: *key,
        block: std::array::from_fn(|at| if at < 8 { left[at] } else { right[at - 8] }),
        counter: 0,
        block_len: BLOCK_LEN,
        flags: flags | crate::compress::PARENT,
    }
}

/// Writes the values of whole chunks, of which the first has the number `first`, and returns
/// how many there were. As many as can be are compressed side by side.
fn chunk_values(
    key: &Value,
    flags: u32,
    input: &[[u8; CHUNK]],
    first: u64,
    values: &mut [Value],
) -> usize {
    let mut count = 0;
    let (wide, rest) = input.as_chunks::<WIDE>();
    for group in wide {
        let group = chunks(key, flags, group, first + count as u64);
        values[count..][..WIDE].copy_from_slice(&group);
        count += WIDE;
    }
    let (narrow, rest) = rest.as_chunks::<NARROW>();
    for group in narrow {
        let group = chunks(key, flags, group, first + count as u64);
        values[count..][..NARROW].copy_from_slice(&group);
        count += NARROW;
    }
    for one in rest {
        values[count] = chunk(key, flags, one, first + count as u64).value();
        count += 1;
    }
    count
}

/// Joins each pair of the values `below` into one, and returns how many there are then. A value
/// left over at the end goes up as it is. As many pairs as can be are compressed side by side.
fn join(key: &Value, flags: u32, below: &[Value], above: &mut [Value]) -> usize {
    let mut count = 0;
    let (pairs, odd) = below.as_chunks::<2>();
    let (wide, rest) = pairs.as_chunks::<WIDE>();
    for group in wide {
        above[count..][..WIDE].copy_from_slice(&parents(key, flags, group));
        count += WIDE;
    }
    let (narrow, rest) = rest.as_chunks::<NARROW>();
    for group in narrow {
        above[count..][..NARROW].copy_from_slice(&parents(key, flags, group));
        count += NARROW;
    }
    for [left, right] in rest {
        above[count] = parent(key, flags, left, right).value();
        count += 1;
    }
    above[count..][..odd.len()].copy_from_slice(odd);
    count + odd.len()
}

/// The top of the tree over `input`, which is one part at most, and starts with the chunk that
/// has the number `first`. It isn't compressed yet, since it can be the root.
fn top(key: &Value, flags: u32, input: &[u8], first: u64) -> Output {
    debug_assert!(input.len() <= PART_LEN);
    if input.len() <= CHUNK {
        return chunk(key, flags, input, first);
    }
    top_of_many(key, flags, input, first)
}

/// As [`top`], for more than one chunk. A function of its own, so that input of one chunk
/// doesn't pay for the room this one needs.
#[inline(never)]
fn top_of_many(key: &Value, flags: u32, input: &[u8], first: u64) -> Output {
    let (mut below, mut above) = (&mut [[0; 8]; PART], &mut [[0; 8]; PART]);
    let (whole, short) = input.as_chunks::<CHUNK>();
    let mut count = chunk_values(key, flags, whole, first, below);
    if !short.is_empty() {
        below[count] = chunk(key, flags, short, first + count as u64).value();
        count += 1;
    }
    // More than one chunk, so at least two values.
    while count > 2 {
        count = join(key, flags, &below[..count], above);
        (below, above) = (above, below);
    }
    parent(key, flags, &below[0], &below[1])
}

/// The top of the tree over input that is one part at most: the root of the whole hash.
pub(crate) fn only(key: &Value, flags: u32, input: &[u8]) -> Output {
    top(key, flags, input, 0)
}

/// The left side of the tree, as far as the input has been taken in.
#[derive(Clone, Copy)]
pub(crate) struct Tree {
    key: Value,
    flags: u32,
    /// The tops of full trees that wait for their right-hand neighbor, the largest first.
    stack: [Value; HEIGHT],
    height: usize,
    /// How many chunks are in the stack.
    chunks: u64,
    /// The tree taken in last, which isn't in the stack yet. The pair is its top, and how many
    /// times its chunks were joined in pairs to get there.
    last: Option<(Output, u32)>,
}

impl Tree {
    pub(crate) fn new(key: Value, flags: u32) -> Self {
        Self {
            key,
            flags,
            stack: [[0; 8]; HEIGHT],
            height: 0,
            chunks: 0,
            last: None,
        }
    }

    /// Forgets all input.
    pub(crate) fn reset(&mut self) {
        self.height = 0;
        self.chunks = 0;
        self.last = None;
    }

    /// Puts the tree taken in last on the stack, now that it is known not to be the root. Where
    /// it completes a larger tree with those before it, they are joined.
    fn settle(&mut self) {
        let Some((top, levels)) = self.last.take() else {
            return;
        };
        let mut value = top.value();
        self.chunks += 1 << levels;
        // Each bit that is clear at the end of the count is a tree that this one completes.
        let mut trees = self.chunks >> levels;
        while trees & 1 == 0 {
            self.height -= 1;
            value = parent(&self.key, self.flags, &self.stack[self.height], &value).value();
            trees >>= 1;
        }
        self.stack[self.height] = value;
        self.height += 1;
    }

    /// Takes in whole chunks, as the largest trees that fit where the input has got to.
    pub(crate) fn take(&mut self, mut input: &[u8]) {
        debug_assert!(input.len().is_multiple_of(CHUNK));
        while !input.is_empty() {
            self.settle();
            // The largest power of two that there are chunks for, that is a part at most, and
            // that the number of chunks so far is a multiple of.
            let mut size = PART.min(1 << (input.len() / CHUNK).ilog2());
            while !self.chunks.is_multiple_of(size as u64) {
                size /= 2;
            }
            let (now, later) = input.split_at(size * CHUNK);
            let top = top(&self.key, self.flags, now, self.chunks);
            self.last = Some((top, size.trailing_zeros()));
            input = later;
        }
    }

    /// Writes the hash, given the end of the input: all that hasn't been taken in.
    pub(crate) fn finish(mut self, rest: &[u8], output: &mut [u8]) {
        let (whole, short) = rest.split_at(rest.len() / CHUNK * CHUNK);
        self.take(whole);
        // The last tree is the one taken in last, or a chunk that is short, or the only chunk of
        // input that is empty.
        let mut root = match self.last {
            Some((top, _)) if short.is_empty() => top,
            _ => {
                self.settle();
                chunk(&self.key, self.flags, short, self.chunks)
            }
        };
        // It is joined with everything that waits, the smallest first.
        for left in self.stack[..self.height].iter().rev() {
            root = parent(&self.key, self.flags, left, &root.value());
        }
        root.root(output);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compress::IV;

    /// Proves that chunks compressed side by side get the values they get alone. The numbers of
    /// some of these chunks need more than 32 bits, which no input in the other tests is long
    /// enough for. It doesn't prove that a chunk alone is right there.
    #[test]
    fn chunks_side_by_side_are_as_alone() {
        let input: Vec<u8> = (0..=250).cycle().take(8 * CHUNK).collect();
        let (whole, _) = input.as_chunks::<CHUNK>();
        for first in [
            0,
            5,
            u64::from(u32::MAX) - 2,
            1 << 32,
            (1 << 40) + 3,
            u64::MAX - 8,
        ] {
            let alone: Vec<Value> = whole
                .iter()
                .zip(first..)
                .map(|(one, number)| chunk(&IV, 0, one, number).value())
                .collect();
            let (fours, _) = whole.as_chunks::<4>();
            let (eights, _) = whole.as_chunks::<8>();
            assert_eq!(
                chunks(&IV, 0, &fours[0], first),
                alone[..4],
                "4 from {first}"
            );
            assert_eq!(
                chunks(&IV, 0, &fours[1], first + 4),
                alone[4..],
                "4 from {first} + 4"
            );
            assert_eq!(
                chunks(&IV, 0, &eights[0], first),
                alone[..],
                "8 from {first}"
            );
        }
    }
}
