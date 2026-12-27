//! EFI variables: those that systemd-boot has, by which `bootctl` and `systemctl` know and steer
//! a loader, and one of surtr's own.

use alloc::{format, string::String, vec::Vec};

use surtr::{Entry, Pick, Recent, Report, Timeout, Variables, boot_option};
use uefi::{
    CStr16, CString16, Guid, cstr16, guid,
    runtime::{self, VariableAttributes, VariableVendor},
};

use super::{clock, disk::partition_name, platform};

const LOADER: VariableVendor = VariableVendor(guid!("4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"));
const SURTR: VariableVendor = VariableVendor(Guid::parse_or_panic(Report::VENDOR));
const LOST: VariableAttributes =
    VariableAttributes::BOOTSERVICE_ACCESS.union(VariableAttributes::RUNTIME_ACCESS);
const KEPT: VariableAttributes = LOST.union(VariableAttributes::NON_VOLATILE);

pub const PREFERRED: &CStr16 = cstr16!("LoaderEntryPreferred");
pub const TIMEOUT: &CStr16 = cstr16!("LoaderConfigTimeout");
pub const LAST_BOOTED: &CStr16 = cstr16!("LoaderEntryLastBooted");
pub const BOOT_COUNT_PATH: &CStr16 = cstr16!("LoaderBootCountPath");
const RECENT: &CStr16 = cstr16!("SurtrRecent");

/// What `LoaderFeatures` says that a loader can do, as systemd numbers it.
const FEATURES: u64 = {
    let bits = [
        0,  // LoaderConfigTimeout
        1,  // LoaderConfigTimeoutOneShot
        2,  // LoaderEntryDefault
        3,  // LoaderEntryOneShot
        4,  // counting boots
        5,  // a partition that extends the EFI system partition
        6,  // the random seed
        7,  // drivers
        8,  // sort-key
        9,  // @saved
        10, // devicetree
        13, // menu-disabled
        14, // profiles of unified kernel images
        16, // uki in entry files
        19, // LoaderEntryPreferred
    ];
    let (mut word, mut index) = (0, 0);
    while index < bits.len() {
        word |= 1 << bits[index];
        index += 1;
    }
    word
};

/// The timeout that the host of a virtual machine wants.
fn from_host() -> Option<Timeout> {
    platform::from_host("io.systemd.boot.timeout=").iter().find_map(|text| Timeout::parse(text))
}

/// What the running system asked for.
pub fn read() -> Variables {
    // A timeout that is set for one boot always brings up the menu.
    let once = take(cstr16!("LoaderConfigTimeoutOneShot"));
    let once = once.and_then(|text| Timeout::parse(&text)).map(|timeout| match timeout {
        Timeout::Seconds(_) => timeout,
        _ => Timeout::Forced,
    });
    let pick = |name| get(name).and_then(|text| Pick::parse(&text));
    Variables {
        one_shot: take(cstr16!("LoaderEntryOneShot")),
        preferred: pick(PREFERRED),
        default: pick(cstr16!("LoaderEntryDefault")),
        last_booted: get(LAST_BOOTED),
        timeout: once.or_else(from_host).or_else(|| Timeout::parse(&get(TIMEOUT)?)),
    }
}

/// The text of a variable of the loader interface.
pub fn get(name: &CStr16) -> Option<String> {
    let (value, _) = runtime::get_variable_boxed(name, &LOADER).ok()?;
    let units: Vec<u16> = value
        .as_chunks()
        .0
        .iter()
        .map(|&unit| u16::from_le_bytes(unit))
        .take_while(|&unit| unit != 0)
        .collect();
    Some(String::from_utf16_lossy(&units)).filter(|text| !text.is_empty())
}

/// The text of a variable, which is gone after this.
fn take(name: &CStr16) -> Option<String> {
    let text = get(name)?;
    // One that can't be deleted would count for every boot from now on.
    runtime::delete_variable(name, &LOADER).ok()?;
    Some(text)
}

/// The bytes of a variable of the loader interface.
pub fn get_bytes(name: &CStr16) -> Option<Vec<u8>> {
    Some(runtime::get_variable_boxed(name, &LOADER).ok()?.0.into_vec())
}

fn write(name: &CStr16, vendor: &VariableVendor, kept: bool, value: &[u8]) -> uefi::Result {
    runtime::set_variable(name, vendor, if kept { KEPT } else { LOST }, value)
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// Sets a variable until the machine restarts.
pub fn set(name: &CStr16, text: &str) {
    // The system starts without them as well.
    let _ = write(name, &LOADER, false, &utf16(text));
}

/// Sets a variable if whoever ran before surtr has not.
pub fn set_if_missing(name: &CStr16, text: &str) {
    if !runtime::variable_exists(name, &LOADER).unwrap_or(false) {
        set(name, text);
    }
}

/// Sets a variable that outlives the boot, or deletes it.
pub fn keep(name: &CStr16, text: Option<&str>) -> uefi::Result {
    match text {
        Some(text) => write(name, &LOADER, true, &utf16(text)),
        None if runtime::variable_exists(name, &LOADER)? => runtime::delete_variable(name, &LOADER),
        None => Ok(()),
    }
}

/// Sets a variable to the time, in microseconds.
pub fn set_time(name: &CStr16, time: u64) {
    set(name, &format!("{time}"));
}

/// Says which loader this is, when it started, and what it can do.
pub fn introduce(started: u64) {
    set_time(cstr16!("LoaderTimeInitUSec"), started);
    set(cstr16!("LoaderInfo"), concat!("surtr ", env!("CARGO_PKG_VERSION")));
    let _ = write(cstr16!("LoaderFeatures"), &LOADER, false, &FEATURES.to_le_bytes());
    let revision = uefi::system::firmware_revision();
    let vendor = uefi::system::firmware_vendor();
    let info = format!("{vendor} {}.{:02}", revision >> 16, revision & 0xffff);
    set_if_missing(cstr16!("LoaderFirmwareInfo"), &info);
    let uefi = uefi::system::uefi_revision();
    let kind = format!("UEFI {}.{:02}", uefi.major(), uefi.minor());
    set_if_missing(cstr16!("LoaderFirmwareType"), &kind);
}

/// Lists the ids of the entries.
pub fn list<'a>(ids: impl Iterator<Item = &'a str>) {
    let list: Vec<u8> = ids.flat_map(utf16).collect();
    let _ = write(cstr16!("LoaderEntries"), &LOADER, false, &list);
}

/// The partitions that the firmware starts from, in the order in which it tries them.
pub fn boot_order() -> Vec<String> {
    const FIRMWARE: VariableVendor = VariableVendor::GLOBAL_VARIABLE;
    let read = |name: &CStr16| Some(runtime::get_variable_boxed(name, &FIRMWARE).ok()?.0);
    let order = read(cstr16!("BootOrder")).unwrap_or_default();
    let partition = |&number: &[u8; 2]| {
        let name = format!("Boot{:04X}", u16::from_le_bytes(number));
        let option = read(&CString16::try_from(name.as_str()).ok()?)?;
        Some(partition_name(boot_option::partition(&option)?))
    };
    order.as_chunks().0.iter().filter_map(partition).collect()
}

/// The systems that were started last.
pub fn recent() -> Recent {
    let kept = runtime::get_variable_boxed(RECENT, &SURTR);
    kept.map(|(bytes, _)| Recent::parse(&bytes)).unwrap_or_default()
}

/// Remembers that `entry` was started. Writing wears the memory of the firmware, so this only
/// does it when another system was started last.
pub fn remember(entry: &Entry) {
    let mut recent = recent();
    if recent.add(entry) {
        // The menu is in another order then, and that's all.
        let _ = write(RECENT, &SURTR, true, recent.bytes());
    }
}

/// Leaves a report for the system.
pub fn report(report: &Report) {
    let _ = write(cstr16!("SurtrReport"), &SURTR, false, &utf16(&format!("{report}")));
}

/// Says that the menu is there.
pub fn menu_shown() {
    set_time(cstr16!("LoaderTimeMenuUSec"), clock::now());
}
