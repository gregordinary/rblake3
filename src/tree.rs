//! Chunks, and the tree that joins them into one hash.
//!
//! The input is cut into chunks of 1024 bytes. Each is compressed block by block into a value.
//! Two values are compressed into one, and so on up a binary tree. Every left side of that tree
//! is full, and as large as it can be. The last compression of all is marked as the root, and
//! gives the bytes of the hash.
//!
//! Here the values of whole chunks wait in a row of up to [`PART`]. A full row is joined into
//! one value once more input follows. That value is the top of a full tree, and it goes on a
//! stack, where it waits for its right-hand neighbor. The row is kept until more follows,
//! since its top is the root if nothing does.

use crate::compress::{
    BLOCK_LEN, CHUNK, CHUNK_END, CHUNK_START, ROOT, Value, chunks, compress, parents, value_of,
    words,
};

const BLOCK: usize = 64;

/// How many chunks, or pairs of values, are compressed side by side. It is as many as fit the
/// registers of the processor that the program is built for: 8 with AVX2, and 4 otherwise. In a
/// program built without AVX2, 8 at a time were an eighth slower than 4.
#[cfg(target_feature = "avx2")]
pub(crate) const WIDE: usize = 8;
#[cfg(not(target_feature = "avx2"))]
pub(crate) const WIDE: usize = 4;

/// What is compressed side by side when fewer than [`WIDE`] are left.
const NARROW: usize = 4;

/// How many chunks a part has. Enough that most of its pairs can be joined side by side.
const PART: usize = 64;

/// The length of a part in bytes.
pub(crate) const PART_LEN: usize = PART * CHUNK;

/// As many parts as 2^64 bytes have take a stack of this height: one place for each bit of
/// their number.
const HEIGHT: usize = 64 - PART_LEN.trailing_zeros() as usize;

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
        let group = chunks(key, flags, group.each_ref(), first + count as u64);
        values[count..][..WIDE].copy_from_slice(&group);
        count += WIDE;
    }
    let (narrow, rest) = rest.as_chunks::<NARROW>();
    for group in narrow {
        let group = chunks(key, flags, group.each_ref(), first + count as u64);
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

/// The top of the tree over the first `count` of `values`, which are two at least. It isn't
/// compressed yet, since it can be the root. The values are overwritten.
fn top_of_values(key: &Value, flags: u32, values: &mut [Value; PART], mut count: usize) -> Output {
    debug_assert!(count >= 2);
    let (mut below, mut above) = (values, &mut [[0; 8]; PART]);
    while count > 2 {
        count = join(key, flags, &below[..count], above);
        (below, above) = (above, below);
    }
    parent(key, flags, &below[0], &below[1])
}

/// As [`top`], for more than one chunk. A function of its own, so that input of one chunk
/// doesn't pay for the room this one needs.
#[inline(never)]
fn top_of_many(key: &Value, flags: u32, input: &[u8], first: u64) -> Output {
    let values = &mut [[0; 8]; PART];
    let (whole, short) = input.as_chunks::<CHUNK>();
    let mut count = chunk_values(key, flags, whole, first, values);
    if !short.is_empty() {
        values[count] = chunk(key, flags, short, first + count as u64).value();
        count += 1;
    }
    top_of_values(key, flags, values, count)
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
    /// How many parts are in the stack.
    parts: u64,
    /// The values of the chunks after those, which aren't in the stack yet.
    waiting: [Value; PART],
    /// How many values wait.
    count: usize,
}

impl Tree {
    pub(crate) fn new(key: Value, flags: u32) -> Self {
        Self {
            key,
            flags,
            stack: [[0; 8]; HEIGHT],
            height: 0,
            parts: 0,
            waiting: [[0; 8]; PART],
            count: 0,
        }
    }

    /// Forgets all input.
    pub(crate) fn reset(&mut self) {
        self.height = 0;
        self.parts = 0;
        self.count = 0;
    }

    /// The number of the chunk that comes next.
    fn next(&self) -> u64 {
        self.parts * PART as u64 + self.count as u64
    }

    /// Makes room for a value. A full part is joined into its top, which goes on the stack,
    /// now that it is known not to be the root. If it completes a larger tree with those
    /// before it, they are joined.
    fn settle(&mut self) {
        if self.count < PART {
            return;
        }
        let mut value = top_of_values(&self.key, self.flags, &mut self.waiting, PART).value();
        self.count = 0;
        self.parts += 1;
        // Each bit that is clear at the end of the count is a tree that this one completes.
        let mut trees = self.parts;
        while trees & 1 == 0 {
            self.height -= 1;
            value = parent(&self.key, self.flags, &self.stack[self.height], &value).value();
            trees >>= 1;
        }
        self.stack[self.height] = value;
        self.height += 1;
    }

    /// Takes in whole chunks that lie one after another in memory.
    pub(crate) fn take(&mut self, mut input: &[[u8; CHUNK]]) {
        while !input.is_empty() {
            self.settle();
            let (now, later) = input.split_at(input.len().min(PART - self.count));
            let (first, values) = (self.next(), &mut self.waiting[self.count..]);
            self.count += chunk_values(&self.key, self.flags, now, first, values);
            input = later;
        }
    }

    /// Takes in whole chunks that can lie in different places in memory, and compresses them
    /// side by side.
    pub(crate) fn take_group(&mut self, group: [&[u8; CHUNK]; WIDE]) {
        for value in chunks(&self.key, self.flags, group, self.next()) {
            self.settle();
            self.waiting[self.count] = value;
            self.count += 1;
        }
    }

    /// Writes the hash, given the end of the input: all that hasn't been taken in. More input
    /// can follow, since the tree stays as it is.
    pub(crate) fn finish(&self, rest: &[u8], output: &mut [u8]) {
        if self.parts == 0 && self.count == 0 && rest.len() <= PART_LEN {
            return only(&self.key, self.flags, rest).root(output);
        }
        self.finish_many(rest, output);
    }

    /// As [`Tree::finish`], for more input than [`only`] takes. It works on a copy of the tree.
    /// A function of its own, so that a short input doesn't pay for the copy.
    #[inline(never)]
    fn finish_many(mut self, rest: &[u8], output: &mut [u8]) {
        let (whole, short) = rest.as_chunks::<CHUNK>();
        self.take(whole);
        if !short.is_empty() {
            self.settle();
            self.waiting[self.count] = chunk(&self.key, self.flags, short, self.next()).value();
            self.count += 1;
        }
        let mut root = if self.count == 1 {
            // One chunk after whole parts. It is joined with the top that waits for it.
            debug_assert!(self.height > 0);
            self.height -= 1;
            let left = &self.stack[self.height];
            parent(&self.key, self.flags, left, &self.waiting[0])
        } else {
            top_of_values(&self.key, self.flags, &mut self.waiting, self.count)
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
                chunks(&IV, 0, fours[0].each_ref(), first),
                alone[..4],
                "4 from {first}"
            );
            assert_eq!(
                chunks(&IV, 0, fours[1].each_ref(), first + 4),
                alone[4..],
                "4 from {first} + 4"
            );
            assert_eq!(
                chunks(&IV, 0, eights[0].each_ref(), first),
                alone[..],
                "8 from {first}"
            );
        }
    }
}
