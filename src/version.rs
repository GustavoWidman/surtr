//! The order of versions, after the UAPI group's [version format specification][spec].
//!
//! [spec]: https://uapi-group.org/specifications/specs/version_format_specification/

use core::cmp::Ordering;

/// Which of two versions is the newer one, so `6.9` is less than `6.10`, and `6.10~rc1` less
/// than `6.10`.
pub fn compare(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        a = trim(a, |byte| !is_part(byte));
        b = trim(b, |byte| !is_part(byte));

        // A tilde makes a version older than the same without what follows.
        if let Some(order) = marker(&mut a, &mut b, b'~') {
            return order;
        }
        if a.is_empty() || b.is_empty() {
            return a.len().min(1).cmp(&b.len().min(1));
        }
        for separator in *b"-^." {
            if let Some(order) = marker(&mut a, &mut b, separator) {
                return order;
            }
        }

        let is_digit = |byte: u8| byte.is_ascii_digit();
        let numeric = [a, b].map(|text| text.first().is_some_and(u8::is_ascii_digit));
        let order = if numeric[0] || numeric[1] {
            let (x, y) = (take(&mut a, is_digit), take(&mut b, is_digit));
            let (short_x, short_y) = (trim(x, |byte| byte == b'0'), trim(y, |byte| byte == b'0'));
            (numeric[0].cmp(&numeric[1]))
                .then(short_x.len().cmp(&short_y.len()))
                .then(short_x.cmp(short_y))
        } else {
            let is_letter = |byte: u8| byte.is_ascii_alphabetic();
            take(&mut a, is_letter).cmp(take(&mut b, is_letter))
        };
        if order.is_ne() {
            return order;
        }
    }
}

fn is_part(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"~-^.".contains(&byte)
}

/// Decides if one side only starts with `mark`, which makes it the older one, and otherwise
/// takes the mark off both.
fn marker(a: &mut &[u8], b: &mut &[u8], mark: u8) -> Option<Ordering> {
    match (a.strip_prefix(&[mark]), b.strip_prefix(&[mark])) {
        (Some(rest_a), Some(rest_b)) => {
            (*a, *b) = (rest_a, rest_b);
            None
        }
        (None, None) => None,
        (Some(_), None) => Some(Ordering::Less),
        (None, Some(_)) => Some(Ordering::Greater),
    }
}

fn take<'a>(text: &mut &'a [u8], wanted: impl Fn(u8) -> bool) -> &'a [u8] {
    let end = text.iter().position(|&byte| !wanted(byte)).unwrap_or(text.len());
    let (taken, rest) = text.split_at(end);
    *text = rest;
    taken
}

fn trim(mut text: &[u8], unwanted: impl Fn(u8) -> bool) -> &[u8] {
    take(&mut text, unwanted);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The examples of the specification, and what bootloaders meet, from old to new.
    #[test]
    fn puts_versions_in_order() {
        for ordered in [
            &["~1", "", "1"][..],
            &[
                "122.1",
                "123~rc1-1",
                "123",
                "123-a",
                "123-a.1",
                "123-1",
                "123-1.1",
                "123^post1",
                "123.a-1",
                "123.1-1",
                "123a-1",
                "124-1",
            ],
            &[
                "6.9.12",
                "6.10~rc1",
                "6.10",
                "6.10.1",
                "6.18.2-arch1-1",
                "6.18.2-arch1-2",
                "6.18.10",
            ],
            &["9", "10", "42", "141", "142"],
            &["a", "ab", "b", "1"],
        ] {
            for (i, a) in ordered.iter().enumerate() {
                for (j, b) in ordered.iter().enumerate() {
                    assert_eq!(compare(a, b), i.cmp(&j), "{a:?} against {b:?}");
                }
            }
        }
    }

    #[test]
    fn finds_equal_versions_equal() {
        for (a, b) in [("0042", "42"), ("1_2", "1+2"), ("", ""), ("1.0", "1.00")] {
            assert_eq!(compare(a, b), Ordering::Equal, "{a:?} against {b:?}");
        }
    }
}
