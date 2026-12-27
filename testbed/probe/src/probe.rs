use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::{
    ffi::c_void,
    fmt::Write,
    panic::PanicInfo,
    ptr::{NonNull, null},
    time::Duration,
};

use surtr::Sha256;
use uefi::{
    CStr16, CString16, Guid, Status, boot, guid,
    proto::{
        console::serial::Serial,
        device_path::{
            DevicePath, DevicePathNodeEnum,
            build::{DevicePathBuilder, media::Vendor},
        },
        loaded_image::LoadedImage,
        media::load_file::LoadFile2,
    },
    runtime::{self, ResetType, VariableAttributes, VariableVendor},
    system,
};

const LOADER: VariableVendor = VariableVendor(guid!("4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"));
const REPORT: VariableVendor = VariableVendor(guid!("29643a5a-0699-403d-9462-1faa6d78862d"));
const INITRD: Guid = guid!("5568e427-68fc-4f3d-ac74-ca555231cc68");
const SEED: Guid = guid!("1ce1e5bc-7ceb-42f2-81e5-8aadf180f57b");
const DEVICE_TREE: Guid = guid!("b1b621d5-f19c-41a5-830b-d9152c69aae0");

fn say(line: &str) {
    let ports = boot::find_handles::<Serial>().unwrap_or_default();
    let Some(&port) = ports.first() else { return };
    // SAFETY: The firmware's console uses the port as well, but it has nothing to say meanwhile.
    let port = unsafe {
        boot::open_protocol::<Serial>(
            boot::OpenProtocolParams {
                handle: port,
                agent: boot::image_handle(),
                controller: None,
            },
            boot::OpenProtocolAttributes::GetProtocol,
        )
    };
    if let Ok(mut port) = port {
        for byte in format!("\r\nprobe: {line}\r\n").bytes() {
            let _ = port.write(&[byte]);
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// The text of UTF-16 bytes, with a bar for each zero but the last.
fn text(bytes: &[u8]) -> String {
    let units: Vec<u16> =
        bytes.as_chunks().0.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
    let text = String::from_utf16_lossy(&units);
    text.strip_suffix('\0').unwrap_or(&text).replace('\0', "|").replace('\n', ";")
}

fn table(id: Guid) -> Option<*const c_void> {
    system::with_config_table(|tables| {
        tables.iter().find(|table| table.guid == id).map(|table| table.address)
    })
}

fn initrd() -> Option<Vec<u8>> {
    let mut buffer = Vec::new();
    let path = DevicePathBuilder::with_vec(&mut buffer)
        .push(&Vendor { vendor_guid: INITRD, vendor_defined_data: &[] })
        .ok()?
        .finalize()
        .ok()?;
    let mut rest = path;
    let handle = boot::locate_device_path::<LoadFile2>(&mut rest).ok()?;
    let mut file = boot::open_protocol_exclusive::<LoadFile2>(handle).ok()?;
    file.load_file(path).ok().map(|bytes| bytes.to_vec())
}

fn path(path: &DevicePath) -> String {
    path.node_iter()
        .filter_map(|node| match node.as_enum() {
            Ok(DevicePathNodeEnum::MediaFilePath(file)) => {
                Some(file.path_name().to_cstring16().ok()?.to_string())
            }
            _ => None,
        })
        .collect()
}

#[uefi::entry]
fn main() -> Status {
    #[cfg(target_arch = "x86_64")]
    crate::stopwatch::start();
    let options = {
        let image = boot::open_protocol_exclusive::<LoadedImage>(boot::image_handle()).unwrap();
        say(&format!("started {}", image.file_path().map(path).unwrap_or_default()));
        say(&format!("device={}", image.device().is_some()));
        image.load_options_as_bytes().map(text)
    };
    match &options {
        Some(options) => say(&format!("options={options}")),
        None => say("no options"),
    }
    match initrd() {
        Some(bytes) => {
            let mut hash = Sha256::default();
            hash.update(&bytes);
            say(&format!("initrd={} {}", bytes.len(), hex(&hash.finish())));
        }
        None => say("no initrd"),
    }
    match table(SEED) {
        Some(seed) => {
            // SAFETY: The table begins with its size.
            say(&format!("seed={}", unsafe {
                let size = seed.cast::<u32>().read_unaligned() as usize;
                hex(core::slice::from_raw_parts(seed.cast::<u8>().add(4), size))
            }));
            // SAFETY: Nobody looks for the table once it's gone from the list. Linux frees it
            // as well, when it has put a longer seed in its place.
            let freed = unsafe {
                boot::install_configuration_table(&SEED, null())
                    .and_then(|()| boot::free_pool(NonNull::new(seed.cast_mut().cast()).unwrap()))
            };
            say(&format!("seed freed={}", freed.is_ok()));
        }
        None => say("no seed"),
    }
    if let Some(tree) = table(DEVICE_TREE) {
        // SAFETY: Whatever was installed here is longer than this.
        say(&format!(
            "devicetree={}",
            hex(unsafe { core::slice::from_raw_parts(tree.cast::<u8>(), 8) })
        ));
    }
    for key in runtime::variable_keys().flatten() {
        if key.vendor != LOADER && key.vendor != REPORT {
            continue;
        }
        let Ok((value, _)) = runtime::get_variable_boxed(&key.name, &key.vendor) else { continue };
        let name = key.name.to_string();
        let shown = match name.as_str() {
            "LoaderFeatures" | "LoaderSystemToken" => hex(&value),
            _ => text(&value),
        };
        say(&format!("{name}={shown}"));
    }

    let options = options.unwrap_or_default();
    for (name, value) in
        options.split(' ').filter_map(|word| word.strip_prefix("set:")?.split_once('='))
    {
        let name = CString16::try_from(name).unwrap();
        let value: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        set(&name, &value);
    }
    say("done");
    match options.split(' ').find_map(|word| word.strip_prefix("then:")) {
        Some("reset") => runtime::reset(ResetType::COLD, Status::SUCCESS, None),
        Some("exit") => return Status::SUCCESS,
        Some("fail") => return Status::LOAD_ERROR,
        Some("hang") => boot::stall(Duration::from_secs(3600)),
        _ => runtime::reset(ResetType::SHUTDOWN, Status::SUCCESS, None),
    }
    Status::ABORTED
}

fn set(name: &CStr16, value: &[u8]) {
    let kept = VariableAttributes::NON_VOLATILE
        | VariableAttributes::BOOTSERVICE_ACCESS
        | VariableAttributes::RUNTIME_ACCESS;
    runtime::set_variable(name, &LOADER, kept, value).unwrap();
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    say(&format!("panic {info}"));
    loop {
        boot::stall(Duration::from_secs(1));
    }
}
