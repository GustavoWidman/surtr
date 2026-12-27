//! Boots surtr in a virtual machine, with a menu of entries that start nothing real, and writes
//! what is on its screen to a PNG file after each of the keys given.
//!
//! `boot x64 pictures down right esc`

use std::{env, fs, path::Path, thread, time::Duration};

use testbed::{
    disk::{ESP, Partition},
    machine::{Architecture, Machine},
};

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [architecture, directory, keys @ ..] = arguments.as_slice() else {
        eprintln!("usage: boot <x64|aa64> <directory> [key]...");
        std::process::exit(2);
    };
    let architecture = if architecture == "aa64" { Architecture::Aa64 } else { Architecture::X64 };
    let directory = Path::new(directory);
    fs::create_dir_all(directory).unwrap();

    let mut esp = Partition::new(ESP)
        .file(&architecture.fallback(), architecture.program("surtr"))
        .file("EFI/nixos/kernel.efi", architecture.program("probe"))
        .file("EFI/nixos/initrd.efi", vec![7; 1 << 20])
        .file("EFI/Microsoft/Boot/bootmgfw.efi", architecture.program("probe"))
        .file("loader/random-seed", [1; 32])
        .file("loader/loader.conf", "timeout 6\n");
    for generation in 129..=142 {
        let day = generation - 118;
        let text = format!(
            "title NixOS (Generation {generation} 26.05.20261220.8c50a71, built on 2026-12-{day:02})\n\
             version {generation}\nsort-key nixos\nlinux /EFI/nixos/kernel.efi\n\
             initrd /EFI/nixos/initrd.efi\n\
             options init=/nix/store/8jxk2c5qz1k6n3v4w7y9b0d2f5g8h1j4-nixos-system-lab-26.05/init \
             console=tty0 root=fstab loglevel=4 lsm=landlock,yama,bpf\n"
        );
        let tries = if generation == 141 { "+0-3" } else { "" };
        esp = esp.file(&format!("loader/entries/nixos-{generation}{tries}.conf"), text);
    }
    let machine = Machine::new(architecture, &[esp]);
    let mut running = machine.start();
    running.wait_for("starts in");
    thread::sleep(Duration::from_millis(1500));
    save(&directory.join("0-start.png"), &running.screenshot());
    for (index, key) in keys.iter().enumerate() {
        running.press(key);
        thread::sleep(Duration::from_millis(600));
        let name = format!("{}-{key}.png", index + 1);
        save(&directory.join(name), &running.screenshot());
    }
}

/// Turns a picture from QEMU into a PNG file.
fn save(path: &Path, picture: &[u8]) {
    // Three words are in front of the pixels: the kind, the size and the brightest value.
    let mut words = picture.splitn(4, |byte| byte.is_ascii_whitespace());
    let mut word = || std::str::from_utf8(words.next().unwrap()).unwrap().to_string();
    assert_eq!(word(), "P6");
    let (width, height) = (word().parse().unwrap(), word().parse().unwrap());
    let rest = words.next().unwrap();
    let pixels = &rest[rest.iter().position(u8::is_ascii_whitespace).unwrap() + 1..];
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header().unwrap().write_image_data(pixels).unwrap();
    println!("{}", path.display());
}
