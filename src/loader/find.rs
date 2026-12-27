//! Finds everything that can be started.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use surtr::{Blake2b, Config, Entry, FileName, Kind, bcd, order, uki};
use uefi::{boot, proto::media::fs::SimpleFileSystem, system};

use super::{
    ARCHITECTURE,
    disk::{Volume, protocol},
    platform,
    seal::Seal,
    variables,
};

/// An entry and where it is.
pub struct Found {
    pub entry: Entry,
    /// The place of its partition among the volumes.
    pub volume: usize,
    /// Its own file, if it has one: the directory, and the name as it is there.
    pub file: Option<(&'static str, FileName)>,
    /// Why it may not be started, if that's so.
    pub refused: Option<String>,
}

impl AsRef<Entry> for Found {
    fn as_ref(&self) -> &Entry {
        &self.entry
    }
}

const IMAGES: &str = "\\EFI\\Linux";
const ENTRIES: &str = "\\loader\\entries";
const WINDOWS: &str = "\\EFI\\Microsoft\\Boot\\bootmgfw.efi";
const WINDOWS_ENTRIES: &str = "\\EFI\\Microsoft\\Boot\\BCD";
const MAC_OS: &str = "\\System\\Library\\CoreServices\\boot.efi";

/// The entries on the first volume, which surtr was started from, and on the second, which
/// extends it. In the order of the menu.
pub fn entries(volumes: &mut [Volume], config: &Config, seal: &Seal, own: &str) -> Vec<Found> {
    let mut found = Vec::new();
    for (index, volume) in volumes.iter_mut().enumerate() {
        images(volume, index, &mut found);
        files(volume, index, seal, &mut found);
    }
    let from_host = || platform::from_host("io.systemd.boot.entries-extra:");
    for text in seal.is_open().then(from_host).into_iter().flatten() {
        if let Some((name, content)) = text.split_once('=')
            && let Ok(entry) = Entry::parse(&format!("{name}.conf"), content, ARCHITECTURE)
        {
            found.push(Found { entry, volume: 0, file: None, refused: None });
        }
    }
    found.sort_by(|a, b| order(&a.entry, &b.entry));

    if config.auto_entries {
        automatic(&mut volumes[0], own, &mut found);
    }
    let mut add = |wanted, id: &str, kind, title: &str| {
        if wanted {
            found.push(titled(id, kind, title, "", 0));
        }
    };
    let setup = config.auto_firmware && platform::has_setup();
    add(setup, "auto-reboot-to-firmware-setup", Kind::Firmware, "firmware setup");
    add(config.auto_reboot, "auto-reboot", Kind::Reboot, "restart");
    add(config.auto_poweroff, "auto-poweroff", Kind::PowerOff, "turn off");
    found
}

fn titled(id: &str, kind: Kind, title: &str, program: &str, volume: usize) -> Found {
    let entry = Entry { title: Some(title.to_string()), ..Entry::new(id, kind, program) };
    Found { entry, volume, file: None, refused: None }
}

/// Unified kernel images, which need no file beside them.
fn images(volume: &mut Volume, index: usize, found: &mut Vec<Found>) {
    let Some(folder) = volume.folder(IMAGES, ".efi") else { return };
    for file in folder.files {
        let path = format!("{IMAGES}\\{}", file.name);
        let Ok(headers) = volume.read_part(&path, 0, uki::HEADERS) else { continue };
        let Some(sections) = uki::sections(&headers) else { continue };
        let entries = uki::entries(&file.name, IMAGES, &sections, |section| {
            // These are a few lines of text. Anything longer is damaged.
            let size = section.size as usize;
            let bytes = volume.read_part(&path, section.offset.into(), size.min(64 << 10)).ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        });
        let name = FileName::parse(&file.name, ".efi").filter(|_| can_be_renamed(&file));
        found.extend(entries.into_iter().map(|entry| Found {
            entry,
            volume: index,
            file: name.clone().map(|name| (IMAGES, name)),
            refused: None,
        }));
    }
}

fn files(volume: &mut Volume, index: usize, seal: &Seal, found: &mut Vec<Found>) {
    let Some(mut folder) = volume.folder(ENTRIES, ".conf") else { return };
    // Versions of a system often share their kernel.
    let mut programs: Vec<(String, bool)> = Vec::new();
    for at in 0..folder.files.len() {
        let Ok(bytes) = folder.read(at) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        let file = &folder.files[at];
        let Ok(entry) = Entry::parse(&file.name, &text, ARCHITECTURE) else { continue };
        let known = programs.iter().find(|(path, _)| *path == entry.program);
        let exists = known.map_or_else(|| volume.has(&entry.program), |&(_, exists)| exists);
        if known.is_none() {
            programs.push((entry.program.clone(), exists));
        }
        // One whose program is gone can't be started, and would only stop the boot.
        if !exists {
            continue;
        }
        let name = FileName::parse(&file.name, ".conf").filter(|_| can_be_renamed(file));
        let refused = match seal {
            Seal::Open => None,
            _ => seal.check(&file.name, &Blake2b::hash(&bytes)).err(),
        };
        let file = name.map(|name| (ENTRIES, name));
        found.push(Found { entry, volume: index, file, refused });
    }
}

/// A file that is marked as read-only is one that nobody wants to be counted.
fn can_be_renamed(file: &super::disk::Listed) -> bool {
    !file.attributes.contains(uefi::proto::media::file::FileAttribute::READ_ONLY)
}

/// What other systems and the firmware put at places that are known.
fn automatic(volume: &mut Volume, own: &str, found: &mut Vec<Found>) {
    if volume.has(WINDOWS) {
        found.push(titled("auto-windows", Kind::Windows, &windows(volume), WINDOWS, 0));
    }
    let shell = format!("\\shell{ARCHITECTURE}.efi");
    if volume.has(&shell) {
        found.push(titled("auto-efi-shell", Kind::Shell, "efi shell", &shell, 0));
    }
    let fallback = format!("\\EFI\\BOOT\\BOOT{}.EFI", ARCHITECTURE.to_uppercase());
    if !own.eq_ignore_ascii_case(&fallback)
        && volume.has(&fallback)
        && !is_loader_of_same_entries(volume, &fallback)
    {
        let title = "Fallback loader";
        found.push(titled("auto-efi-default", Kind::Fallback, title, &fallback, 0));
    }
}

/// What the Windows on a partition calls itself.
fn windows(volume: &mut Volume) -> String {
    let title = volume.read(WINDOWS_ENTRIES).ok().and_then(|entries| bcd::title(&entries));
    title.unwrap_or_else(|| "Windows".to_string())
}

/// Whether a program is surtr or systemd-boot, which would show the same menu once more.
fn is_loader_of_same_entries(volume: &mut Volume, path: &str) -> bool {
    let Ok(headers) = volume.read_part(path, 0, uki::HEADERS) else { return false };
    let sections = uki::sections(&headers).unwrap_or_default();
    let Some(section) = sections.iter().find(|section| section.is(".sdmagic")) else {
        return false;
    };
    volume.read_part(path, section.offset.into(), section.size.min(256) as usize).is_ok_and(
        |text| {
            let text = String::from_utf8_lossy(&text);
            ["LoaderInfo: surtr", "LoaderInfo: systemd-boot"].iter().any(|name| text.contains(name))
        },
    )
}

/// Looks for Windows and macOS on all other partitions, and adds what it finds in front of the
/// tools. This takes longer, so it's for when someone looks at the menu or asks for one of them.
pub fn elsewhere(volumes: &mut Vec<Volume>, found: &mut Vec<Found>) {
    platform::wake_disks();
    let apple = system::firmware_vendor().to_string().starts_with("Apple");
    let systems =
        [(true, "auto-windows", Kind::Windows, WINDOWS), (apple, "auto-osx", Kind::MacOs, MAC_OS)];
    let mut handles = boot::find_handles::<SimpleFileSystem>().unwrap_or_default();
    handles.retain(|&handle| {
        !volumes.iter().any(|volume| volume.handle == handle) && is_partition(handle)
    });
    let others = handles.into_iter().filter_map(|handle| Volume::open(handle).ok());
    let mut others: Vec<_> = others.map(|volume| (volume.partition(), volume)).collect();
    // The firmware may find the disks in another order next time. The ids have to stay, since one
    // of them can be what starts by itself.
    others.sort_by(|(a, _), (b, _)| a.cmp(b));
    let mut more: Vec<(Option<String>, Found)> = Vec::new();
    for (partition, mut volume) in others {
        let mut any = false;
        for (_, id, kind, path) in systems.iter().filter(|system| system.0) {
            if !volume.has(path) {
                continue;
            }
            any = true;
            let title = match kind {
                Kind::Windows => windows(&mut volume),
                _ => "macOS".to_string(),
            };
            let all = found.iter().chain(more.iter().map(|(_, found)| found));
            let before = all.filter(|found| found.entry.kind == *kind).count();
            let id = if before == 0 { id.to_string() } else { format!("{id}-{}", before + 1) };
            more.push((partition.clone(), titled(&id, *kind, &title, path, volumes.len())));
        }
        if any {
            volumes.push(volume);
        }
    }
    if more.len() > 1 {
        // The one that is started most is likely the one that the firmware would rather start.
        let order = variables::boot_order();
        let place = |partition: &Option<String>| {
            let place = order.iter().position(|other| Some(other) == partition.as_ref());
            place.unwrap_or(order.len())
        };
        more.sort_by_key(|(partition, _)| place(partition));
    }
    let tools = found.iter().position(|found| !found.entry.kind.is_system());
    let at = tools.unwrap_or(found.len());
    found.splice(at..at, more.into_iter().map(|(_, found)| found));
    name_disks(volumes, found);
}

/// Tells systems with the same title apart by the disk that they are on.
fn name_disks(volumes: &[Volume], found: &mut [Found]) {
    let titles: Vec<_> =
        found.iter().map(|found| (found.entry.kind, found.entry.title.clone())).collect();
    for (one, title) in found.iter_mut().zip(&titles) {
        let has_others = titles.iter().filter(|other| *other == title).count() > 1;
        if matches!(one.entry.kind, Kind::Windows | Kind::MacOs)
            && has_others
            && let Some(title) = &title.1
            && let Some(size) = volumes[one.volume].disk_size()
        {
            one.entry.title = Some(format!("{title} ({} disk)", surtr::size(size)));
        }
    }
}

/// Whether a file system is on a partition of a disk that stays in the machine.
fn is_partition(handle: uefi::Handle) -> bool {
    use uefi::proto::media::block::BlockIO;
    protocol::<BlockIO>(handle)
        .is_ok_and(|disk| disk.media().is_logical_partition() && !disk.media().is_removable_media())
}
