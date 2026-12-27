//! Unified kernel images: a kernel, its initrd, its command line and the name of its system in
//! one EFI program.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use crate::{Entry, FileName, Kind, entry::starts_with, text::pairs};

/// How much of a file [`sections`] has to see. The headers of an EFI program are smaller.
pub const HEADERS: usize = 16 << 10;

/// Where a section of an EFI program is in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    name: [u8; 8],
    /// The place of its first byte in the file.
    pub offset: u32,
    /// Its bytes.
    pub size: u32,
}

impl Section {
    /// Whether it has this name.
    pub fn is(&self, name: &str) -> bool {
        self.name.iter().copied().eq(name.bytes().chain(core::iter::repeat(0)).take(8))
    }
}

/// The sections of an EFI program, from the first bytes of its file. `None` if it is none.
pub fn sections(file: &[u8]) -> Option<Vec<Section>> {
    let half = |at: usize| Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?));
    let word = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    if file.get(..2)? != b"MZ" {
        return None;
    }
    let header = word(0x3c)? as usize;
    if file.get(header..header.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let count = half(header + 6)? as usize;
    let table = header + 24 + half(header + 20)? as usize;
    (0..count)
        .map(|index| {
            let at = table + index * 40;
            Some(Section {
                name: file.get(at..at + 8)?.try_into().ok()?,
                offset: word(at + 20)?,
                // The size in memory, unless the file ends before.
                size: word(at + 8)?.min(word(at + 16)?),
            })
        })
        .collect()
}

/// The entries of the image `file` in `directory`, one for each of its profiles. `read` gets
/// the text in a section.
pub fn entries(
    file: &str,
    directory: &str,
    sections: &[Section],
    mut read: impl FnMut(Section) -> Option<String>,
) -> Vec<Entry> {
    let reserved = file.starts_with('.') || starts_with(file, "auto-");
    let Some(name) = FileName::parse(file, ".efi").filter(|_| !reserved) else {
        return Vec::new();
    };
    // Sections before the first profile are in all of them, unless one has its own.
    let mut parts = sections.split_inclusive(|section| section.is(".profile")).peekable();
    let mut profiles: Vec<(Option<Section>, &[Section])> = Vec::new();
    let base = parts.next().unwrap_or_default();
    let mut marker = base.last().copied().filter(|section| section.is(".profile"));
    if marker.is_none() {
        profiles.push((None, &[]));
    }
    while let Some(start) = marker {
        let own = parts.next().unwrap_or_default();
        profiles.push((Some(start), own));
        marker = own.last().copied().filter(|section| section.is(".profile"));
    }

    let mut entries: Vec<Entry> = Vec::new();
    for (number, (profile, own)) in (0..).zip(profiles) {
        let mut text = |name: &str| {
            let find = |sections: &[Section]| sections.iter().copied().find(|s| s.is(name));
            find(own).or_else(|| find(base)).and_then(&mut read)
        };
        let Some(system) = text(".osrel").as_deref().and_then(System::parse) else {
            continue;
        };
        let options = text(".cmdline").map(|options| {
            options.trim_matches(|c: char| c <= ' ').replace(|c: char| c < ' ', " ")
        });
        let about = profile.and_then(&mut read).unwrap_or_default();
        let field =
            |name| pairs(&about, &['=']).find(|(key, _)| *key == name).map(|(_, value)| value);

        let title = match (field("TITLE").or(field("ID")), number) {
            (Some(profile), _) if number > 0 || field("TITLE").is_some() => {
                format!("{} ({profile})", system.name)
            }
            (None, 1..) => format!("{} (Profile {})", system.name, number + 1),
            _ => system.name,
        };
        let confirm = field("CONFIRM").filter(|text| !text.is_empty()).map(ToString::to_string);
        // One that has to be confirmed can't start by itself, unless there's no other.
        let has_default = entries.iter().any(|entry| entry.default_profile);
        let default_profile = !has_default && (number == 0 || confirm.is_none());
        let image_id = name.id();
        let id = match (number, field("ID")) {
            (0, _) => image_id.clone(),
            (_, Some(profile)) => format!("{image_id}@{}", profile.to_lowercase()),
            _ => format!("{image_id}@{number}"),
        };
        entries.push(Entry {
            image_id: (number > 0).then_some(image_id),
            options,
            title: Some(title),
            version: system.version,
            sort_key: system.sort_key,
            profile: number,
            default_profile,
            confirm,
            tries: name.tries,
            ..Entry::new(id, Kind::BundledUki, format!("{directory}\\{file}"))
        });
    }
    entries
}

/// What `os-release` says about a system.
struct System {
    name: String,
    version: Option<String>,
    sort_key: Option<String>,
}

impl System {
    fn parse(text: &str) -> Option<System> {
        let first = |keys: &[&str]| {
            keys.iter().find_map(|key| {
                let (_, value) = pairs(text, &['=']).filter(|(name, _)| name == key).last()?;
                Some(value.to_string())
            })
        };
        Some(System {
            name: first(&["PRETTY_NAME", "IMAGE_ID", "NAME", "ID"])?,
            version: first(&["IMAGE_VERSION", "VERSION", "VERSION_ID", "BUILD_ID"]),
            sort_key: first(&["IMAGE_ID", "ID"]),
        })
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    /// An EFI program with these sections, their contents one after the other behind the headers.
    pub(crate) fn program(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut file = vec![0; 0x40 + 24 + 40 * parts.len()];
        file[..2].copy_from_slice(b"MZ");
        file[0x3c] = 0x40;
        file[0x40..0x44].copy_from_slice(b"PE\0\0");
        file[0x46] = parts.len() as u8;
        for (index, (name, text)) in parts.iter().enumerate() {
            let at = 0x40 + 24 + 40 * index;
            let offset = file.len() as u32;
            file[at..at + name.len()].copy_from_slice(name.as_bytes());
            file[at + 8..at + 12].copy_from_slice(&(text.len() as u32).to_le_bytes());
            file[at + 16..at + 20].copy_from_slice(&512u32.to_le_bytes());
            file[at + 20..at + 24].copy_from_slice(&offset.to_le_bytes());
            file.extend_from_slice(text.as_bytes());
        }
        file
    }

    fn found(name: &str, parts: &[(&str, &str)]) -> Vec<Entry> {
        let file = program(parts);
        entries(name, "\\EFI\\Linux", &sections(&file).unwrap(), |section| {
            let start = section.offset as usize;
            String::from_utf8(file[start..start + section.size as usize].to_vec()).ok()
        })
    }

    const FEDORA: &str = "ID=fedora\nPRETTY_NAME=\"Fedora Linux 45\"\nVERSION_ID=45\n";

    #[test]
    fn describes_an_image_by_its_os_release() {
        let entries = found(
            "Fedora-45+2.efi",
            &[(".text", "code"), (".osrel", FEDORA), (".cmdline", "root=/dev/sda1\nquiet \n\0")],
        );
        let [entry] = entries.as_slice() else { panic!("{entries:?}") };
        assert_eq!(entry.id, "fedora-45.efi");
        assert_eq!(entry.program, "\\EFI\\Linux\\Fedora-45+2.efi");
        assert_eq!(entry.title.as_deref(), Some("Fedora Linux 45"));
        assert_eq!(entry.version.as_deref(), Some("45"));
        assert_eq!(entry.sort_key.as_deref(), Some("fedora"));
        assert_eq!(entry.options.as_deref(), Some("root=/dev/sda1 quiet"));
        assert_eq!(entry.tries.unwrap().left, 2);
        assert!(entry.default_profile);
    }

    #[test]
    fn makes_an_entry_of_each_profile() {
        let entries = found(
            "os.efi",
            &[
                (".osrel", FEDORA),
                (".cmdline", "quiet"),
                (".profile", "ID=main"),
                (".profile", "ID=Reset\nTITLE=Factory reset\nCONFIRM=This erases everything."),
                (".cmdline", "reset"),
                (".profile", ""),
            ],
        );
        let shown: Vec<_> = entries
            .iter()
            .map(|entry| {
                (
                    entry.id.as_str(),
                    entry.title.as_deref().unwrap(),
                    entry.options.as_deref().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("os.efi", "Fedora Linux 45", "quiet"),
                ("os.efi@reset", "Fedora Linux 45 (Factory reset)", "reset"),
                ("os.efi@2", "Fedora Linux 45 (Profile 3)", "quiet"),
            ]
        );
        assert_eq!(entries[1].confirm.as_deref(), Some("This erases everything."));
        assert_eq!(
            entries.iter().map(|entry| entry.default_profile).collect::<Vec<_>>(),
            [true, false, false]
        );
    }

    #[test]
    fn refuses_what_is_no_image() {
        assert_eq!(sections(b""), None);
        assert_eq!(sections(b"MZ"), None);
        assert_eq!(sections(&[0; 4096]), None);
        let mut broken = program(&[(".osrel", FEDORA)]);
        broken[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(sections(&broken), None);
        let whole = program(&[(".osrel", FEDORA)]);
        for end in 0..whole.len() {
            let _ = sections(&whole[..end]);
        }
        assert!(found("a.efi", &[(".text", "")]).is_empty());
        assert!(found("a.exe", &[(".osrel", FEDORA)]).is_empty());
    }
}
