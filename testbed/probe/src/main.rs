//! Stands in for a kernel in the tests: an EFI program that says what it was given, on the first
//! serial port, in lines like `probe: options=quiet`.
//!
//! Words in its options tell it what to do next:
//!
//! - `set:Name=value` sets a variable of the loader interface that outlives the boot,
//! - `boots:` and the GUID of a partition adds that to what the firmware knows to start,
//! - `then:reset`, `then:exit`, `then:fail` and `then:hang` say how it ends. It turns the
//!   machine off otherwise.
//!
//! In the benchmark it stands before the loader instead, and takes the time.

#![cfg_attr(target_os = "uefi", no_main, no_std)]

#[cfg(target_os = "uefi")]
extern crate alloc;

#[cfg(target_os = "uefi")]
mod probe;
#[cfg(all(target_os = "uefi", target_arch = "x86_64"))]
mod stopwatch;

#[cfg(not(target_os = "uefi"))]
fn main() {
    eprintln!("The probe is an EFI program.");
}
