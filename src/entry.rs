//! Boot entries: the files in `loader/entries`, and what the menu shows of them.

use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use crate::{FileName, Tries, text::pairs};

/// What an entry starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A kernel, with its initrds and command line. `linux` in the file.
    Linux,
    /// A unified kernel image that a file names with `uki`.
    Uki,
    /// A unified kernel image in `EFI/Linux`, which needs no file.
    BundledUki,
    /// Any EFI program. `efi` in the file.
    Efi,
    /// Windows, found by itself.
    Windows,
    /// macOS, found by itself.
    MacOs,
    /// The EFI shell, found by itself.
    Shell,
    /// The loader at the path for removable disks, found by itself.
    Fallback,
    /// The firmware's own setup.
    Firmware,
    /// Restarts the machine.
    Reboot,
    /// Turns the machine off.
    PowerOff,
}

impl Kind {
    /// Whether it may be started without anyone having asked for it.
    pub fn starts_by_itself(self) -> bool {
        matches!(self, Kind::Linux | Kind::Uki | Kind::BundledUki | Kind::Efi)
    }

    /// Whether it's an operating system or may lead to one.
    pub fn is_system(self) -> bool {
        self.starts_by_itself() || matches!(self, Kind::Windows | Kind::MacOs | Kind::Fallback)
    }

    /// Whether it's a kernel that takes Linux's random seed.
    pub fn is_linux(self) -> bool {
        matches!(self, Kind::Linux | Kind::Uki | Kind::BundledUki)
    }

    /// Whether it's a program on a disk. The others are something surtr does itself.
    pub fn is_program(self) -> bool {
        !matches!(self, Kind::Firmware | Kind::Reboot | Kind::PowerOff)
    }

    /// The letter that goes to such an entry in the menu, as in systemd-boot.
    pub fn letter(self) -> Option<char> {
        match self {
            Kind::Linux | Kind::Uki | Kind::BundledUki => Some('l'),
            Kind::Windows => Some('w'),
            Kind::MacOs => Some('a'),
            Kind::Shell => Some('s'),
            _ => None,
        }
    }
}

/// One thing that can be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// What names it in `loader.conf`, in `bootctl` and in the EFI variables: the name of its
    /// file in small letters, without a count of tries.
    pub id: String,
    /// The id without the profile that it picks of a unified kernel image.
    pub image_id: Option<String>,
    /// What it starts.
    pub kind: Kind,
    /// The path of the program from the root of its partition, with backslashes.
    pub program: String,
    /// The paths of the initrds, in the order in which the kernel gets them.
    pub initrds: Vec<String>,
    /// The path of a device tree for the kernel.
    pub devicetree: Option<String>,
    /// The command line. For a unified kernel image, the one inside it.
    pub options: Option<String>,
    /// The name for people.
    pub title: Option<String>,
    /// The version, by which entries with the same sort key are in order.
    pub version: Option<String>,
    /// Entries are in order of this first.
    pub sort_key: Option<String>,
    /// The installation that wrote the entry.
    pub machine_id: Option<String>,
    /// The profile of a unified kernel image. The first is 0.
    pub profile: u32,
    /// Whether it's the profile that its image starts with by itself.
    pub default_profile: bool,
    /// What to ask before it's started.
    pub confirm: Option<String>,
    /// The tries, if the file counts them.
    pub tries: Option<Tries>,
    /// Set by a loader that could not take a try, for instance because the file system can't be
    /// written. [`choose`](crate::choose) passes the entry over.
    pub passed_over: bool,
}

/// Why a file is no entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// The name does not end in `.conf`, or it's one that surtr gives itself.
    Name,
    /// The file names nothing to start.
    NoProgram,
    /// The file names several kinds of programs.
    Conflicting,
    /// The entry is for another architecture.
    OtherArchitecture,
}

impl core::fmt::Display for Invalid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Invalid::Name => "the name of the file is not that of an entry",
            Invalid::NoProgram => "the file names nothing to start",
            Invalid::Conflicting => "the file names several kinds of programs",
            Invalid::OtherArchitecture => "the entry is for another architecture",
        })
    }
}

impl core::error::Error for Invalid {}

/// What the menu shows of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label<'a> {
    /// The name, which several versions of a system share.
    pub name: &'a str,
    /// The kernel that it runs on, if that isn't its usual one. Only Epitaph's entries say so.
    pub kernel: Option<&'a str>,
    /// What tells this entry from the others of the name.
    pub detail: Option<&'a str>,
}

/// What the versions of a system share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct System<'a> {
    pub name: &'a str,
    pub sort_key: Option<&'a str>,
    pub machine_id: Option<&'a str>,
    /// Whether it runs on a kernel that isn't its usual one.
    pub has_kernel: bool,
    /// The id of an entry that has no versions.
    pub id: Option<&'a str>,
}

impl Entry {
    /// An entry that starts `program`, with nothing else known about it.
    pub fn new(id: impl Into<String>, kind: Kind, program: impl Into<String>) -> Entry {
        Entry {
            id: id.into(),
            image_id: None,
            kind,
            program: program.into(),
            initrds: Vec::new(),
            devicetree: None,
            options: None,
            title: None,
            version: None,
            sort_key: None,
            machine_id: None,
            profile: 0,
            default_profile: false,
            confirm: None,
            tries: None,
            passed_over: false,
        }
    }

    /// Reads the file of the name `file` in `loader/entries`. `architecture` is that of the
    /// machine as the files write it, `x64` or `aa64`.
    pub fn parse(file: &str, text: &str, architecture: &str) -> Result<Entry, Invalid> {
        let reserved = file.starts_with('.') || starts_with(file, "auto-");
        let name = FileName::parse(file, ".conf").filter(|_| !reserved).ok_or(Invalid::Name)?;
        let mut program = None;
        let mut entry = Entry { tries: name.tries, ..Entry::new(name.id(), Kind::Linux, "") };
        for (key, value) in pairs(text, &[' ', '\t']) {
            match key {
                "title" => entry.title = Some(value.to_string()),
                "version" => entry.version = Some(value.to_string()),
                "sort-key" => entry.sort_key = Some(value.to_string()),
                "machine-id" => entry.machine_id = Some(value.to_string()),
                "linux" | "uki" | "efi" => {
                    let kind = match key {
                        "linux" => Kind::Linux,
                        "uki" => Kind::Uki,
                        _ => Kind::Efi,
                    };
                    if program.is_some() && entry.kind != kind {
                        return Err(Invalid::Conflicting);
                    }
                    entry.kind = kind;
                    program = Some(path(value));
                }
                "initrd" => entry.initrds.push(path(value)),
                "devicetree" => entry.devicetree = Some(path(value)),
                "options" => match &mut entry.options {
                    Some(options) => {
                        options.push(' ');
                        options.push_str(value);
                    }
                    None => entry.options = Some(value.to_string()),
                },
                "profile" => entry.profile = value.parse().unwrap_or(entry.profile),
                "architecture" if !value.eq_ignore_ascii_case(architecture) => {
                    return Err(Invalid::OtherArchitecture);
                }
                _ => {}
            }
        }
        entry.program = program.ok_or(Invalid::NoProgram)?;
        // An entry file names the profile it wants, so it may be started by itself.
        entry.default_profile = true;
        Ok(entry)
    }

    /// Whether it's a tool and not a system. An entry file can name either, so the program tells:
    /// memtest86, the EFI shell and netboot.xyz are what distributions offer to add.
    pub fn is_tool(&self) -> bool {
        const TOOLS: [&str; 3] = ["memtest", "shell", "netboot"];
        let file = self.program.rsplit('\\').next().unwrap_or_default();
        match self.kind {
            Kind::Linux | Kind::Efi => TOOLS.iter().any(|tool| starts_with(file, tool)),
            kind => !kind.is_system(),
        }
    }

    /// The system that this is a version of. Entries are versions of one system if the same
    /// installation wrote them under the same name.
    pub(crate) fn system(&self) -> System<'_> {
        let Label { name, kernel, .. } = self.label();
        System {
            name,
            sort_key: self.sort_key.as_deref(),
            machine_id: self.machine_id.as_deref(),
            has_kernel: kernel.is_some(),
            id: (!self.kind.is_linux()).then_some(&self.id),
        }
    }

    /// The name and what tells it from the others of that name. Systems that keep several
    /// versions often put the version in parentheses behind the title.
    ///
    /// Epitaph runs other systems, and puts their whole title there: `Epitaph 0.277.1 (NixOS
    /// (Generation 42))` is NixOS on the kernel `Epitaph 0.277.1`.
    pub fn label(&self) -> Label<'_> {
        let version = self.version.as_deref();
        let Some(title) = self.title.as_deref().filter(|title| !title.is_empty()) else {
            return Label { name: &self.id, kernel: None, detail: version };
        };
        let split = |title| match in_parentheses(title) {
            Some((name, detail)) => (name, Some(detail)),
            None => (title, None),
        };
        match split(title) {
            (kernel, Some(system)) if kernel.split(' ').next() == Some("Epitaph") => {
                let (name, detail) = split(system);
                Label { name, kernel: Some(kernel), detail: detail.or(version) }
            }
            (name, detail) => Label { name, kernel: None, detail: detail.or(version) },
        }
    }
}

/// A path as the firmware takes it.
pub(crate) fn path(value: &str) -> String {
    let mut path = String::with_capacity(value.len() + 1);
    for part in value.split(['/', '\\']).filter(|part| !part.is_empty()) {
        path.push('\\');
        path.push_str(part);
    }
    path
}

pub(crate) fn starts_with(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

/// `NixOS (Generation 42 (Yarara))` as `NixOS` and `Generation 42 (Yarara)`.
fn in_parentheses(title: &str) -> Option<(&str, &str)> {
    let inner = title.strip_suffix(')')?;
    let mut depth = 1;
    let open = inner.rfind(|character| {
        match character {
            ')' => depth += 1,
            '(' => depth -= 1,
            _ => {}
        }
        depth == 0
    })?;
    let (name, detail) = (title[..open].trim_end(), inner[open + 1..].trim());
    (!name.is_empty() && !detail.is_empty()).then_some((name, detail))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As NixOS writes it.
    const NIXOS: &str =
        "title NixOS (Generation 142 26.05.20261224.a1b2c3d (Yarara), built on 2026-12-24)
version 142
linux /EFI/nixos/kernel.efi
initrd /EFI/nixos/initrd.efi
initrd //EFI/nixos\\extra.efi
options init=/nix/store/abc/init loglevel=4
options quiet
machine-id 0123456789abcdef
sort-key nixos";

    #[test]
    fn reads_an_entry_of_nixos() {
        let entry = Entry::parse("NixOS-Abc+3-1.conf", NIXOS, "x64").unwrap();
        assert_eq!(entry.id, "nixos-abc.conf");
        assert_eq!(entry.kind, Kind::Linux);
        assert_eq!(entry.program, "\\EFI\\nixos\\kernel.efi");
        assert_eq!(entry.initrds, ["\\EFI\\nixos\\initrd.efi", "\\EFI\\nixos\\extra.efi"]);
        assert_eq!(entry.options.as_deref(), Some("init=/nix/store/abc/init loglevel=4 quiet"));
        assert_eq!(entry.sort_key.as_deref(), Some("nixos"));
        assert_eq!(entry.tries, Some(Tries { left: 3, done: 1 }));
        assert_eq!(
            entry.label(),
            Label {
                name: "NixOS",
                kernel: None,
                detail: Some("Generation 142 26.05.20261224.a1b2c3d (Yarara), built on 2026-12-24")
            }
        );
    }

    #[test]
    fn refuses_what_is_no_entry() {
        let parse = |file, text| Entry::parse(file, text, "aa64");
        assert_eq!(parse("a.txt", NIXOS), Err(Invalid::Name));
        assert_eq!(parse(".a.conf", NIXOS), Err(Invalid::Name));
        assert_eq!(parse("Auto-windows.conf", NIXOS), Err(Invalid::Name));
        assert_eq!(parse("a.conf", "title Nothing"), Err(Invalid::NoProgram));
        assert_eq!(parse("a.conf", "linux /a\nefi /b"), Err(Invalid::Conflicting));
        assert_eq!(parse("a.conf", "linux /a\narchitecture x64"), Err(Invalid::OtherArchitecture));
        assert!(parse("a.conf", "linux /a\nlinux /b\narchitecture AA64").is_ok());
    }

    #[test]
    fn tells_tools_from_systems() {
        for (kind, program, is_tool) in [
            (Kind::Efi, "\\EFI\\memtest86\\memtest86.efi", true),
            (Kind::Linux, "\\MemTest86+\\memtest.bin", true),
            (Kind::Efi, "\\shellx64.efi", true),
            (Kind::Efi, "\\EFI\\netbootxyz\\netboot.xyz.efi", true),
            (Kind::Efi, "\\EFI\\Microsoft\\Boot\\bootmgfw.efi", false),
            (Kind::Linux, "\\EFI\\shell\\vmlinuz", false),
            (Kind::Windows, "", false),
            (Kind::Firmware, "", true),
        ] {
            assert_eq!(Entry::new("id", kind, program).is_tool(), is_tool, "{program}");
        }
    }

    #[test]
    fn splits_the_label_off_the_title() {
        for (title, version, name, detail) in [
            ("Arch Linux", Some("6.18.2-arch1-1"), "Arch Linux", Some("6.18.2-arch1-1")),
            ("NixOS (gaming) (Generation 7)", Some("7"), "NixOS (gaming)", Some("Generation 7")),
            ("(only)", None, "(only)", None),
            ("Odd)", None, "Odd)", None),
            ("Empty ()", None, "Empty ()", None),
        ] {
            let mut entry = Entry::new("id.conf", Kind::Linux, "");
            entry.title = Some(title.into());
            entry.version = version.map(Into::into);
            assert_eq!(entry.label(), Label { name, kernel: None, detail }, "{title}");
        }
        let nameless = Entry::new("id.conf", Kind::Linux, "");
        assert_eq!(nameless.label(), Label { name: "id.conf", kernel: None, detail: None });
    }

    #[test]
    fn tells_epitaph_from_the_system_that_runs_on_it() {
        for (title, name, kernel, detail) in [
            (
                "Epitaph 0.277.1 (NixOS (Generation 42 (Yarara), built on 2026-12-24))",
                "NixOS",
                Some("Epitaph 0.277.1"),
                Some("Generation 42 (Yarara), built on 2026-12-24"),
            ),
            ("Epitaph (Arch Linux)", "Arch Linux", Some("Epitaph"), Some("42")),
            ("Epitaph loader", "Epitaph loader", None, Some("42")),
        ] {
            let mut entry = Entry::new("id.conf", Kind::Linux, "");
            entry.title = Some(title.into());
            entry.version = Some("42".into());
            assert_eq!(entry.label(), Label { name, kernel, detail }, "{title}");
        }
    }
}
