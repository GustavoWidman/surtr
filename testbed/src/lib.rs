//! What the programs of the testbed share.

pub mod disk;
pub mod machine;

use surtr::{Entry, Kind, draw::Canvas, order};

/// The entries of a machine with a few generations of NixOS and with Windows.
pub fn entries() -> Vec<Entry> {
    let nixos = |generation: u32| {
        let day = generation - 118;
        let text = format!(
            "title NixOS (Generation {generation} 26.05.20261220.8c50a71, built on 2026-12-{day:02})\n\
             version {generation}\nsort-key nixos\nlinux /EFI/nixos/kernel.efi\n\
             initrd /EFI/nixos/initrd.efi\n\
             options init=/nix/store/8jxk2c5qz1k6n3v4w7y9b0d2f5g8h1j4-nixos-system-oracle-1-26.05/init \
             console=tty0 console=ttyS0,115200 root=fstab loglevel=4 lsm=landlock,yama,bpf\n\
             machine-id b2b0c1d2e3f405162738495a6b7c8d9e"
        );
        let tries = if generation == 141 { "+0-3" } else { "" };
        Entry::parse(&format!("nixos-{generation}{tries}.conf"), &text, "x64").unwrap()
    };
    let mut entries: Vec<Entry> = (129..=142).map(nixos).collect();
    let epitaph = "title Epitaph 0.277.1 (NixOS (Generation 142 26.05.20261220.8c50a71, built on \
                   2026-12-24))\nversion 142\nsort-key nixos-epitaph\nlinux /EFI/epitaph/loader.efi";
    entries.push(Entry::parse("epitaph-142.conf", epitaph, "x64").unwrap());
    entries.sort_by(order);
    for (id, kind, title) in [
        ("auto-windows", Kind::Windows, "Windows 11"),
        ("auto-reboot-to-firmware-setup", Kind::Firmware, "firmware setup"),
    ] {
        entries.push(Entry { title: Some(title.into()), ..Entry::new(id, kind, "") });
    }
    entries
}

/// The bytes of a picture, three for each pixel.
pub fn rgb(canvas: &Canvas) -> Vec<u8> {
    let bytes = |pixel: &u32| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8];
    canvas.pixels().iter().flat_map(bytes).collect()
}

/// Adds sections to a program, as the tools do that make unified kernel images.
pub fn unified(program: &[u8], sections: &[(&str, &str)]) -> Vec<u8> {
    let mut file = program.to_vec();
    let word =
        |file: &[u8], at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let half = |file: &[u8], at: usize| {
        usize::from(u16::from_le_bytes(file[at..at + 2].try_into().unwrap()))
    };
    let coff = word(&file, 0x3c) + 4;
    let optional = coff + 20;
    let table = optional + half(&file, coff + 16);
    let (in_memory, on_disk) = (word(&file, optional + 32), word(&file, optional + 36));
    for (name, text) in sections {
        let count = half(&file, coff + 2);
        let at = table + count * 40;
        // The headers are followed by what the first section holds.
        assert!(at + 40 <= word(&file, table + 20), "the headers have no room left");
        let start = word(&file, optional + 56);
        let offset = file.len().next_multiple_of(on_disk);
        let mut header = [0; 40];
        header[..name.len()].copy_from_slice(name.as_bytes());
        let numbers = [text.len(), start, text.len().next_multiple_of(on_disk), offset];
        for (index, number) in numbers.into_iter().enumerate() {
            header[8 + index * 4..][..4].copy_from_slice(&(number as u32).to_le_bytes());
        }
        // Data that is there from the start, and can be read.
        header[36..].copy_from_slice(&0x4000_0040u32.to_le_bytes());
        file[at..at + 40].copy_from_slice(&header);
        file[coff + 2..coff + 4].copy_from_slice(&(count as u16 + 1).to_le_bytes());
        let end = (start + text.len()).next_multiple_of(in_memory) as u32;
        file[optional + 56..optional + 60].copy_from_slice(&end.to_le_bytes());
        file.resize(offset, 0);
        file.extend_from_slice(text.as_bytes());
        file.resize(file.len().next_multiple_of(on_disk), 0);
    }
    file
}
