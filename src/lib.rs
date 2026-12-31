//! The BLAKE3 hash, in safe Rust with no dependencies and no build script.
//!
//! ```
//! let hash = rblake3::hash(b"some bytes");
//!
//! let mut hasher = rblake3::Hasher::new();
//! hasher.update(b"some ").update(b"bytes");
//! assert_eq!(hasher.finalize(), hash);
//! ```
//!
//! It gives the hashes that the [specification] defines, for plain hashing, hashing with a key,
//! and deriving keys. It is built from the [reference implementation] that BLAKE3's authors
//! publish, and the tests compare it with that implementation and with their test vectors. It
//! has not been audited.
//!
//! Input of four chunks or more is hashed several chunks at a time, in loops that do the same
//! thing to each chunk. A compiler turns such loops into vector instructions where the processor
//! it builds for has them. Nothing here asks which processor it runs on. Instructions that not
//! every processor of the target has are therefore used only in a program built for them, with
//! `-C target-cpu`. A build with AVX2 hashes eight chunks at a time, any other four.
//!
//! A hash with a key holds the key in memory until it is dropped, and doesn't clear it.
//! Comparing such hashes in constant time is left to the caller.
//!
//! The crate does no I/O, and builds for WebAssembly.
//!
//! [reference implementation]: https://github.com/BLAKE3-team/BLAKE3/blob/master/reference_impl/reference_impl.rs
//! [specification]: https://github.com/BLAKE3-team/BLAKE3-specs/blob/master/blake3.pdf

mod compress;
mod tree;

use compress::CHUNK;
use compress::{DERIVE_KEY_CONTEXT, DERIVE_KEY_MATERIAL, IV, KEYED_HASH, Value, words};
use tree::{PART_LEN, Tree, WIDE, only};

/// The length of a hash, and of a key, in bytes.
pub const LEN: usize = 32;

/// The hash of `input`.
#[must_use]
pub fn hash(input: &[u8]) -> [u8; LEN] {
    once(&IV, 0, input)
}

/// The hash of `input` with a key. Without the key, nobody can make or check it.
#[must_use]
pub fn keyed_hash(key: &[u8; LEN], input: &[u8]) -> [u8; LEN] {
    once(&words(key), KEYED_HASH, input)
}

/// A key made from `material`, for the purpose that `context` names. The context should be
/// written into the program, and be unlike that of any other program or purpose.
#[must_use]
pub fn derive_key(context: &str, material: &[u8]) -> [u8; LEN] {
    let context = once(&IV, DERIVE_KEY_CONTEXT, context.as_bytes());
    once(&words(&context), DERIVE_KEY_MATERIAL, material)
}

/// Hashes input that is all there, without the memory a [`Hasher`] needs.
fn once(key: &Value, flags: u32, input: &[u8]) -> [u8; LEN] {
    let mut hash = [0; LEN];
    if input.len() <= PART_LEN {
        only(key, flags, input).root(&mut hash);
        return hash;
    }
    Tree::new(*key, flags).finish(input, &mut hash);
    hash
}

/// The length in bytes of the chunks that are compressed side by side. A [`Hasher`] takes in
/// whole groups of this length only.
const GROUP: usize = WIDE * CHUNK;

/// Hashes input that arrives in pieces.
///
/// The input is hashed in groups of chunks of 1024 bytes: 4 chunks, or 8 in a program built
/// with AVX2. A whole group inside a piece is hashed where it is. A chunk that two pieces
/// share is copied, and so is what follows the last whole group of a piece. A hasher keeps
/// less than one group of input in memory.
#[derive(Clone)]
pub struct Hasher {
    tree: Tree,
    /// Input that isn't hashed yet, less than [`GROUP`] bytes.
    buffer: Vec<u8>,
}

impl Hasher {
    fn with(key: Value, flags: u32) -> Self {
        Self {
            tree: Tree::new(key, flags),
            buffer: Vec::new(),
        }
    }

    /// For [`hash`].
    #[must_use]
    pub fn new() -> Self {
        Self::with(IV, 0)
    }

    /// For [`keyed_hash`].
    #[must_use]
    pub fn new_keyed(key: &[u8; LEN]) -> Self {
        Self::with(words(key), KEYED_HASH)
    }

    /// For [`derive_key`].
    #[must_use]
    pub fn new_derive_key(context: &str) -> Self {
        let context = once(&IV, DERIVE_KEY_CONTEXT, context.as_bytes());
        Self::with(words(&context), DERIVE_KEY_MATERIAL)
    }

    /// Adds input. However it is cut into pieces, the hash is the same.
    pub fn update(&mut self, mut input: &[u8]) -> &mut Self {
        if !self.buffer.is_empty() {
            // First the chunk that was begun, so that the buffer is whole chunks.
            let begun = self.buffer.len() % CHUNK;
            let (now, later) = input.split_at(input.len().min((CHUNK - begun) % CHUNK));
            self.buffer.extend_from_slice(now);
            input = later;
            let (kept, short) = self.buffer.as_chunks::<CHUNK>();
            let (fresh, _) = input.as_chunks::<CHUNK>();
            if !short.is_empty() || kept.len() + fresh.len() < WIDE {
                self.buffer.extend_from_slice(input);
                return self;
            }
            // One group of the chunks that were kept and the first of this piece, which stay
            // where they are.
            let group =
                std::array::from_fn(|at| kept.get(at).unwrap_or_else(|| &fresh[at - kept.len()]));
            self.tree.take_group(group);
            input = &input[(WIDE - kept.len()) * CHUNK..];
            self.buffer.clear();
        }
        let (whole, _) = input.as_chunks::<CHUNK>();
        let (groups, _) = whole.as_chunks::<WIDE>();
        self.tree.take(groups.as_flattened());
        self.buffer
            .extend_from_slice(&input[groups.len() * GROUP..]);
        self
    }

    /// The hash of the input so far. More input can follow.
    #[must_use]
    pub fn finalize(&self) -> [u8; LEN] {
        let mut hash = [0; LEN];
        self.finalize_into(&mut hash);
        hash
    }

    /// Fills `output` with as many bytes of the hash as it holds. A hash of any length starts
    /// with the hash of any shorter length.
    pub fn finalize_into(&self, output: &mut [u8]) {
        self.tree.finish(&self.buffer, output);
    }

    /// Forgets the input, so that another can be hashed with the same key or context, and
    /// with the memory it has already.
    pub fn reset(&mut self) -> &mut Self {
        self.tree.reset();
        self.buffer.clear();
        self
    }
}

impl Default for Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Hasher {
    /// Says nothing about the input or the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hasher").finish_non_exhaustive()
    }
}
