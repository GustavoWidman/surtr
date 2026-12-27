//! Partition tables, to find the partition that extends a small EFI system partition.

/// The type of an extended boot loader partition, as it is on disk.
pub const XBOOTLDR: [u8; 16] =
    guid(0xbc13c2ff, 0x59e6, 0x4262, [0xa3, 0x52, 0xb2, 0x75, 0xfd, 0x6f, 0x71, 0x72]);

const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> [u8; 16] {
    let (a, b, c) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes());
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}

/// A header whose checksum is right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The block of the first entry.
    pub entries: u64,
    /// The bytes of all entries together.
    pub length: usize,
    entry: usize,
    checksum: u32,
}

/// A partition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partition {
    /// Its number, from 1.
    pub number: u32,
    /// Its first block.
    pub start: u64,
    /// Its blocks.
    pub blocks: u64,
    /// Its own GUID, as it is on disk.
    pub id: [u8; 16],
}

impl Header {
    /// Reads the block of the header. `None` if it's damaged or makes no sense.
    pub fn parse(block: &[u8]) -> Option<Header> {
        let size = word(block, 12)? as usize;
        if block.get(..8)? != b"EFI PART" || !(92..=512).contains(&size) {
            return None;
        }
        let mut checked = [0; 512];
        checked.get_mut(..size)?.copy_from_slice(block.get(..size)?);
        checked[16..20].fill(0);
        let (count, entry) = (word(block, 80)? as usize, word(block, 84)? as usize);
        if crc32(&checked[..size]) != word(block, 16)?
            || !(1..=1024).contains(&count)
            || !(128..=4096).contains(&entry)
        {
            return None;
        }
        Some(Header {
            entries: long(block, 72)?,
            length: count * entry,
            entry,
            checksum: word(block, 88)?,
        })
    }

    /// The first partition of the type `kind` in the bytes of all entries.
    pub fn find(&self, entries: &[u8], kind: &[u8; 16]) -> Option<Partition> {
        let entries = entries.get(..self.length)?;
        if crc32(entries) != self.checksum {
            return None;
        }
        (1..).zip(entries.chunks_exact(self.entry)).find_map(|(number, entry)| {
            let (start, end) = (long(entry, 32)?, long(entry, 40)?);
            (entry.get(..16)? == kind && start > 0 && end >= start).then(|| Partition {
                number,
                start,
                blocks: (end - start).saturating_add(1),
                id: entry[16..32].try_into().unwrap_or_default(),
            })
        })
    }
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// The checksum of zlib and GPT.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn finds_a_partition_and_notices_damage() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);

        let mut entries = vec![0; 128 * 128];
        let entry = &mut entries[128 * 2..128 * 3];
        entry[..16].copy_from_slice(&XBOOTLDR);
        entry[16..32].fill(7);
        entry[32..40].copy_from_slice(&2048u64.to_le_bytes());
        entry[40..48].copy_from_slice(&4095u64.to_le_bytes());

        let mut block = [0; 512];
        block[..8].copy_from_slice(b"EFI PART");
        block[12] = 92;
        block[72] = 2;
        block[80] = 128;
        block[84] = 128;
        block[88..92].copy_from_slice(&crc32(&entries).to_le_bytes());
        let checksum = crc32(&block[..92]);
        block[16..20].copy_from_slice(&checksum.to_le_bytes());

        let header = Header::parse(&block).unwrap();
        assert_eq!((header.entries, header.length), (2, 128 * 128));
        assert_eq!(
            header.find(&entries, &XBOOTLDR),
            Some(Partition { number: 3, start: 2048, blocks: 2048, id: [7; 16] })
        );
        assert_eq!(header.find(&entries, &[1; 16]), None);
        entries[0] = 1;
        assert_eq!(header.find(&entries, &XBOOTLDR), None);
        block[72] = 3;
        assert_eq!(Header::parse(&block), None);
        assert_eq!(Header::parse(&[]), None);
    }
}
