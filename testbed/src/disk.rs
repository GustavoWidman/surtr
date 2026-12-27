//! Disk images with a GPT and FAT partitions.

use std::{
    fs::File,
    io::{Cursor, Read, Result, Seek, SeekFrom, Write},
    path::Path,
};

use fatfs::{FileSystem, FormatVolumeOptions, FsOptions};

const SECTOR: usize = 512;
const MIB: usize = 1 << 20;

/// The type of the EFI system partition, as it's written on a disk.
pub const ESP: [u8; 16] = *b"\x28\x73\x2a\xc1\x1f\xf8\xd2\x11\xba\x4b\x00\xa0\xc9\x3e\xc9\x3b";
/// The type of the partition that extends it.
pub const XBOOTLDR: [u8; 16] = surtr::gpt::XBOOTLDR;

/// A partition and the files on it.
pub struct Partition {
    pub kind: [u8; 16],
    pub files: Vec<(String, Vec<u8>)>,
    /// The files that nothing may write to.
    pub read_only: Vec<String>,
}

impl Partition {
    pub fn new(kind: [u8; 16]) -> Partition {
        Partition { kind, files: Vec::new(), read_only: Vec::new() }
    }

    /// Adds a file, and the directories on the way to it.
    pub fn file(mut self, path: &str, bytes: impl Into<Vec<u8>>) -> Partition {
        self.files.push((path.to_string(), bytes.into()));
        self
    }
}

/// The size of each partition. Files that don't fit make room for themselves.
fn size(partition: &Partition) -> usize {
    let files: usize = partition.files.iter().map(|(_, bytes)| bytes.len()).sum();
    (files + files / 8).next_multiple_of(MIB) + 16 * MIB
}

/// Writes a disk with these partitions, whose ids are 1, 2 and so on, 16 times each.
pub fn write(path: &Path, partitions: &[Partition]) -> Result<()> {
    let mut disk = File::create(path)?;
    let mut table = vec![0; 128 * 128];
    let mut start = MIB;
    for (index, partition) in partitions.iter().enumerate() {
        let volume = format(partition)?;
        let entry = &mut table[index * 128..][..128];
        entry[..16].copy_from_slice(&partition.kind);
        entry[16..32].fill(index as u8 + 1);
        entry[32..40].copy_from_slice(&((start / SECTOR) as u64).to_le_bytes());
        let last = (start + volume.len()) / SECTOR - 1;
        entry[40..48].copy_from_slice(&(last as u64).to_le_bytes());
        write_sparse(&mut disk, start, &volume)?;
        start += volume.len();
    }
    let sectors = (start + MIB) / SECTOR;
    disk.set_len((sectors * SECTOR) as u64)?;

    // Old programs shall see a disk that is full.
    let mut protective = vec![0; SECTOR];
    protective[450] = 0xee;
    protective[454] = 1;
    protective[458..462].copy_from_slice(&(sectors as u32 - 1).to_le_bytes());
    protective[510..].copy_from_slice(&[0x55, 0xaa]);
    write_sparse(&mut disk, 0, &protective)?;

    let (first, backup) = (1, sectors - 1);
    for (own, other, entries) in [(first, backup, 2), (backup, first, backup - 32)] {
        let mut header = vec![0; 92];
        header[..8].copy_from_slice(b"EFI PART");
        header[8..12].copy_from_slice(&0x10000u32.to_le_bytes());
        header[12..16].copy_from_slice(&92u32.to_le_bytes());
        header[24..32].copy_from_slice(&(own as u64).to_le_bytes());
        header[32..40].copy_from_slice(&(other as u64).to_le_bytes());
        header[40..48].copy_from_slice(&34u64.to_le_bytes());
        header[48..56].copy_from_slice(&(sectors as u64 - 34).to_le_bytes());
        header[56..72].fill(0xd1);
        header[72..80].copy_from_slice(&(entries as u64).to_le_bytes());
        header[80..84].copy_from_slice(&128u32.to_le_bytes());
        header[84..88].copy_from_slice(&128u32.to_le_bytes());
        header[88..92].copy_from_slice(&crc32(&table).to_le_bytes());
        let sum = crc32(&header);
        header[16..20].copy_from_slice(&sum.to_le_bytes());
        write_sparse(&mut disk, own * SECTOR, &header)?;
        write_sparse(&mut disk, entries * SECTOR, &table)?;
    }
    Ok(())
}

fn format(partition: &Partition) -> Result<Vec<u8>> {
    let mut volume = Cursor::new(vec![0; size(partition)]);
    fatfs::format_volume(&mut volume, FormatVolumeOptions::new())?;
    volume.set_position(0);
    {
        let system = FileSystem::new(&mut volume, FsOptions::new())?;
        let root = system.root_dir();
        for (path, bytes) in &partition.files {
            for (at, _) in path.match_indices('/') {
                root.create_dir(&path[..at])?;
            }
            root.create_file(path)?.write_all(bytes)?;
        }
    }
    let mut volume = volume.into_inner();
    for path in &partition.read_only {
        mark_read_only(&mut volume, path);
    }
    Ok(volume)
}

/// Sets the flag in the short entry of a file, which follows the parts of its long name.
fn mark_read_only(volume: &mut [u8], path: &str) {
    let name: Vec<u16> = path.rsplit('/').next().unwrap_or(path).encode_utf16().collect();
    // The part with the start of the name is the last one before the short entry.
    let start: Vec<u8> = name.iter().take(5).flat_map(|unit| unit.to_le_bytes()).collect();
    let entries = volume.len() / 32;
    let at = (0..entries)
        .find(|index| {
            let entry = &volume[index * 32..][..32];
            entry[11] == 0x0f && entry[0] & 0x3f == 1 && entry[1..].starts_with(&start)
        })
        .expect("the file is there");
    volume[(at + 1) * 32 + 11] |= 1;
}

/// The names of the files in a directory of a partition, in order.
pub fn list(disk: &Path, partition: usize, directory: &str) -> Vec<String> {
    let mut volume = Cursor::new(read_partition(disk, partition));
    let system = FileSystem::new(&mut volume, FsOptions::new()).unwrap();
    let directory = system.root_dir().open_dir(directory).unwrap();
    let mut names: Vec<String> = directory.iter().map(|entry| entry.unwrap().file_name()).collect();
    names.retain(|name| name != "." && name != "..");
    names.sort();
    names
}

/// The bytes of a file on a partition.
pub fn read(disk: &Path, partition: usize, path: &str) -> Vec<u8> {
    let mut volume = Cursor::new(read_partition(disk, partition));
    let system = FileSystem::new(&mut volume, FsOptions::new()).unwrap();
    let mut bytes = Vec::new();
    system.root_dir().open_file(path).unwrap().read_to_end(&mut bytes).unwrap();
    bytes
}

fn read_partition(disk: &Path, partition: usize) -> Vec<u8> {
    let mut disk = File::open(disk).unwrap();
    let mut entry = [0; 128];
    disk.seek(SeekFrom::Start((2 * SECTOR + partition * 128) as u64)).unwrap();
    disk.read_exact(&mut entry).unwrap();
    let sector = |at: usize| u64::from_le_bytes(entry[at..at + 8].try_into().unwrap());
    let (first, last) = (sector(32), sector(40));
    let mut volume = vec![0; (last + 1 - first) as usize * SECTOR];
    disk.seek(SeekFrom::Start(first * SECTOR as u64)).unwrap();
    disk.read_exact(&mut volume).unwrap();
    volume
}

/// Leaves out what is zero, which takes no room on the disk.
fn write_sparse(file: &mut File, start: usize, bytes: &[u8]) -> Result<()> {
    for (index, block) in bytes.chunks(4096).enumerate() {
        if block.iter().any(|&byte| byte != 0) {
            file.seek(SeekFrom::Start((start + index * 4096) as u64))?;
            file.write_all(block)?;
        }
    }
    Ok(())
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |sum, &byte| {
        (0..8).fold(sum ^ u32::from(byte), |sum, _| {
            if sum & 1 == 1 { sum >> 1 ^ 0xedb8_8320 } else { sum >> 1 }
        })
    })
}
