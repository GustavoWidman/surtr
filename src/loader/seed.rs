//! A random seed for Linux, so it has good random numbers from the start.
//!
//! The file on the EFI system partition holds what the last boot left. It's mixed with
//! everything at hand that could be random, and the result is split in two by hashing: one
//! half replaces the file, the other goes to the kernel. The file is replaced first, so no two
//! boots get the same.

use alloc::vec::Vec;

use surtr::Sha256;
use uefi::{Guid, boot, boot::MemoryType, cstr16, guid, proto::rng::Rng, runtime};

use super::{
    clock,
    disk::{Volume, protocol},
    platform, variables,
};

const FILE: &str = "\\loader\\random-seed";
/// Where Linux looks for a seed.
const TABLE: Guid = guid!("1ce1e5bc-7ceb-42f2-81e5-8aadf180f57b");
const SIZE: usize = 32;

/// Leaves a seed for the kernel, if there is anything to make one of.
pub fn install(volume: &mut Volume) {
    let mut hash = Sha256::default();
    // The size in front of each part keeps parts apart.
    let mut mix = |part: &[u8]| {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part);
    };
    mix(b"surtr random seed");

    let before = platform::table(TABLE);
    if let Some(table) = before {
        // SAFETY: Whoever installed the table put its size in front of its bytes.
        mix(unsafe {
            let size = table.cast::<u32>().read_unaligned() as usize;
            core::slice::from_raw_parts(table.cast::<u8>().add(4), size.min(4096))
        });
    }
    let hardware = random_from_firmware();
    mix(hardware.as_ref().map_or(&[], |bytes| bytes.as_slice()));
    mix(&variables::get_bytes(cstr16!("LoaderSystemToken")).unwrap_or_default());
    // On a disk that can't be written the seed would be the same each time.
    let file =
        if volume.is_read_only() { Vec::new() } else { volume.read(FILE).unwrap_or_default() };
    mix(&file);
    mix(&boot::get_next_monotonic_count().unwrap_or(0).to_le_bytes());
    mix(&clock::now().to_le_bytes());
    if let Ok(time) = runtime::get_time() {
        mix(alloc::format!("{time}").as_bytes());
    }

    if file.len() < SIZE && hardware.is_none() && before.is_none() {
        return;
    }
    let key = hash.finish();
    let half = |which: u8| {
        let mut hash = Sha256::default();
        hash.update(&key);
        hash.update(&[which]);
        hash.finish()
    };
    if !file.is_empty() && volume.overwrite(FILE, &half(0)).is_err() && hardware.is_none() {
        return;
    }
    // Linux gives the table back to the pool once it has mixed in more, so it must be from there.
    let Ok(table) = boot::allocate_pool(MemoryType::ACPI_RECLAIM, 4 + SIZE) else { return };
    // SAFETY: The table has room for the size and then the bytes, as Linux wants it. It stays
    // there until Linux frees it.
    unsafe {
        table.cast::<u32>().write((SIZE as u32).to_le());
        table.add(4).cast::<[u8; SIZE]>().write(half(1));
        let _ = boot::install_configuration_table(&TABLE, table.as_ptr().cast());
    }
}

fn random_from_firmware() -> Option<[u8; SIZE]> {
    let mut random = protocol::<Rng>(boot::get_handle_for_protocol::<Rng>().ok()?).ok()?;
    let mut bytes = [0; SIZE];
    random.get_rng(None, &mut bytes).ok()?;
    Some(bytes)
}
