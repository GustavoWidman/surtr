//! Boot options: what the firmware knows to start, in the variables `Boot0000` to `BootFFFF`.

/// The GUID of the partition that a boot option starts from, as it is on disk. `option` is what
/// its variable holds.
pub fn partition(option: &[u8]) -> Option<[u8; 16]> {
    // A word of flags, the length of the path, and a name that ends in a zero.
    let length = usize::from(half(option, 4)?);
    let name = option.get(6..)?.as_chunks::<2>().0.iter().position(|unit| *unit == [0, 0])?;
    let mut path = option.get(6 + (name + 1) * 2..)?;
    path = path.get(..length)?;
    loop {
        let size = usize::from(half(path, 2)?);
        let node = path.get(..size).filter(|node| node.len() >= 4)?;
        match (node[0], node[1]) {
            // A partition. Those of an old partition table have no GUID.
            (4, 1) if node.get(41) == Some(&2) => return node[24..40].try_into().ok(),
            (0x7f, _) => return None,
            _ => path = &path[size..],
        }
    }
}

fn half(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    /// An option as Windows writes it: the partition, the file on it, and data for itself.
    fn windows() -> Vec<u8> {
        let mut partition = alloc::vec![4, 1, 42, 0, 3, 0, 0, 0];
        partition.extend([7; 16]);
        partition.extend([9; 16]);
        partition.extend([2, 2]);
        let file = [4, 4, 8, 0, b'a', 0, 0, 0];
        let end = [0x7f, 0xff, 4, 0];
        let path = [&partition[..], &file, &end].concat();
        let name: Vec<u8> = "Windows\0".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let length = (path.len() as u16).to_le_bytes();
        [&[1, 0, 0, 0], &length[..], &name, &path, b"WINDOWS"].concat()
    }

    #[test]
    fn finds_the_partition() {
        assert_eq!(partition(&windows()), Some([9; 16]));
    }

    #[test]
    fn finds_none_where_none_is() {
        let mut old = windows();
        let at = old.iter().rposition(|&byte| byte == 9).unwrap() + 2;
        old[at] = 1;
        assert_eq!(partition(&old), None);

        // A network card, and a node that says it has no size.
        for node in [[3, 11, 4, 0], [3, 11, 0, 0]] {
            let path = [&node[..], &[0x7f, 0xff, 4, 0]].concat();
            let option = [&[1, 0, 0, 0, 8, 0, 0, 0][..], &path].concat();
            assert_eq!(partition(&option), None);
        }
    }

    #[test]
    fn survives_damage() {
        let whole = windows();
        for end in 0..whole.len() {
            let _ = partition(&whole[..end]);
        }
        for at in 0..whole.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut damaged = whole.clone();
                damaged[at] = value;
                let _ = partition(&damaged);
            }
        }
    }
}
