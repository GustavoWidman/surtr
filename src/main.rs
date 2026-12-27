//! The bootloader. On anything but UEFI it's a program that says so.

#![cfg_attr(target_os = "uefi", no_main, no_std)]

#[cfg(target_os = "uefi")]
extern crate alloc;

#[cfg(target_os = "uefi")]
mod loader;

#[cfg(not(target_os = "uefi"))]
fn main() {
    eprintln!(
        "surtr is an EFI program. Build it for x86_64-unknown-uefi or aarch64-unknown-uefi, or \
         take one from https://github.com/GustavoWidman/surtr/releases."
    );
    std::process::exit(1);
}
