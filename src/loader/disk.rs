//! Partitions and the files on them.

use alloc::{
    boxed::Box,
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::{ops::Deref, ptr::NonNull, slice};

use surtr::{Blake2b, Hash, gpt};
use uefi::{
    CString16, Handle, Status,
    boot::{
        self, AllocateType, MemoryType, OpenProtocolAttributes, OpenProtocolParams, PAGE_SIZE,
        ScopedProtocol,
    },
    proto::{
        ProtocolPointer,
        device_path::{
            DevicePath, DevicePathNodeEnum, DeviceSubType, DeviceType,
            build::{DevicePathBuilder, media::FilePath},
        },
        media::{
            block::BlockIO,
            file::{Directory, File, FileAttribute, FileInfo, FileMode, RegularFile},
            fs::SimpleFileSystem,
        },
    },
    runtime::Time,
};

/// Uses a protocol next to whoever else does.
pub fn protocol<P: ProtocolPointer + ?Sized>(handle: Handle) -> uefi::Result<ScopedProtocol<P>> {
    let params = OpenProtocolParams { handle, agent: boot::image_handle(), controller: None };
    // SAFETY: surtr runs alone. Nothing takes a protocol away while it uses it, since it only
    // starts drivers before it uses any but the one of its own partition.
    unsafe { boot::open_protocol(params, OpenProtocolAttributes::GetProtocol) }
}

/// What the firmware says went wrong, in a word.
pub fn reason(status: Status) -> String {
    format!("{status}")
}

/// Memory in whole pages, as firmware likes to read into it.
pub struct Pages {
    start: NonNull<u8>,
    size: usize,
    count: usize,
}

impl Pages {
    /// So many bytes of `kind`, with whatever was in them before.
    pub fn new(size: usize, kind: MemoryType) -> uefi::Result<Pages> {
        let count = size.div_ceil(PAGE_SIZE).max(1);
        let start = boot::allocate_pages(AllocateType::AnyPages, kind, count)?;
        Ok(Pages { start, size, count })
    }

    /// Where a part of them starts.
    fn part(&mut self, from: usize, to: usize) -> &mut [u8] {
        assert!(from <= to && to <= self.size);
        // SAFETY: The range is within the pages, whose bytes may have any value.
        unsafe { slice::from_raw_parts_mut(self.start.as_ptr().add(from), to - from) }
    }

    /// All of them.
    pub fn bytes(&mut self) -> &mut [u8] {
        self.part(0, self.size)
    }

    /// Gives the pages to the system, which finds them at this address.
    pub fn leak(self) -> NonNull<u8> {
        let start = self.start;
        core::mem::forget(self);
        start
    }
}

impl Deref for Pages {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: As in `part`.
        unsafe { slice::from_raw_parts(self.start.as_ptr(), self.size) }
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        // SAFETY: `new` got exactly these, and nothing borrows them any more.
        let _ = unsafe { boot::free_pages(self.start, self.count) };
    }
}

/// A file that is read piece by piece.
pub struct Reading {
    file: RegularFile,
    size: usize,
    pages: Option<Pages>,
    done: usize,
    hash: Option<Blake2b>,
}

/// The bytes read in one go. Some firmware fails at more.
const PIECE: usize = 1 << 20;

impl Reading {
    /// Hashes the file while it's read.
    pub fn hashed(self) -> Reading {
        Reading { hash: Some(Blake2b::default()), ..self }
    }

    /// The size of the file.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Whether all of it is in memory.
    pub fn is_done(&self) -> bool {
        self.done == self.size && self.pages.is_some()
    }

    /// Reads the next piece into memory of its own.
    pub fn step(&mut self) -> uefi::Result {
        if self.pages.is_none() {
            self.pages = Some(Pages::new(self.size, MemoryType::LOADER_DATA)?);
        }
        let (from, to) = (self.done, self.size.min(self.done + PIECE));
        if let Some(pages) = &mut self.pages
            && from < to
        {
            let piece = pages.part(from, to);
            read_exact(&mut self.file, piece)?;
            if let Some(hash) = &mut self.hash {
                hash.update(piece);
            }
            self.done = to;
        }
        Ok(())
    }

    /// Reads all of it.
    pub fn finish(&mut self) -> uefi::Result<&[u8]> {
        while !self.is_done() {
            self.step()?;
        }
        self.pages.as_deref().ok_or(Status::ABORTED.into())
    }

    /// The hash of the whole file as it is in memory, if it was to be hashed.
    pub fn hash(&mut self) -> uefi::Result<Option<Hash>> {
        if self.hash.is_some() {
            self.finish()?;
        }
        Ok(self.hash.clone().map(Blake2b::finish))
    }

    /// Puts the whole file into `buffer`, which is as large as it. What has been read already
    /// is copied, and the rest goes straight to its place.
    pub fn copy_to(&mut self, buffer: &mut [u8]) -> uefi::Result {
        let mut done = 0;
        if let Some(pages) = self.pages.take() {
            done = core::mem::take(&mut self.done);
            buffer[..done].copy_from_slice(&pages[..done]);
        }
        self.file.set_position(done as u64)?;
        read_exact(&mut self.file, &mut buffer[done..])
    }
}

fn read_exact(file: &mut RegularFile, buffer: &mut [u8]) -> uefi::Result {
    for piece in buffer.chunks_mut(PIECE) {
        if file.read(piece)? != piece.len() {
            return Err(Status::END_OF_FILE.into());
        }
    }
    Ok(())
}

/// A file that can be written.
pub struct Writable {
    file: RegularFile,
    /// What was in it when it was opened.
    pub bytes: Vec<u8>,
}

impl Writable {
    /// Replaces the start of it, and waits until that is on the disk.
    pub fn overwrite(&mut self, bytes: &[u8]) -> uefi::Result {
        self.file.set_position(0)?;
        self.file.write(bytes).map_err(|error| error.status())?;
        self.file.flush()
    }
}

/// A file system.
pub struct Volume {
    /// The partition.
    pub handle: Handle,
    root: Directory,
}

/// A file in a directory.
pub struct Listed {
    pub name: String,
    pub attributes: FileAttribute,
    size: usize,
}

/// A directory, which stays open so that the firmware finds it once and not for every file.
pub struct Folder {
    directory: Directory,
    pub files: Vec<Listed>,
}

impl Folder {
    /// The bytes of a small file.
    pub fn read(&mut self, index: usize) -> uefi::Result<Vec<u8>> {
        let Listed { name, size, .. } = &self.files[index];
        if *size > SMALL {
            return Err(Status::BAD_BUFFER_SIZE.into());
        }
        let mut bytes = alloc::vec![0; *size];
        read_exact(&mut open(&mut self.directory, name, FileMode::Read)?, &mut bytes)?;
        Ok(bytes)
    }
}

/// The most that is read of a file with settings.
const SMALL: usize = 16 << 20;

fn open(directory: &mut Directory, path: &str, mode: FileMode) -> uefi::Result<RegularFile> {
    let path = CString16::try_from(path).map_err(|_| Status::INVALID_PARAMETER)?;
    let file = directory.open(&path, mode, FileAttribute::empty())?;
    file.into_regular_file().ok_or(Status::NOT_FOUND.into())
}

impl Volume {
    pub fn open(handle: Handle) -> uefi::Result<Volume> {
        let root = protocol::<SimpleFileSystem>(handle)?.open_volume()?;
        Ok(Volume { handle, root })
    }

    fn open_file(&mut self, path: &str, mode: FileMode) -> uefi::Result<RegularFile> {
        open(&mut self.root, path, mode)
    }

    /// Whether there is a file at `path`.
    pub fn has(&mut self, path: &str) -> bool {
        self.open_file(path, FileMode::Read).is_ok()
    }

    /// A file, of which nothing is read yet.
    pub fn reading(&mut self, path: &str) -> uefi::Result<Reading> {
        let mut file = self.open_file(path, FileMode::Read)?;
        file.set_position(RegularFile::END_OF_FILE)?;
        let size = file.get_position()? as usize;
        file.set_position(0)?;
        Ok(Reading { file, size, pages: None, done: 0, hash: None })
    }

    /// The bytes of a small file.
    pub fn read(&mut self, path: &str) -> uefi::Result<Vec<u8>> {
        let mut reading = self.reading(path)?;
        if reading.size > SMALL {
            return Err(Status::BAD_BUFFER_SIZE.into());
        }
        let mut bytes = alloc::vec![0; reading.size];
        read_exact(&mut reading.file, &mut bytes)?;
        Ok(bytes)
    }

    /// The text of a small file.
    pub fn read_text(&mut self, path: &str) -> uefi::Result<String> {
        self.read(path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Bytes from the middle of a file, or fewer if it ends before.
    pub fn read_part(&mut self, path: &str, offset: u64, size: usize) -> uefi::Result<Vec<u8>> {
        let mut file = self.open_file(path, FileMode::Read)?;
        file.set_position(offset)?;
        let mut bytes = alloc::vec![0; size];
        let read = file.read(&mut bytes)?;
        bytes.truncate(read);
        Ok(bytes)
    }

    /// The files in a directory whose names end in `suffix`. `None` if there's no such directory.
    pub fn folder(&mut self, path: &str, suffix: &str) -> Option<Folder> {
        let path = CString16::try_from(path).ok()?;
        let file = self.root.open(&path, FileMode::Read, FileAttribute::empty()).ok()?;
        let mut directory = file.into_directory()?;
        let mut files = Vec::new();
        // The longest name takes 512 bytes, after 80 for the rest. Asking for the size first
        // would have the firmware look at each file twice.
        let mut storage = [0u64; 128];
        // SAFETY: Any byte of the words may be written, and they aren't used otherwise.
        let storage = unsafe {
            slice::from_raw_parts_mut(storage.as_mut_ptr().cast::<u8>(), size_of_val(&storage))
        };
        while let Ok(Some(info)) = directory.read_entry(storage) {
            let name = info.file_name().to_string();
            let start = name.len().saturating_sub(suffix.len());
            let ends = name.get(start..).is_some_and(|end| end.eq_ignore_ascii_case(suffix));
            if ends && !info.is_directory() {
                let size = info.file_size() as usize;
                files.push(Listed { name, attributes: info.attribute(), size });
            }
        }
        Some(Folder { directory, files })
    }

    /// Gives a file another name in the same directory, and waits until that is on the disk.
    pub fn rename(&mut self, path: &str, name: &str) -> uefi::Result {
        let mut file = self.open_file(path, FileMode::ReadWrite)?;
        let info: Box<FileInfo> = file.get_boxed_info()?;
        let name = CString16::try_from(name).map_err(|_| Status::INVALID_PARAMETER)?;
        // The numbers in front of the name take 80 bytes. The words are for their alignment.
        let mut storage = alloc::vec![0u64; (80 + name.num_bytes()).div_ceil(8) + 2];
        let size = storage.len() * 8;
        // SAFETY: Any byte of the words may be written, and they aren't used otherwise.
        let storage = unsafe { slice::from_raw_parts_mut(storage.as_mut_ptr().cast(), size) };
        let renamed = FileInfo::new(
            storage,
            info.file_size(),
            info.physical_size(),
            // These say to leave the times alone. Firmware refuses the ones of files that were
            // written by a computer without a clock.
            Time::invalid(),
            Time::invalid(),
            Time::invalid(),
            info.attribute(),
            &name,
        )
        .map_err(|_| Status::INVALID_PARAMETER)?;
        file.set_info(renamed)?;
        file.flush()
    }

    /// A small file that is there already and can be written, with what's in it.
    pub fn writable(&mut self, path: &str) -> uefi::Result<Writable> {
        let mut file = self.open_file(path, FileMode::ReadWrite)?;
        let mut bytes = alloc::vec![0; 4096];
        let read = file.read(&mut bytes)?;
        bytes.truncate(read);
        Ok(Writable { file, bytes })
    }

    /// The path of a file for the firmware.
    pub fn device_path(&self, path: &str) -> uefi::Result<Box<DevicePath>> {
        let path = CString16::try_from(path).map_err(|_| Status::INVALID_PARAMETER)?;
        let device = protocol::<DevicePath>(self.handle)?;
        let mut bytes = Vec::new();
        let mut builder = DevicePathBuilder::with_vec(&mut bytes);
        for node in device.node_iter() {
            builder = builder.push(&node).map_err(|_| Status::OUT_OF_RESOURCES)?;
        }
        let whole = builder
            .push(&FilePath { path_name: &path })
            .and_then(|builder| builder.finalize())
            .map_err(|_| Status::OUT_OF_RESOURCES)?;
        Ok(whole.to_boxed())
    }

    /// The GUID of the partition, as text.
    pub fn partition(&self) -> Option<String> {
        let device = protocol::<DevicePath>(self.handle).ok()?;
        Some(partition_name(hard_drive(&device)?.1))
    }

    /// The bytes that the whole disk holds.
    pub fn disk_size(&self) -> Option<u64> {
        let device = protocol::<DevicePath>(self.handle).ok()?;
        let (before, _) = hard_drive(&device)?;
        let mut path = device.as_bytes()[..before].to_vec();
        path.extend(END);
        let disk = protocol::<BlockIO>(locate::<BlockIO>(&path)?).ok()?;
        Some((disk.media().last_block() + 1) * u64::from(disk.media().block_size()))
    }

    /// The partition on the same disk that extends this one, if there is one.
    pub fn extension(&self) -> Option<Volume> {
        let device = protocol::<DevicePath>(self.handle).ok()?;
        let (before, _) = hard_drive(&device)?;
        // The path without the partition is that of the disk.
        let mut path = device.as_bytes()[..before].to_vec();
        path.extend(END);
        let handle = locate::<BlockIO>(&path)?;
        let partition = extended(handle)?;
        path.truncate(before);
        path.extend(partition);
        path.extend(END);
        Volume::open(locate::<SimpleFileSystem>(&path)?).ok()
    }
}

/// The GUID of a partition as text.
pub fn partition_name(id: [u8; 16]) -> String {
    uefi::Guid::from_bytes(id).to_string().to_lowercase()
}

/// The node that ends a path.
const END: [u8; 4] = [0x7f, 0xff, 4, 0];

/// The handle at exactly this path.
fn locate<P: ProtocolPointer + ?Sized>(path: &[u8]) -> Option<Handle> {
    let mut rest = <&DevicePath>::try_from(path).ok()?;
    let handle = boot::locate_device_path::<P>(&mut rest).ok()?;
    rest.node_iter().next().is_none().then_some(handle)
}

/// Where the node of a partition is in a path, and the GUID in it.
fn hard_drive(path: &DevicePath) -> Option<(usize, [u8; 16])> {
    let mut at = 0;
    for node in path.node_iter() {
        if node.full_type() == (DeviceType::MEDIA, DeviceSubType::MEDIA_HARD_DRIVE) {
            let DevicePathNodeEnum::MediaHardDrive(drive) = node.as_enum().ok()? else {
                return None;
            };
            use uefi::proto::device_path::media::PartitionSignature;
            let PartitionSignature::Guid(id) = drive.partition_signature() else { return None };
            return Some((at, id.to_bytes()));
        }
        at += usize::from(node.length());
    }
    None
}

/// The node for the path of the extended boot loader partition of a disk.
fn extended(disk: Handle) -> Option<[u8; 42]> {
    let mut disk = protocol::<BlockIO>(disk).ok()?;
    let (id, block, last) = {
        let media = disk.media();
        if media.is_logical_partition() || !media.is_media_present() {
            return None;
        }
        (media.media_id(), media.block_size() as usize, media.last_block())
    };
    // Pages are aligned well enough for any disk.
    let mut read = |start: u64, size: usize| {
        let mut pages =
            Pages::new(size.next_multiple_of(block.max(512)), MemoryType::LOADER_DATA).ok()?;
        disk.read_blocks(id, start, pages.bytes()).ok()?;
        Some(pages)
    };
    // The end of the disk has a copy of the table, in case the first one is damaged.
    let partition = [1, last].into_iter().find_map(|at| {
        let header = gpt::Header::parse(&read(at, block)?)?;
        Some(header.find(&read(header.entries, header.length)?, &gpt::XBOOTLDR))
    })??;
    let mut node = [0; 42];
    node[..4].copy_from_slice(&[4, 1, 42, 0]);
    node[4..8].copy_from_slice(&partition.number.to_le_bytes());
    node[8..16].copy_from_slice(&partition.start.to_le_bytes());
    node[16..24].copy_from_slice(&partition.blocks.to_le_bytes());
    node[24..40].copy_from_slice(&partition.id);
    node[40..].copy_from_slice(&[2, 2]);
    Some(node)
}

/// The path of a file from the root of its partition, in the path that the firmware has of it.
pub fn file_path(path: &DevicePath) -> String {
    let mut text = String::new();
    for node in path.node_iter() {
        if let Ok(DevicePathNodeEnum::MediaFilePath(file)) = node.as_enum()
            && let Ok(name) = file.path_name().to_cstring16()
        {
            if !text.ends_with('\\') && !name.to_string().starts_with('\\') {
                text.push('\\');
            }
            text.push_str(&name.to_string());
        }
    }
    text
}
