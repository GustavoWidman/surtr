//! What the programs of the testbed share.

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
    entries.sort_by(order);
    for (id, kind, title) in [
        ("auto-windows", Kind::Windows, "Windows 11"),
        ("auto-reboot-to-firmware-setup", Kind::Firmware, "Firmware setup"),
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
