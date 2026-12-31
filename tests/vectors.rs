//! The test vectors that BLAKE3's authors publish.

use rblake3::{Hasher, derive_key, hash, keyed_hash};

const KEY: &[u8; 32] = b"whats the Elvish word for friend";
const CONTEXT: &str = "BLAKE3 2019-12-27 16:29:52 test vectors context";

/// The value of a field of the first case in `text`, without its quotes.
fn field<'a>(text: &'a str, name: &str) -> &'a str {
    let start = text.find(name).expect("the field") + name.len();
    let rest = text[start..].trim_start_matches([':', ' ', '"']);
    &rest[..rest.find(['"', ',']).expect("its end")]
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut hex, byte| {
        write!(hex, "{byte:02x}").expect("a string takes it");
        hex
    })
}

/// Proves that all three kinds of hash are the published ones, at the usual length and at 131
/// bytes, for the 35 lengths of input in the file, of which the longest is 102,400 bytes.
#[test]
fn are_met() {
    let file = include_str!("blake3/test_vectors.json");
    assert_eq!(
        field(file, "\"key\""),
        std::str::from_utf8(KEY).expect("text")
    );
    assert_eq!(field(file, "\"context_string\""), CONTEXT);
    let mut cases = 0;
    for case in file.split("\"input_len\"").skip(1) {
        let len: usize = field(case, "").parse().expect("a length");
        let input: Vec<u8> = (0..=250).cycle().take(len).collect();
        let hashers = [
            Hasher::new(),
            Hasher::new_keyed(KEY),
            Hasher::new_derive_key(CONTEXT),
        ];
        let short = [
            hash(&input),
            keyed_hash(KEY, &input),
            derive_key(CONTEXT, &input),
        ];
        for ((name, mut hasher), short) in ["\"hash\"", "\"keyed_hash\"", "\"derive_key\""]
            .into_iter()
            .zip(hashers)
            .zip(short)
        {
            let wanted = field(case, name);
            let mut long = [0; 131];
            hasher.update(&input).finalize_into(&mut long);
            assert_eq!(hex(&long), wanted, "{name} of {len} bytes");
            assert_eq!(hex(&short), wanted[..64], "{name} of {len} bytes at once");
            assert_eq!(hasher.finalize(), short, "{name} of {len} bytes");
        }
        cases += 1;
    }
    assert_eq!(cases, 35);
}
