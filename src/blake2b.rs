//! BLAKE2b with hashes of 32 bytes, as `b2sum --length 256` has it. Of the hashes that a system
//! has a program for, it's the fastest without the SIMD registers, which code for UEFI on x86_64
//! is built without.

/// What [`Blake2b`] gives for some bytes.
pub type Hash = [u8; 32];

const START: [u64; 8] = [
    0x6a09e667f3bcc908,
    0xbb67ae8584caa73b,
    0x3c6ef372fe94f82b,
    0xa54ff53a5f1d36f1,
    0x510e527fade682d1,
    0x9b05688c2b3e6c1f,
    0x1f83d9abfb41bd6b,
    0x5be0cd19137e2179,
];

/// The order in which each round takes the words of a block.
const ORDER: [[u8; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

const BLOCK: usize = 128;

/// A hash of what [`update`](Blake2b::update) got so far.
#[derive(Clone)]
pub struct Blake2b {
    state: [u64; 8],
    /// Bytes that are not in the state yet. The last block is different, so a full one waits
    /// here until there is more.
    rest: [u8; BLOCK],
    waiting: usize,
    /// The bytes in the state.
    length: u128,
}

impl Default for Blake2b {
    fn default() -> Blake2b {
        let mut state = START;
        // No key, one layer, and the size of the hash.
        state[0] ^= 0x0101_0000 ^ size_of::<Hash>() as u64;
        Blake2b { state, rest: [0; BLOCK], waiting: 0, length: 0 }
    }
}

impl Blake2b {
    /// The hash of `bytes`.
    pub fn hash(bytes: &[u8]) -> Hash {
        let mut hash = Blake2b::default();
        hash.update(bytes);
        hash.finish()
    }

    /// Adds `bytes`.
    pub fn update(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.waiting == BLOCK {
                self.length += BLOCK as u128;
                compress(&mut self.state, &self.rest, self.length, false);
                self.waiting = 0;
            }
            if self.waiting == 0 {
                // Whole blocks go to the state from where they are.
                while let Some((block, after)) = bytes.split_first_chunk()
                    && !after.is_empty()
                {
                    self.length += BLOCK as u128;
                    compress(&mut self.state, block, self.length, false);
                    bytes = after;
                }
            }
            let (now, after) = bytes.split_at(bytes.len().min(BLOCK - self.waiting));
            self.rest[self.waiting..][..now.len()].copy_from_slice(now);
            self.waiting += now.len();
            bytes = after;
        }
    }

    /// The hash of everything added.
    pub fn finish(mut self) -> Hash {
        self.rest[self.waiting..].fill(0);
        self.length += self.waiting as u128;
        compress(&mut self.state, &self.rest, self.length, true);
        let mut hash = Hash::default();
        for (bytes, word) in hash.as_chunks_mut().0.iter_mut().zip(self.state) {
            *bytes = word.to_le_bytes();
        }
        hash
    }
}

fn compress(state: &mut [u64; 8], block: &[u8; BLOCK], length: u128, last: bool) {
    let mut words = [0; 16];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks().0) {
        *word = u64::from_le_bytes(*bytes);
    }
    let mut v = [0; 16];
    v[..8].copy_from_slice(state);
    v[8..].copy_from_slice(&START);
    v[12] ^= length as u64;
    v[13] ^= (length >> 64) as u64;
    if last {
        v[14] = !v[14];
    }
    round::<0>(&mut v, &words);
    round::<1>(&mut v, &words);
    round::<2>(&mut v, &words);
    round::<3>(&mut v, &words);
    round::<4>(&mut v, &words);
    round::<5>(&mut v, &words);
    round::<6>(&mut v, &words);
    round::<7>(&mut v, &words);
    round::<8>(&mut v, &words);
    round::<9>(&mut v, &words);
    round::<0>(&mut v, &words);
    round::<1>(&mut v, &words);
    for (index, word) in state.iter_mut().enumerate() {
        *word ^= v[index] ^ v[index + 8];
    }
}

/// One round. Each has code of its own, in which the order is not looked up any more.
#[inline(always)]
fn round<const ROUND: usize>(v: &mut [u64; 16], words: &[u64; 16]) {
    let word = |at: usize| words[usize::from(const { ORDER[ROUND] }[at])];
    mix(v, [0, 4, 8, 12], word(0), word(1));
    mix(v, [1, 5, 9, 13], word(2), word(3));
    mix(v, [2, 6, 10, 14], word(4), word(5));
    mix(v, [3, 7, 11, 15], word(6), word(7));
    mix(v, [0, 5, 10, 15], word(8), word(9));
    mix(v, [1, 6, 11, 12], word(10), word(11));
    mix(v, [2, 7, 8, 13], word(12), word(13));
    mix(v, [3, 4, 9, 14], word(14), word(15));
}

#[inline(always)]
fn mix(v: &mut [u64; 16], [a, b, c, d]: [usize; 4], first: u64, second: u64) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(first);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(second);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

/// The hashes in what `b2sum --length 256` writes: one at the start of each line.
pub fn hashes(sums: &str) -> impl Iterator<Item = Hash> {
    sums.lines().filter_map(|line| parse(line.split(' ').next()?))
}

/// A hash from its 64 digits.
pub fn parse(digits: &str) -> Option<Hash> {
    let mut hash = Hash::default();
    if digits.len() != 2 * hash.len() {
        return None;
    }
    for (index, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(digits.get(2 * index..2 * index + 2)?, 16).ok()?;
    }
    Some(hash)
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    /// What `b2sum --length 256` says of so many bytes that count up from 0.
    const EXAMPLES: &str = "\
0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8  0\n\
03170a2e7597b7b7e3d84c05391d139a62b157e78786d8c082f29dcf4c111314  1\n\
f2fe67ff342e21b8f45e8f2e0bcd1d9243245d50ee6c78042e9c491388791c72  127\n\
c3582f71ebb2be66fa5dd750f80baae97554f3b015663c8be377cfcb2488c1d1  128\n\
f7f3c46ba2564ff4c4c162da1f5b605f9f1c4aa6a20652a9f9a337c1a2f5b9c9  129\n\
39a7eb9fedc19aabc83425c6755dd90e6f9d0c804964a1f4aaeea3b9fb599835  256\n\
c636324d47d89f2b2434dc2c994100663fbbaea880ff020fc5de89dd0f77a1ec  1000";

    #[test]
    fn hashes_as_b2sum_does() {
        let bytes: Vec<u8> = (0..=255).cycle().take(1000).collect();
        let mut examples = 0;
        for (line, expected) in EXAMPLES.lines().zip(hashes(EXAMPLES)) {
            let size: usize = line.split("  ").nth(1).unwrap().parse().unwrap();
            assert_eq!(Blake2b::hash(&bytes[..size]), expected, "{size} bytes");
            examples += 1;
        }
        assert_eq!(examples, 7);
    }

    #[test]
    fn takes_bytes_in_pieces_of_any_size() {
        let bytes: Vec<u8> = (0..=255).cycle().take(1000).collect();
        let whole = Blake2b::hash(&bytes);
        for size in [1, 3, 127, 128, 129, 256, 300] {
            let mut hash = Blake2b::default();
            bytes.chunks(size).for_each(|piece| hash.update(piece));
            assert_eq!(hash.finish(), whole, "pieces of {size} bytes");
        }
    }

    #[test]
    fn reads_only_lines_that_begin_with_a_hash() {
        let hash = "0f".repeat(32);
        let text = alloc::format!("{hash}  a file\n\n{hash}00  too long\nshort  b\n{hash}\n");
        assert_eq!(hashes(&text).collect::<Vec<_>>(), [[0x0f; 32]; 2]);
    }
}
