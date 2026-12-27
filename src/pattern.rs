//! Shell patterns, for `default` and `preferred`.

/// Whether all of `text` matches `pattern`, where `*` stands for any characters, `?` for one,
/// `[a-z]` for one of a set and `\` takes the meaning from the character after it.
pub fn matches(pattern: &str, text: &str) -> bool {
    let (mut pattern, mut text) = (pattern, text);
    // Where to go on after a mismatch: behind the last star, one more character into the text.
    let mut retry: Option<(&str, &str)> = None;
    loop {
        if let Some(rest) = pattern.strip_prefix('*') {
            pattern = rest;
            retry = Some((rest, text));
            continue;
        }
        let mut characters = text.chars();
        match characters.next() {
            None if pattern.is_empty() => return true,
            None => return false,
            Some(character) => {
                if let Some(rest) = one(pattern, character) {
                    pattern = rest;
                    text = characters.as_str();
                    continue;
                }
            }
        }
        let Some((after_star, from)) = retry else {
            return false;
        };
        let mut skipped = from.chars();
        skipped.next();
        pattern = after_star;
        text = skipped.as_str();
        retry = Some((after_star, text));
    }
}

/// The rest of `pattern` if its first element matches `character`.
fn one(pattern: &str, character: char) -> Option<&str> {
    let mut rest = pattern.chars();
    let matched = match rest.next()? {
        '?' => true,
        '[' => match set(rest.as_str(), character) {
            Some((matched, after)) => return matched.then_some(after),
            // Without its end it is a bracket like any other character.
            None => character == '[',
        },
        '\\' => rest.next()? == character,
        literal => literal == character,
    };
    matched.then_some(rest.as_str())
}

/// Whether the set behind a `[` has `character`, and what comes after its `]`.
fn set(pattern: &str, character: char) -> Option<(bool, &str)> {
    let mut rest = pattern.chars();
    let mut found = false;
    let mut first = true;
    loop {
        let mut low = rest.next()?;
        if low == ']' && !first {
            return Some((found, rest.as_str()));
        }
        first = false;
        if low == '\\' {
            low = rest.next()?;
        }
        let mut high = low;
        let mut ahead = rest.clone();
        if ahead.next() == Some('-') && ahead.clone().next().is_some_and(|end| end != ']') {
            high = ahead.next()?;
            if high == '\\' {
                high = ahead.next()?;
            }
            rest = ahead;
        }
        found |= (low..=high).contains(&character);
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn matches_like_a_shell() {
        for (pattern, text) in [
            ("nixos-*", "nixos-42.conf"),
            ("*", ""),
            ("*.conf", "a.conf.conf"),
            ("a?c", "abc"),
            ("a*b*c", "aXXbYYbZZc"),
            ("gen-[0-9].conf", "gen-7.conf"),
            ("[]x]", "]"),
            ("[a\\-z]", "-"),
            ("[a-]", "-"),
            ("a\\*", "a*"),
            ("[open", "[open"),
            ("ünï*", "ünïcode"),
        ] {
            assert!(matches(pattern, text), "{pattern} should match {text}");
        }
        for (pattern, text) in [
            ("nixos-*", "arch.conf"),
            ("a?c", "ac"),
            ("a\\*", "ab"),
            ("[0-9]", "a"),
            ("[0-9]", ""),
            ("", "a"),
            ("a", ""),
            ("*a", "ab"),
        ] {
            assert!(!matches(pattern, text), "{pattern} should not match {text}");
        }
    }
}
