//! Which systems were started last, so that the menu can show them first.

use alloc::vec::Vec;

use crate::{Blake2b, Entry, entry::System};

/// Stands for a system, whichever of its versions there are.
type Mark = [u8; 8];

/// The systems that were started, from the latest on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent(Vec<Mark>);

impl Recent {
    /// The most that it remembers.
    const MOST: usize = 16;

    /// Reads what [`Recent::bytes`] gave.
    pub fn parse(bytes: &[u8]) -> Recent {
        Recent(bytes.as_chunks().0.iter().copied().take(Recent::MOST).collect())
    }

    /// What to keep until the next start.
    pub fn bytes(&self) -> &[u8] {
        self.0.as_flattened()
    }

    /// Puts the system of `entry` first. False if that changes nothing, as with a system that
    /// was the last one already. Tools don't count.
    pub fn add(&mut self, entry: &Entry) -> bool {
        let mark = mark(entry);
        if entry.is_tool() || self.0.first() == Some(&mark) {
            return false;
        }
        self.0.retain(|other| *other != mark);
        self.0.insert(0, mark);
        self.0.truncate(Recent::MOST);
        true
    }

    /// The place of the system of `entry`. Those that were never started share the last one.
    pub fn place(&self, entry: &Entry) -> usize {
        let mark = mark(entry);
        self.0.iter().position(|other| *other == mark).unwrap_or(self.0.len())
    }
}

fn mark(entry: &Entry) -> Mark {
    let System { name, sort_key, machine_id, has_kernel, id } = entry.system();
    let kernel = if has_kernel { "kernel" } else { "" };
    let mut hash = Blake2b::default();
    for part in [Some(name), sort_key, machine_id, Some(kernel), id] {
        hash.update(part.unwrap_or_default().as_bytes());
        hash.update(&[0]);
    }
    let hash = hash.finish();
    core::array::from_fn(|at| hash[at])
}

#[cfg(test)]
mod tests {
    use alloc::format;

    use super::*;
    use crate::Kind;

    fn generation(number: u32) -> Entry {
        let text = format!("title NixOS (Generation {number})\nsort-key nixos\nlinux /{number}");
        Entry::parse(&format!("nixos-{number}.conf"), &text, "x64").unwrap()
    }

    #[test]
    fn has_the_latest_first() {
        let windows = Entry::new("auto-windows", Kind::Windows, "\\bootmgfw.efi");
        let other = Entry::new("auto-windows-2", Kind::Windows, "\\bootmgfw.efi");
        let mut recent = Recent::default();
        assert!(recent.add(&windows));
        assert!(recent.add(&generation(1)));
        assert!(!recent.add(&generation(2)), "it's the same system");
        let places = |recent: &Recent| [&generation(3), &windows, &other].map(|e| recent.place(e));
        assert_eq!(places(&recent), [0, 1, 2]);
        assert!(recent.add(&windows));
        assert_eq!(places(&Recent::parse(recent.bytes())), [1, 0, 2]);
        assert!(!recent.add(&Entry::new("shell", Kind::Shell, "\\shellx64.efi")));
    }

    #[test]
    fn forgets_what_is_too_long_ago() {
        let mut recent = Recent::default();
        for number in 0..100 {
            recent.add(&Entry::new(format!("{number}"), Kind::Windows, ""));
        }
        assert_eq!(recent.bytes().len(), Recent::MOST * 8);
        assert_eq!(Recent::parse(&[7; 1003]).bytes().len(), Recent::MOST * 8);
        assert_eq!(recent.place(&Entry::new("99", Kind::Windows, "")), 0);
        assert_eq!(recent.place(&Entry::new("1", Kind::Windows, "")), Recent::MOST);
    }
}
