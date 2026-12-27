//! Lines of a key and a value, as in `loader.conf`, entry files and `os-release`, and sizes.

use alloc::{format, string::String};

/// The keys and values in `text`, split at the first of `separators`. Comments, empty lines
/// and keys without a value are left out, and a value in quotes loses them.
pub fn pairs<'a>(
    text: &'a str,
    separators: &'static [char],
) -> impl Iterator<Item = (&'a str, &'a str)> {
    const BLANK: [char; 2] = [' ', '\t'];
    text.trim_start_matches('\u{feff}').split(['\n', '\r', '\0']).filter_map(move |line| {
        let line = line.trim_matches(BLANK);
        if line.starts_with('#') {
            return None;
        }
        let (key, value) = line.split_once(separators)?;
        Some((key, unquoted(value.trim_start_matches(separators))))
    })
}

fn unquoted(value: &str) -> &str {
    ['"', '\'']
        .into_iter()
        .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(value)
}

/// So many bytes as it's written on the box of a disk, like `500 GB` or `1.5 TB`.
pub fn size(bytes: u64) -> String {
    const MB: u64 = 1_000_000;
    let rounded = |unit: u64| (bytes + unit / 2) / unit;
    match (rounded(1000 * MB), rounded(100_000 * MB)) {
        (0, _) => format!("{} MB", rounded(MB)),
        (gb @ 1..1000, _) => format!("{gb} GB"),
        (_, tenths) if tenths % 10 == 0 => format!("{} TB", tenths / 10),
        (_, tenths) => format!("{}.{} TB", tenths / 10, tenths % 10),
    }
}

/// What systemd takes for a boolean.
pub(crate) fn boolean(value: &str) -> Option<bool> {
    let is = |words: &[&str]| words.iter().any(|word| value.eq_ignore_ascii_case(word));
    if is(&["1", "yes", "y", "true", "t", "on"]) {
        Some(true)
    } else if is(&["0", "no", "n", "false", "f", "off"]) {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    #[test]
    fn says_how_large_a_disk_is() {
        let sizes = [18_874_368, 500_107_862_016, 1_024_209_543_168, 1_500_301_910_016];
        assert_eq!(sizes.map(size), ["19 MB", "500 GB", "1 TB", "1.5 TB"]);
    }

    #[test]
    fn splits_lines_into_keys_and_values() {
        let text =
            "\u{feff}# a comment\r\ntitle\tNixOS 26.05  \n\n  options  quiet  splash\nalone\n";
        let found: Vec<_> = pairs(text, &[' ', '\t']).collect();
        assert_eq!(found, [("title", "NixOS 26.05"), ("options", "quiet  splash")]);
    }

    #[test]
    fn takes_matching_quotes_off() {
        let text = "NAME=\"Fedora Linux\"\nID='fedora'\nODD=\"half\nEMPTY=\"\"\nQUOTE=\"";
        let found: Vec<_> = pairs(text, &['=']).map(|(_, value)| value).collect();
        assert_eq!(found, ["Fedora Linux", "fedora", "\"half", "", "\""]);
    }
}
