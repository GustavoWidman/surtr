//! Lines of a key and a value, as in `loader.conf`, entry files and `os-release`.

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
