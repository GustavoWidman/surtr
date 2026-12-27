//! What surtr decides, without the firmware: which boot entries there are, their order, and
//! the one to start.
//!
//! The crate has two halves. The binary is the bootloader, an EFI program for
//! `x86_64-unknown-uefi` and `aarch64-unknown-uefi`. This library is everything in it that
//! needs no firmware. It takes the names and texts of files and gives back plain data, so a
//! program on the running system can find out what the next boot would start:
//!
//! ```
//! use surtr::{Config, Entry, Variables, choose, order};
//!
//! let config = Config::parse("default nixos-*\ntimeout 3\n");
//! let mut entries = vec![
//!     Entry::parse("nixos-41.conf", "title NixOS\nversion 41\nsort-key nixos\nlinux /41.efi", "x64")?,
//!     Entry::parse("nixos-42.conf", "title NixOS\nversion 42\nsort-key nixos\nlinux /42.efi", "x64")?,
//! ];
//! entries.sort_by(order);
//!
//! let choice = choose(&entries, &config, &Variables::default()).unwrap();
//! assert_eq!(entries[choice.index].id, "nixos-42.conf");
//! # Ok::<(), surtr::Invalid>(())
//! ```
//!
//! The files are those of the [Boot Loader Specification][bls], and the rules are those of
//! systemd-boot, except where [`choose`] says otherwise.
//!
//! [bls]: https://uapi-group.org/specifications/specs/boot_loader_specification/

#![no_std]
#![warn(missing_docs)]

extern crate alloc;

pub mod bcd;
mod blake2b;
pub mod boot_option;
mod choose;
mod config;
pub mod draw;
mod entry;
pub mod gpt;
pub mod menu;
mod pattern;
mod recent;
mod report;
pub mod smbios;
mod text;
mod tries;
pub mod uki;
mod version;

pub use blake2b::{Blake2b, Hash, hashes, parse as parse_hash};
pub use choose::{Choice, Variables, Why, choose, fallback, order};
pub use config::{Config, ConsoleMode, Pick, RebootOnError, Timeout};
pub use entry::{Entry, Invalid, Kind, Label};
pub use pattern::matches;
pub use recent::Recent;
pub use report::{Counted, Report};
pub use text::{pairs, size};
pub use tries::{FileName, Tries};
pub use version::compare as compare_versions;
