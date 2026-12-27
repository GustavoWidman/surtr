//! Starts the loader, with the options in `\loader.txt`, and says at which tick of the
//! processor's clock. Without the options there's nothing to start.
//!
//! What it says goes to QEMU's debug port. The benchmark's machines have no serial port,
//! because firmware shows its console there as well, which takes long and few computers do.

use alloc::{format, vec::Vec};
use core::arch::{asm, x86_64::_rdtsc};

use uefi::{
    CString16, boot, cstr16,
    fs::FileSystem,
    proto::{
        device_path::{DevicePath, build},
        loaded_image::LoadedImage,
    },
};

/// How far ahead the start is, so that there's time to say when it is.
const AHEAD: u64 = 100_000_000;

/// Doesn't come back if there is a loader.
pub fn start() {
    let volume = boot::get_image_file_system(boot::image_handle()).unwrap();
    let options = FileSystem::new(volume).read_to_string(cstr16!("\\loader.txt"));
    let Ok(options) = options else { return };
    let device = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle())
        .unwrap()
        .device()
        .unwrap();
    let mut buffer = Vec::new();
    let path = {
        let device = boot::open_protocol_exclusive::<DevicePath>(device).unwrap();
        device
            .node_iter()
            .fold(build::DevicePathBuilder::with_vec(&mut buffer), |path, node| {
                path.push(&node).unwrap()
            })
            .push(&build::media::FilePath { path_name: cstr16!("\\EFI\\loader\\loader.efi") })
            .unwrap()
            .finalize()
            .unwrap()
            .to_boxed()
    };
    let options = CString16::try_from(options.trim()).unwrap();

    // SAFETY: Every x86_64 processor has the counter.
    let clock = || unsafe { _rdtsc() };
    let start = clock() + AHEAD;
    say(&format!("start={start}\n"));
    while clock() < start {}

    let source = boot::LoadImageSource::FromDevicePath {
        device_path: &path,
        boot_policy: uefi::proto::BootPolicy::ExactMatch,
    };
    let image = boot::load_image(boot::image_handle(), source).unwrap();
    if !options.is_empty() {
        let mut image = boot::open_protocol_exclusive::<LoadedImage>(image).unwrap();
        // SAFETY: The options outlive the program, which only reads them.
        unsafe { image.set_load_options(options.as_ptr().cast(), options.num_bytes() as u32) };
    }
    say(&format!("ended={:?}\n", boot::start_image(image)));
}

fn say(text: &str) {
    for byte in text.bytes() {
        // SAFETY: Nothing but QEMU's debug port listens there.
        unsafe { asm!("out 0xe9, al", in("al") byte, options(nomem, nostack)) };
    }
}
