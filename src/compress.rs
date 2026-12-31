//! The compression function, on one block or on several side by side.

pub(crate) const CHUNK: usize = 1024;
const BLOCK: usize = 64;

/// The length of a block in bytes, as the function takes it.
pub(crate) const BLOCK_LEN: u32 = 64;

pub(crate) const CHUNK_START: u32 = 1 << 0;
pub(crate) const CHUNK_END: u32 = 1 << 1;
pub(crate) const PARENT: u32 = 1 << 2;
pub(crate) const ROOT: u32 = 1 << 3;
pub(crate) const KEYED_HASH: u32 = 1 << 4;
pub(crate) const DERIVE_KEY_CONTEXT: u32 = 1 << 5;
pub(crate) const DERIVE_KEY_MATERIAL: u32 = 1 << 6;

/// The 8 words that a chunk or a pair of children is compressed into, which the specification
/// calls a chaining value. A key has the same form.
pub(crate) type Value = [u32; 8];

/// The key of a hash that has none.
pub(crate) const IV: Value = [
    0x6A09_E667,
    0xBB67_AE85,
    0x3C6E_F372,
    0xA54F_F53A,
    0x510E_527F,
    0x9B05_688C,
    0x1F83_D9AB,
    0x5BE0_CD19,
];

/// Which word of the block each step of each round takes.
const SCHEDULE: [[usize; 16]; 7] = {
    let permutation = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];
    let mut schedule = [[0; 16]; 7];
    let mut word = 0;
    while word < 16 {
        schedule[0][word] = word;
        word += 1;
    }
    let mut round = 1;
    while round < 7 {
        let mut word = 0;
        while word < 16 {
            schedule[round][word] = schedule[round - 1][permutation[word]];
            word += 1;
        }
        round += 1;
    }
    schedule
};

/// The words of bytes whose number is a multiple of four. They are little-endian.
pub(crate) fn words<const BYTES: usize, const WORDS: usize>(bytes: &[u8; BYTES]) -> [u32; WORDS] {
    const { assert!(BYTES == 4 * WORDS) };
    let (fours, _) = bytes.as_chunks();
    std::array::from_fn(|at| u32::from_le_bytes(fours[at]))
}

/// The halves of a number of 64 bits, the low one first.
fn halves(number: u64) -> [u32; 2] {
    words(&number.to_le_bytes())
}

/// Mixes four words of the state with two of the block.
#[inline(always)]
#[expect(clippy::inline_always, reason = "a call would cost more than the step")]
#[expect(
    clippy::many_single_char_names,
    reason = "the names the specification gives them"
)]
fn mix(state: &mut [u32; 16], [a, b, c, d]: [usize; 4], x: u32, y: u32) {
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(x);
    state[d] = (state[d] ^ state[a]).rotate_right(16);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(12);
    state[a] = state[a].wrapping_add(state[b]).wrapping_add(y);
    state[d] = (state[d] ^ state[a]).rotate_right(8);
    state[c] = state[c].wrapping_add(state[d]);
    state[b] = (state[b] ^ state[c]).rotate_right(7);
}

/// One round: the columns of the state, then its diagonals.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "the order has to be known where the round is used"
)]
fn round(state: &mut [u32; 16], block: &[u32; 16], order: &[usize; 16]) {
    mix(state, [0, 4, 8, 12], block[order[0]], block[order[1]]);
    mix(state, [1, 5, 9, 13], block[order[2]], block[order[3]]);
    mix(state, [2, 6, 10, 14], block[order[4]], block[order[5]]);
    mix(state, [3, 7, 11, 15], block[order[6]], block[order[7]]);
    mix(state, [0, 5, 10, 15], block[order[8]], block[order[9]]);
    mix(state, [1, 6, 11, 12], block[order[10]], block[order[11]]);
    mix(state, [2, 7, 8, 13], block[order[12]], block[order[13]]);
    mix(state, [3, 4, 9, 14], block[order[14]], block[order[15]]);
}

/// All seven rounds on one block, each written out with its own order, so that every index is
/// known and none is checked. Returns the state: 16 words, which the caller folds.
///
/// The functions for several blocks call this in a loop over the blocks, around all of it. A
/// compiler turns a loop of that shape into vector instructions for 4 and for 8 blocks. A loop
/// over the blocks inside each step of the mixing only became vector instructions for 16.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "the loop around it is what gets vectorized"
)]
fn rounds(
    value: &Value,
    block: &[u32; 16],
    [low, high]: [u32; 2],
    block_len: u32,
    flags: u32,
) -> [u32; 16] {
    let mut state = [
        value[0], value[1], value[2], value[3], value[4], value[5], value[6], value[7], IV[0],
        IV[1], IV[2], IV[3], low, high, block_len, flags,
    ];
    round(&mut state, block, &SCHEDULE[0]);
    round(&mut state, block, &SCHEDULE[1]);
    round(&mut state, block, &SCHEDULE[2]);
    round(&mut state, block, &SCHEDULE[3]);
    round(&mut state, block, &SCHEDULE[4]);
    round(&mut state, block, &SCHEDULE[5]);
    round(&mut state, block, &SCHEDULE[6]);
    state
}

/// Compresses one block, and returns all 16 words of the output. The first 8 are the new value.
/// The rest are only used for the bytes of a hash.
pub(crate) fn compress(
    value: &Value,
    block: &[u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
) -> [u32; 16] {
    let state = rounds(value, block, halves(counter), block_len, flags);
    std::array::from_fn(|at| match at {
        0..8 => state[at] ^ state[at + 8],
        _ => state[at] ^ value[at - 8],
    })
}

/// The first 8 words of what [`compress`] returns.
pub(crate) fn value_of(output: [u32; 16]) -> Value {
    std::array::from_fn(|at| output[at])
}

/// The values of `N` whole chunks that follow one another in the input, the first with the
/// number `first`, all compressed side by side. They can lie in different places in memory.
pub(crate) fn chunks<const N: usize>(
    key: &Value,
    flags: u32,
    input: [&[u8; CHUNK]; N],
    first: u64,
) -> [Value; N] {
    // One array for each word, so that the same word of every chunk stands in one row. The
    // halves of the counters too: kept as a pair for each chunk, they stopped the compiler from
    // using vector instructions for any of it.
    let mut value: [[u32; N]; 8] = key.map(|word| [word; N]);
    let (mut low, mut high) = ([0; N], [0; N]);
    for ((low, high), number) in low.iter_mut().zip(&mut high).zip(first..) {
        [*low, *high] = halves(number);
    }
    for at in 0..CHUNK / BLOCK {
        let now = match at {
            0 => CHUNK_START,
            15 => CHUNK_END,
            _ => 0,
        };
        // The block of every chunk, one array for each word again.
        let mut block = [[0; N]; 16];
        for lane in 0..N {
            let (blocks, _) = input[lane].as_chunks::<BLOCK>();
            let one: [u32; 16] = words(&blocks[at]);
            for word in 0..16 {
                block[word][lane] = one[word];
            }
        }
        for lane in 0..N {
            let before = std::array::from_fn(|word| value[word][lane]);
            let state = rounds(
                &before,
                &std::array::from_fn(|word| block[word][lane]),
                [low[lane], high[lane]],
                BLOCK_LEN,
                flags | now,
            );
            for word in 0..8 {
                value[word][lane] = state[word] ^ state[word + 8];
            }
        }
    }
    std::array::from_fn(|lane| std::array::from_fn(|word| value[word][lane]))
}

/// The values of `N` nodes of the tree, each from the values of its two children, all compressed
/// side by side.
pub(crate) fn parents<const N: usize>(
    key: &Value,
    flags: u32,
    children: &[[Value; 2]; N],
) -> [Value; N] {
    // One array for each word, as in `chunks`.
    let mut block = [[0; N]; 16];
    for lane in 0..N {
        let [left, right] = &children[lane];
        for word in 0..8 {
            block[word][lane] = left[word];
            block[word + 8][lane] = right[word];
        }
    }
    let mut value = [[0; N]; 8];
    for lane in 0..N {
        let state = rounds(
            key,
            &std::array::from_fn(|word| block[word][lane]),
            [0, 0],
            BLOCK_LEN,
            flags | PARENT,
        );
        for word in 0..8 {
            value[word][lane] = state[word] ^ state[word + 8];
        }
    }
    std::array::from_fn(|lane| std::array::from_fn(|word| value[word][lane]))
}
