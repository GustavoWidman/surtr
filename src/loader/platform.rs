//! What the machine and whoever runs it have to say.

use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use core::{ffi::c_void, slice};

use surtr::smbios;
use uefi::{
    Guid, Status, boot,
    boot::MemoryType,
    cstr16, guid,
    proto::unsafe_protocol,
    runtime::{self, ResetType, VariableAttributes, VariableVendor},
    system,
    table::cfg::ConfigTableEntry,
};
use uefi_raw::protocol::pci::io::{PciIoProtocol, PciIoProtocolWidth};

use super::disk::{Pages, Volume, protocol};

/// A table that the firmware or an earlier program left.
pub fn table(id: Guid) -> Option<*const c_void> {
    system::with_config_table(|tables| {
        tables.iter().find(|table| table.guid == id).map(|table| table.address)
    })
}

/// The strings that a host passes to its virtual machine: those that start with `name`, without
/// that.
pub fn from_host(name: &str) -> Vec<String> {
    // The owner of a confidential machine doesn't trust the host.
    if is_confidential() {
        return Vec::new();
    }
    let Some(strings) = smbios_table() else { return Vec::new() };
    smbios::vendor_strings(strings)
        .filter_map(|text| text.strip_prefix(name))
        .map(ToString::to_string)
        .collect()
}

fn smbios_table() -> Option<&'static [u8]> {
    // SAFETY: The firmware leaves the entry points and the tables that they name in place, and
    // says how long both are.
    unsafe {
        let read = |table: *const c_void, at: usize| table.cast::<u8>().add(at);
        if let Some(entry) = table(ConfigTableEntry::SMBIOS3_GUID)
            && slice::from_raw_parts(entry.cast::<u8>(), 5) == b"_SM3_"
        {
            let size = read(entry, 0x0c).cast::<u32>().read_unaligned() as usize;
            let start = read(entry, 0x10).cast::<u64>().read_unaligned() as *const u8;
            return (!start.is_null()).then(|| slice::from_raw_parts(start, size));
        }
        let entry = table(ConfigTableEntry::SMBIOS_GUID)?;
        if slice::from_raw_parts(entry.cast::<u8>(), 4) != b"_SM_" {
            return None;
        }
        let size = usize::from(read(entry, 0x16).cast::<u16>().read_unaligned());
        let start = read(entry, 0x18).cast::<u32>().read_unaligned() as usize as *const u8;
        (!start.is_null()).then(|| slice::from_raw_parts(start, size))
    }
}

/// Whether the memory of this virtual machine is hidden from its host.
#[cfg(target_arch = "x86_64")]
fn is_confidential() -> bool {
    use core::arch::x86_64::{__cpuid, __cpuid_count};

    if __cpuid(1).ecx & 1 << 31 == 0 {
        return false;
    }
    if __cpuid(0).eax >= 0x21 {
        let tdx = __cpuid_count(0x21, 0);
        if [tdx.ebx, tdx.edx, tdx.ecx] == [0x65746e49, 0x5844546c, 0x20202020] {
            return true;
        }
    }
    const MEMORY_ENCRYPTION: u32 = 0x8000_001f;
    if __cpuid(0x8000_0000).eax < MEMORY_ENCRYPTION || __cpuid(MEMORY_ENCRYPTION).eax & 2 == 0 {
        return false;
    }
    let status: u32;
    // SAFETY: Processors that have encrypted machines have this register, and it can be read.
    unsafe {
        core::arch::asm!("rdmsr", in("ecx") 0xc001_0131u32, out("eax") status, out("edx") _, options(nomem, nostack));
    }
    status & 1 != 0
}

#[cfg(target_arch = "aarch64")]
fn is_confidential() -> bool {
    false
}

const INDICATIONS: VariableVendor = VariableVendor::GLOBAL_VARIABLE;
const SHOW_SETUP: u64 = 1;

/// Whether the firmware can be told to show its setup.
pub fn has_setup() -> bool {
    word(cstr16!("OsIndicationsSupported")).unwrap_or(0) & SHOW_SETUP != 0
}

fn word(name: &uefi::CStr16) -> Option<u64> {
    let (value, _) = runtime::get_variable_boxed(name, &INDICATIONS).ok()?;
    let mut word = [0; 8];
    word.iter_mut().zip(value.iter()).for_each(|(to, from)| *to = *from);
    Some(u64::from_le_bytes(word))
}

/// Restarts the machine, or turns it off.
pub fn reset(kind: ResetType) -> ! {
    runtime::reset(kind, Status::SUCCESS, None);
    // Nothing more can be done on firmware that doesn't even do that.
    loop {
        super::clock::wait(1_000_000);
    }
}

/// Restarts into the firmware's setup. Comes back only if that doesn't work.
pub fn restart_into_setup() -> uefi::Error {
    match ask_for_setup() {
        Ok(()) => reset(ResetType::WARM),
        Err(error) => error,
    }
}

fn ask_for_setup() -> uefi::Result {
    let wanted = word(cstr16!("OsIndications")).unwrap_or(0) | SHOW_SETUP;
    let kept = VariableAttributes::NON_VOLATILE
        | VariableAttributes::BOOTSERVICE_ACCESS
        | VariableAttributes::RUNTIME_ACCESS;
    runtime::set_variable(cstr16!("OsIndications"), &INDICATIONS, kept, &wanted.to_le_bytes())
}

/// Starts the drivers in the directories of surtr and of systemd-boot, and lets them have the
/// devices they are for.
pub fn start_drivers(volume: &mut Volume) {
    let suffix = alloc::format!("{}.efi", super::ARCHITECTURE);
    let mut started = false;
    for directory in ["\\EFI\\surtr\\drivers", "\\EFI\\systemd\\drivers"] {
        let folder = volume.folder(directory, &suffix);
        for file in folder.iter().flat_map(|folder| &folder.files) {
            let path = alloc::format!("{directory}\\{}", file.name);
            started |= start_driver(volume, &path).is_ok();
        }
    }
    if started {
        let handles = boot::locate_handle_buffer(boot::SearchType::AllHandles);
        for &handle in handles.iter().flat_map(|handles| handles.iter()) {
            // Most handles are no devices.
            let _ = boot::connect_controller(handle, &[], None, true);
        }
    }
}

/// A device on the PCI bus.
#[repr(transparent)]
#[unsafe_protocol(PciIoProtocol::GUID)]
struct PciDevice(PciIoProtocol);

impl PciDevice {
    /// Whether disks are connected to it.
    fn is_storage(&mut self) -> bool {
        // The class is the highest byte of the third word.
        const CLASS: u32 = 8;
        const STORAGE: u32 = 1;
        let mut word = 0u32;
        // SAFETY: There is room for the one word that it reads.
        let status = unsafe {
            let read = self.0.pci.read;
            read(&mut self.0, PciIoProtocolWidth::UINT32, CLASS, 1, (&raw mut word).cast())
        };
        status.is_success() && word >> 24 == STORAGE
    }
}

/// Has the firmware look for all disks. One that wants to be quick only looks for the disk that
/// it starts from.
pub fn wake_disks() {
    for handle in boot::find_handles::<PciDevice>().unwrap_or_default() {
        if protocol::<PciDevice>(handle).is_ok_and(|mut device| device.is_storage()) {
            // It does nothing for disks that are there already.
            let _ = boot::connect_controller(handle, &[], None, true);
        }
    }
}

fn start_driver(volume: &mut Volume, path: &str) -> uefi::Result {
    use uefi::proto::{BootPolicy, loaded_image::LoadedImage};
    let path = volume.device_path(path)?;
    let source = boot::LoadImageSource::FromDevicePath {
        device_path: &path,
        boot_policy: BootPolicy::ExactMatch,
    };
    let image = boot::load_image(boot::image_handle(), source)?;
    // Anything else would take over the machine.
    let is_driver = protocol::<LoadedImage>(image).is_ok_and(|image| {
        matches!(
            image.code_type(),
            MemoryType::BOOT_SERVICES_CODE | MemoryType::RUNTIME_SERVICES_CODE
        )
    });
    let result = if is_driver { boot::start_image(image) } else { Err(Status::UNSUPPORTED.into()) };
    if result.is_err() {
        let _ = boot::unload_image(image);
    }
    result
}

/// The bytes of memory that nothing uses.
pub fn free_memory() -> usize {
    use uefi::mem::memory_map::MemoryMap;
    let Ok(map) = boot::memory_map(MemoryType::LOADER_DATA) else { return 0 };
    let free = map.entries().filter(|part| part.ty == MemoryType::CONVENTIONAL);
    free.map(|part| part.page_count as usize * boot::PAGE_SIZE).sum()
}

const DEVICE_TREE: Guid = guid!("b1b621d5-f19c-41a5-830b-d9152c69aae0");

/// Firmware that knows what to add to a device tree of its machine.
#[repr(C)]
#[unsafe_protocol("e617d64c-fe08-46da-f4dc-bbd5870c7300")]
struct DeviceTreeFixup {
    revision: u64,
    fixup: unsafe extern "efiapi" fn(*mut Self, *mut c_void, *mut usize, u32) -> Status,
}

/// Gives the kernel a device tree instead of the firmware's own.
pub fn install_device_tree(tree: &[u8]) -> uefi::Result {
    let mut pages = Pages::new(tree.len(), MemoryType::ACPI_RECLAIM)?;
    pages.bytes().copy_from_slice(tree);
    let firmware =
        boot::get_handle_for_protocol::<DeviceTreeFixup>().and_then(protocol::<DeviceTreeFixup>);
    if let Ok(mut firmware) = firmware {
        const APPLY_AND_RESERVE: u32 = 3;
        let mut size = pages.len();
        let fixup = firmware.fixup;
        // SAFETY: The arguments are what the protocol wants: itself, the tree and its size.
        let mut call = |pages: &mut Pages, size: &mut usize| unsafe {
            fixup(&mut *firmware, pages.bytes().as_mut_ptr().cast(), size, APPLY_AND_RESERVE)
        };
        let mut status = call(&mut pages, &mut size);
        if status == Status::BUFFER_TOO_SMALL {
            pages = Pages::new(size, MemoryType::ACPI_RECLAIM)?;
            pages.bytes()[..tree.len()].copy_from_slice(tree);
            status = call(&mut pages, &mut size);
        }
        if status.is_error() {
            return Err(status.into());
        }
    }
    // SAFETY: The pages stay for the system, which may use them for something else once it has
    // read the tree.
    unsafe { boot::install_configuration_table(&DEVICE_TREE, pages.leak().as_ptr().cast()) }
}
