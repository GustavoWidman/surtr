//! The strings that whoever runs a virtual machine passes to it in the SMBIOS tables.

/// The strings of the vendor (type 11) in a table, in order.
pub fn vendor_strings(table: &[u8]) -> impl Iterator<Item = &str> {
    let mut rest = table;
    core::iter::from_fn(move || {
        let length = usize::from(*rest.get(1)?);
        let kind = rest[0];
        let strings = rest.get(length.max(4)..)?;
        // The strings end with an empty one. A structure without any has two zeros all the same.
        let end = strings.windows(2).position(|pair| pair == [0, 0])? + 2;
        rest = &strings[end..];
        let own = if kind == 11 { &strings[..end] } else { &[] };
        Some(own.split(|&byte| byte == 0))
    })
    .flatten()
    .filter_map(|text| core::str::from_utf8(text).ok())
    .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn collects_the_strings_of_type_11() {
        let mut table = Vec::new();
        table.extend(b"\x00\x06\0\0\x01\x02SeaBIOS\x001.2\0\0");
        table.extend(b"\x0b\x05\0\0\x02io.systemd.boot.timeout=0\0a=b c\0\0");
        table.extend(b"\x7e\x04\0\0\0\0");
        table.extend(b"\x0b\x05\0\0\x01last\0\0");
        table.extend(b"\x7f\x04\0\0\0\0");
        let strings: Vec<_> = vendor_strings(&table).collect();
        assert_eq!(strings, ["io.systemd.boot.timeout=0", "a=b c", "last"]);
        for end in 0..table.len() {
            vendor_strings(&table[..end]).for_each(drop);
        }
    }
}
