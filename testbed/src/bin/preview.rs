//! Draws the menu into PNG files, without a machine to boot.
//!
//!     cargo run --release -p testbed --bin preview -- <directory> [width height]

use std::{fs::File, io::BufWriter, path::Path, time::Instant};

use surtr::{
    Entry, Kind, Timeout,
    draw::{Canvas, Scene},
    menu::{Key, Menu, Settings},
    order,
};

fn main() {
    let mut arguments = std::env::args().skip(1);
    let directory = arguments.next().expect("a directory for the pictures");
    let mut number = |default| arguments.next().map_or(default, |text| text.parse().unwrap());
    let (width, height) = (number(1920), number(1080));

    let entries = entries();
    let settings = Settings { timeout: Timeout::Seconds(5), editor: true, firmware: true };
    let pictures: [(&str, u32, &[Key]); 8] = [
        ("start", 0, &[]),
        ("wait", 3000, &[]),
        ("last", 4999, &[]),
        ("moved", 0, &[Key::Down]),
        ("versions", 0, &[Key::Right, Key::Down, Key::Down]),
        ("editor", 0, &[Key::Char('e'), Key::Left, Key::Left]),
        ("info", 0, &[Key::Char('i')]),
        ("help", 0, &[Key::Char('?')]),
    ];
    for (name, wait, keys) in pictures {
        let mut menu = Menu::new(&entries, 0, settings);
        menu.pass(wait);
        for &key in keys {
            menu.press(key);
        }
        let light = menu.progress().map_or(300, |part| 300 + part as i32 * 724 / 1024);
        let before = Instant::now();
        let mut scene = Scene::new(width, height);
        let made = before.elapsed();
        scene.draw(Some(&menu.view()), light);
        println!("{name}: {made:?} to set up, {:?} to draw", before.elapsed() - made);
        write(scene.canvas(), &Path::new(&directory).join(format!("{name}.png")));
    }
}

fn entries() -> Vec<Entry> {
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

fn write(canvas: &Canvas, path: &Path) {
    let file = BufWriter::new(File::create(path).unwrap());
    let mut encoder = png::Encoder::new(file, canvas.width() as u32, canvas.height() as u32);
    encoder.set_color(png::ColorType::Rgb);
    let bytes: Vec<u8> = canvas
        .pixels()
        .iter()
        .flat_map(|pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8])
        .collect();
    encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
}
