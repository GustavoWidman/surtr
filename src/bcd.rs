//! What Windows calls itself. The file `BCD` next to its boot manager is a hive of the registry,
//! with a key for everything that the boot manager can start.

use alloc::{string::String, vec::Vec};

/// The key of the boot manager.
const MANAGER: &str = "{9dea862c-5cdd-4e70-acc1-f32b344d4795}";
/// What the boot manager starts by itself, and the list that it shows.
const DEFAULT: &str = "23000003";
const ORDER: &str = "24000001";
const DESCRIPTION: &str = "12000004";

/// The title of what the boot manager starts by itself, like `Windows 11`.
pub fn title(bcd: &[u8]) -> Option<String> {
    let objects = Key::root(bcd)?.key("Objects")?;
    let element = |object: &str, element: &str| {
        objects.key(object)?.key("Elements")?.key(element)?.text("Element")
    };
    let first = element(MANAGER, DEFAULT).or_else(|| element(MANAGER, ORDER))?;
    let title = element(&first, DESCRIPTION)?;
    let title = title.trim();
    (!title.is_empty()).then(|| title.into())
}

/// A key of a hive.
struct Key<'a> {
    hive: &'a [u8],
    node: &'a [u8],
}

fn half(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

/// Everything in a hive is in cells. They follow the header, and begin with their size, which is
/// negative for those in use.
fn cell(hive: &[u8], offset: u32) -> Option<&[u8]> {
    const HEADER: usize = 0x1000;
    let cell = hive.get(HEADER..)?.get(offset as usize..)?;
    let size = (word(cell, 0)? as i32).checked_neg()?;
    cell.get(4..usize::try_from(size).ok()?)
}

/// Text in UTF-16, up to the first zero.
fn utf16(bytes: &[u8]) -> String {
    let units = bytes.as_chunks().0.iter().map(|&unit| u16::from_le_bytes(unit));
    let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
    String::from_utf16_lossy(&units)
}

impl<'a> Key<'a> {
    fn root(hive: &'a [u8]) -> Option<Key<'a>> {
        hive.starts_with(b"regf").then_some(())?;
        Key::at(hive, word(hive, 0x24)?)
    }

    fn at(hive: &'a [u8], offset: u32) -> Option<Key<'a>> {
        let node = cell(hive, offset)?;
        node.starts_with(b"nk").then_some(Key { hive, node })
    }

    fn is_called(&self, name: &str) -> bool {
        const ONE_BYTE_EACH: u16 = 0x20;
        let own = || {
            let size = usize::from(half(self.node, 0x48)?);
            self.node.get(0x4c..)?.get(..size)
        };
        let Some(own) = own() else { return false };
        if half(self.node, 2).is_some_and(|flags| flags & ONE_BYTE_EACH != 0) {
            own.eq_ignore_ascii_case(name.as_bytes())
        } else {
            utf16(own).eq_ignore_ascii_case(name)
        }
    }

    /// The key of this name below this one.
    fn key(&self, name: &str) -> Option<Key<'a>> {
        let list = cell(self.hive, word(self.node, 0x1c)?)?;
        if !list.starts_with(b"ri") {
            return self.key_in(list, name);
        }
        // A key with many below it has a list of lists.
        offsets(list, 4).find_map(|part| self.key_in(cell(self.hive, part)?, name))
    }

    fn key_in(&self, list: &[u8], name: &str) -> Option<Key<'a>> {
        let size = match list.get(..2)? {
            // These have a hash of the name after each place.
            b"lf" | b"lh" => 8,
            b"li" => 4,
            _ => return None,
        };
        offsets(list, size)
            .filter_map(|offset| Key::at(self.hive, offset))
            .find(|key| key.is_called(name))
    }

    /// The text in the value of this name, or the first one if there are several in it.
    fn text(&self, name: &str) -> Option<String> {
        const TEXT: u32 = 1;
        const TEXTS: u32 = 7;
        let count = word(self.node, 0x24)? as usize;
        let list = cell(self.hive, word(self.node, 0x28)?)?;
        let values = list.as_chunks().0.iter().take(count).map(|&at| u32::from_le_bytes(at));
        let value = values.filter_map(|at| cell(self.hive, at)).find(|value| {
            let size = half(value, 2).map(usize::from);
            let own = size.and_then(|size| value.get(0x14..)?.get(..size));
            value.starts_with(b"vk")
                && own.is_some_and(|own| own.eq_ignore_ascii_case(name.as_bytes()))
        })?;
        if ![TEXT, TEXTS].contains(&word(value, 0x0c)?) {
            return None;
        }
        // One of up to four bytes would be in the place of the offset, but that's no name.
        let size = word(value, 4)? as usize;
        Some(utf16(cell(self.hive, word(value, 8)?)?.get(..size)?))
    }
}

/// The places in a list of keys, each at the start of `size` bytes.
fn offsets(list: &[u8], size: usize) -> impl Iterator<Item = u32> {
    let count = half(list, 2).map_or(0, usize::from);
    let rows = list.get(4..).unwrap_or_default().chunks_exact(size).take(count);
    rows.filter_map(|row| word(row, 0))
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use super::*;

    /// A hive that grows from the leaves to the root.
    struct Hive(Vec<u8>);

    impl Hive {
        fn cell(&mut self, content: &[&[u8]]) -> u32 {
            let content = content.concat();
            let offset = self.0.len() - 0x1000;
            let size = (content.len() + 4).next_multiple_of(8);
            self.0.extend((-(size as i32)).to_le_bytes());
            self.0.extend(&content);
            self.0.resize(0x1000 + offset + size, 0);
            offset as u32
        }

        fn key(&mut self, name: &str, keys: &[u32], values: &[u32]) -> u32 {
            let places = |places: &[u32]| -> Vec<u8> {
                places.iter().flat_map(|place| place.to_le_bytes()).collect()
            };
            // Half of the keys in each of two lists, as if they were many.
            let (first, second) = keys.split_at(keys.len() / 2);
            let lists = [first, second]
                .map(|keys| self.cell(&[b"li", &(keys.len() as u16).to_le_bytes(), &places(keys)]));
            let keys_at = self.cell(&[b"ri", &2u16.to_le_bytes(), &places(&lists)]);
            let values_at = self.cell(&[&places(values)]);
            let mut node = vec![0; 0x4c];
            node[..4].copy_from_slice(b"nk\x20\0");
            node[0x1c..0x20].copy_from_slice(&keys_at.to_le_bytes());
            node[0x24..0x28].copy_from_slice(&(values.len() as u32).to_le_bytes());
            node[0x28..0x2c].copy_from_slice(&values_at.to_le_bytes());
            node[0x48..0x4a].copy_from_slice(&(name.len() as u16).to_le_bytes());
            self.cell(&[&node, name.as_bytes()])
        }

        /// An object with these elements.
        fn object(&mut self, name: &str, elements: &[(&str, u32, &str)]) -> u32 {
            let mut keys = Vec::new();
            for (element, kind, text) in elements {
                let text: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
                let data = self.cell(&[&text, &[0; 2]]);
                let size = text.len() as u32 + 2;
                let numbers = [size, data, *kind, 1].map(u32::to_le_bytes).concat();
                let value = self.cell(&[b"vk", &7u16.to_le_bytes(), &numbers, b"Element"]);
                keys.push(self.key(element, &[], &[value]));
            }
            let elements = self.key("Elements", &keys, &[]);
            self.key(name, &[elements], &[])
        }
    }

    const TEN: &str = "{aaaaaaaa-0000-0000-0000-000000000010}";
    const ELEVEN: &str = "{aaaaaaaa-0000-0000-0000-000000000011}";

    fn bcd(manager: &[(&str, u32, &str)]) -> Vec<u8> {
        let mut hive = Hive(vec![0; 0x1000]);
        let objects = [
            hive.object(TEN, &[(DESCRIPTION, 1, "Windows 10")]),
            hive.object(MANAGER, manager),
            hive.object(ELEVEN, &[("11000001", 3, "?"), (DESCRIPTION, 1, "Windows 11")]),
        ];
        let objects = hive.key("Objects", &objects, &[]);
        let root = hive.key("NewStoreRoot", &[objects], &[]);
        hive.0[..4].copy_from_slice(b"regf");
        hive.0[0x24..0x28].copy_from_slice(&root.to_le_bytes());
        hive.0
    }

    #[test]
    fn finds_the_title_of_what_starts_by_itself() {
        let order = alloc::format!("{TEN}\0{ELEVEN}\0");
        let both = bcd(&[(ORDER, 7, &order), (DEFAULT, 1, ELEVEN)]);
        assert_eq!(title(&both).as_deref(), Some("Windows 11"));
        let only_order = bcd(&[(ORDER, 7, &order)]);
        assert_eq!(title(&only_order).as_deref(), Some("Windows 10"));
        assert_eq!(title(&bcd(&[(DEFAULT, 3, ELEVEN)])), None);
        assert_eq!(title(&bcd(&[])), None);
    }

    #[test]
    fn gets_through_damaged_files() {
        let whole = bcd(&[(DEFAULT, 1, ELEVEN)]);
        for size in (0..whole.len()).step_by(7) {
            assert_eq!(title(&whole[..size]), None);
        }
        for at in (0..0x28).chain(0x1000..whole.len()) {
            for value in [0, 0x7f, 0xff] {
                let mut damaged = whole.clone();
                damaged[at] = value;
                let _ = title(&damaged);
            }
        }
    }
}
