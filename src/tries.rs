//! Counting boots in the name of an entry's file.

use alloc::{
    format,
    string::{String, ToString},
};

/// How often an entry was tried, and how many tries it has left until a boot is confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tries {
    /// The tries that are left. An entry without any is only started when nothing else is
    /// there, or when it's asked for by name.
    pub left: u32,
    /// The tries that were taken.
    pub done: u32,
}

impl Tries {
    /// The counts once a try is taken.
    pub fn taken(self) -> Tries {
        Tries { left: self.left.saturating_sub(1), done: self.done.saturating_add(1) }
    }
}

/// The name of an entry's file, with the count of its tries taken apart.
///
/// `nixos+3-1.conf` is the entry `nixos.conf` with three tries left after one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileName {
    stem: String,
    suffix: String,
    /// The tries, if the name counts them.
    pub tries: Option<Tries>,
}

impl FileName {
    /// Takes `file` apart if it ends in `suffix`, in whatever case.
    pub fn parse(file: &str, suffix: &str) -> Option<FileName> {
        let end = file.len().checked_sub(suffix.len())?;
        let (stem, own_suffix) = file.split_at_checked(end)?;
        if stem.is_empty() || !own_suffix.eq_ignore_ascii_case(suffix) {
            return None;
        }
        let counted = stem.rsplit_once('+').and_then(|(name, count)| {
            let (left, done) = count.split_once('-').unwrap_or((count, "0"));
            Some((name, Tries { left: number(left)?, done: number(done)? }))
        });
        let (stem, tries) = match counted {
            Some((name, tries)) => (name, Some(tries)),
            None => (stem, None),
        };
        Some(FileName { stem: stem.to_string(), suffix: own_suffix.to_string(), tries })
    }

    /// What identifies the entry: the name in small letters, without the count.
    pub fn id(&self) -> String {
        format!("{}{}", self.stem, self.suffix).to_lowercase()
    }

    /// The same file once a try is taken. `None` if it counts none.
    pub fn taken(&self) -> Option<FileName> {
        Some(FileName { tries: Some(self.tries?.taken()), ..self.clone() })
    }
}

impl core::fmt::Display for FileName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.stem)?;
        if let Some(Tries { left, done }) = self.tries {
            write!(f, "+{left}")?;
            if done > 0 {
                write!(f, "-{done}")?;
            }
        }
        f.write_str(&self.suffix)
    }
}

/// Digits only: `parse` would take a sign as well.
fn number(text: &str) -> Option<u32> {
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    text.parse().ok().filter(|&value| digits && value <= i32::MAX as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(file: &str) -> FileName {
        FileName::parse(file, ".conf").unwrap()
    }

    #[test]
    fn counts_down_to_zero_and_stays_there() {
        let mut name = parse("Foo+2.conf");
        let mut names = alloc::vec![name.to_string()];
        for _ in 0..3 {
            name = name.taken().unwrap();
            assert_eq!(name.id(), "foo.conf");
            names.push(name.to_string());
        }
        assert_eq!(names, ["Foo+2.conf", "Foo+1-1.conf", "Foo+0-2.conf", "Foo+0-3.conf"]);
    }

    #[test]
    fn leaves_other_names_whole() {
        for file in [
            "a.conf",
            "a+b.conf",
            "a+1-.conf",
            "a++.conf",
            "a+1x.conf",
            "a+-1.conf",
            "a+99999999999.conf",
        ] {
            let name = parse(file);
            assert_eq!(name.tries, None, "{file}");
            assert_eq!(name.to_string(), file);
            assert_eq!(name.id(), file);
            assert_eq!(name.taken(), None);
        }
        assert_eq!(parse("gtk+-3+1.conf").id(), "gtk+-3.conf");
    }

    #[test]
    fn wants_the_suffix() {
        assert_eq!(FileName::parse(".conf", ".conf"), None);
        assert_eq!(FileName::parse("a.txt", ".conf"), None);
        assert_eq!(FileName::parse("é", ".conf"), None);
        assert_eq!(FileName::parse("A.CONF", ".conf").unwrap().id(), "a.conf");
    }
}
