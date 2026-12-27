//! Loads a program and hands the machine to it.

use alloc::{
    boxed::Box,
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::ffi::c_void;

use surtr::{Blake2b, Entry, Kind};
use uefi::{
    Guid, Handle, Identify, Status, boot,
    boot::LoadImageSource,
    guid,
    proto::{
        BootPolicy,
        device_path::{
            DevicePath,
            build::{DevicePathBuilder, media::Vendor},
        },
        loaded_image::LoadedImage,
    },
};

use super::{
    disk::{Reading, Volume, protocol, reason},
    platform,
    seal::Seal,
    seed,
};

/// The files of an entry. They can be read bit by bit while the menu is up, so that nobody
/// waits for the disk once they press Enter.
///
/// They are only read, and not loaded as programs. A firmware with a TPM measures what it
/// loads, and Windows asks for its recovery key if a kernel was measured that didn't start.
pub struct Files {
    /// The kernel. Other programs are left to the firmware to read.
    program: Option<Reading>,
    initrds: Vec<Reading>,
}

impl Files {
    /// Finds the files of an entry. The error names the one that's missing.
    pub fn open(volume: &mut Volume, entry: &Entry, seal: &Seal) -> Result<Files, String> {
        let mut open = |path: &str| {
            volume.reading(path).map_err(|error| format!("{path}: {}", reason(error.status())))
        };
        let program = entry.kind.is_linux().then(|| open(&entry.program)).transpose()?;
        let initrds = entry.initrds.iter().map(|path| {
            let initrd = open(path)?;
            Ok(if seal.is_open() { initrd } else { initrd.hashed() })
        });
        let initrds = initrds.collect::<Result<_, String>>()?;
        Ok(Files { program, initrds })
    }

    /// The size of all of them.
    pub fn size(&self) -> usize {
        self.program.iter().chain(&self.initrds).map(Reading::size).sum()
    }

    /// Reads a little. False once there's nothing left to read, or it can't be.
    pub fn step(&mut self) -> bool {
        let mut files = self.program.iter_mut().chain(&mut self.initrds);
        files.find(|file| !file.is_done()).is_some_and(|file| file.step().is_ok())
    }
}

/// The initrds of the kernel that is about to start, which asks for them through a protocol.
#[repr(C)]
struct Initrd {
    load: unsafe extern "efiapi" fn(*mut Initrd, *const c_void, u8, *mut usize, *mut u8) -> Status,
    files: Vec<Reading>,
}

const LOAD_FILE_2: Guid = guid!("4006c0c1-fcb3-403e-996d-4a6c8724e06d");
/// The path at which Linux looks for its initrd.
const INITRD: Guid = guid!("5568e427-68fc-4f3d-ac74-ca555231cc68");

/// The parts are archives one after the other, each of which has to start at a multiple of 4.
fn padded(size: usize) -> usize {
    size.next_multiple_of(4)
}

unsafe extern "efiapi" fn load_initrd(
    this: *mut Initrd,
    _path: *const c_void,
    boot_policy: u8,
    size: *mut usize,
    buffer: *mut u8,
) -> Status {
    if this.is_null() || size.is_null() {
        return Status::INVALID_PARAMETER;
    }
    if boot_policy != 0 {
        return Status::UNSUPPORTED;
    }
    // SAFETY: Whoever calls this got `this` from the protocol, which is there as long as the
    // `Initrd`. `size` is valid, says the contract of the protocol, and so is a buffer of it.
    let (files, size) = unsafe { (&mut (*this).files, &mut *size) };
    let whole = files.iter().map(|file| padded(file.size())).sum();
    if buffer.is_null() || *size < whole {
        *size = whole;
        return Status::BUFFER_TOO_SMALL;
    }
    *size = whole;
    // SAFETY: As above.
    let mut rest = unsafe { core::slice::from_raw_parts_mut(buffer, whole) };
    for file in files {
        let (part, after) = rest.split_at_mut(padded(file.size()));
        let (bytes, padding) = part.split_at_mut(file.size());
        if let Err(error) = file.copy_to(bytes) {
            return error.status();
        }
        padding.fill(0);
        rest = after;
    }
    Status::SUCCESS
}

/// An initrd that a kernel can ask for, until this is dropped.
struct Offered {
    handle: Handle,
    path: Box<DevicePath>,
    initrd: Box<Initrd>,
}

impl Offered {
    fn new(files: Vec<Reading>) -> uefi::Result<Offered> {
        let mut buffer = Vec::new();
        let path = DevicePathBuilder::with_vec(&mut buffer)
            .push(&Vendor { vendor_guid: INITRD, vendor_defined_data: &[] })
            .and_then(|builder| builder.finalize())
            .map_err(|_| Status::OUT_OF_RESOURCES)?
            .to_boxed();
        let initrd = Box::new(Initrd { load: load_initrd, files });
        // SAFETY: Both stay where they are for as long as the protocols are installed.
        unsafe {
            let handle = boot::install_protocol_interface(
                None,
                &DevicePath::GUID,
                path.as_ffi_ptr().cast(),
            )?;
            let interface = (&raw const *initrd).cast();
            if let Err(error) =
                boot::install_protocol_interface(Some(handle), &LOAD_FILE_2, interface)
            {
                let path = path.as_ffi_ptr().cast();
                let _ = boot::uninstall_protocol_interface(handle, &DevicePath::GUID, path);
                return Err(error);
            }
            Ok(Offered { handle, path, initrd })
        }
    }
}

impl Drop for Offered {
    fn drop(&mut self) {
        // SAFETY: `new` installed exactly these.
        unsafe {
            let interface = (&raw const *self.initrd).cast();
            let _ = boot::uninstall_protocol_interface(self.handle, &LOAD_FILE_2, interface);
            let path = self.path.as_ffi_ptr().cast();
            let _ = boot::uninstall_protocol_interface(self.handle, &DevicePath::GUID, path);
        }
    }
}

/// What the program finds as its arguments.
fn arguments(entry: &Entry, edited: Option<&str>, seal: &Seal) -> Option<String> {
    let mut options = match (edited, entry.kind) {
        (Some(edited), _) => Some(edited.to_string()),
        // The image has its own ones inside.
        (None, Kind::BundledUki) => None,
        (None, _) => entry.options.clone(),
    };
    if entry.kind == Kind::Linux && seal.is_open() {
        for extra in platform::from_host("io.systemd.boot.kernel-cmdline-extra=") {
            let options = options.get_or_insert_default();
            options.push(' ');
            options.push_str(&extra);
        }
    }
    match entry.profile {
        0 => options,
        // This is how the image is told which of its profiles to be.
        profile => Some(format!("@{profile} {}", options.unwrap_or_default())),
    }
}

/// A program in memory, ready to run.
pub struct Loaded {
    image: Handle,
    initrd: Option<Offered>,
    /// The program only has the address of these.
    arguments: Vec<u16>,
}

/// Loads the program of an entry, with everything it needs. The error says what's wrong.
pub fn load(
    volume: &mut Volume,
    entry: &Entry,
    edited: Option<&str>,
    files: Option<Files>,
    seal: &Seal,
) -> Result<Loaded, String> {
    let said = |what: &str| {
        let what = what.to_string();
        move |error: uefi::Error| format!("{what}: {}", reason(error.status()))
    };
    let Files { program, mut initrds } = match files {
        Some(files) => files,
        None => Files::open(volume, entry, seal)?,
    };
    // The kernel comes last, since a TPM measures it even if it doesn't start.
    for (initrd, path) in initrds.iter_mut().zip(&entry.initrds) {
        if let Some(hash) = initrd.hash().map_err(said(path))? {
            seal.check(path, &hash)?;
        }
    }
    let device_tree = match &entry.devicetree {
        Some(path) => {
            let tree = volume.read(path).map_err(said(path))?;
            seal.check(path, &Blake2b::hash(&tree))?;
            Some((path, tree))
        }
        None => None,
    };
    let path = volume.device_path(&entry.program).map_err(said(&entry.program))?;
    let image = match program {
        Some(mut program) => {
            let bytes = program.finish().map_err(said(&entry.program))?;
            let source = LoadImageSource::FromBuffer { buffer: bytes, file_path: Some(&path) };
            boot::load_image(boot::image_handle(), source)
        }
        None => {
            let boot_policy = BootPolicy::ExactMatch;
            let source = LoadImageSource::FromDevicePath { device_path: &path, boot_policy };
            boot::load_image(boot::image_handle(), source)
        }
    };
    let image = image.map_err(|error| match error.status() {
        Status::ACCESS_DENIED | Status::SECURITY_VIOLATION => {
            format!("Secure Boot knows no signature of {}", entry.program)
        }
        _ => said(&entry.program)(error),
    })?;
    let mut loaded = Loaded { image, initrd: None, arguments: Vec::new() };

    if let Some((path, tree)) = device_tree {
        platform::install_device_tree(&tree).map_err(said(path))?;
    }
    if !initrds.is_empty() {
        loaded.initrd = Some(Offered::new(initrds).map_err(said("initrd"))?);
    }
    if let Some(text) = arguments(entry, edited, seal) {
        loaded.arguments = text.encode_utf16().chain([0]).collect();
        let mut image = protocol::<LoadedImage>(image).map_err(said(&entry.program))?;
        let size = size_of_val(loaded.arguments.as_slice()) as u32;
        // SAFETY: `loaded` keeps them until the program is gone.
        unsafe { image.set_load_options(loaded.arguments.as_ptr().cast(), size) };
    }
    Ok(loaded)
}

impl Loaded {
    /// Runs the program. This only comes back if it ends, or never started.
    pub fn run(self) -> uefi::Result {
        boot::start_image(self.image)
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        // One that has run is gone already.
        let _ = boot::unload_image(self.image);
    }
}

/// Everything that only a kernel needs, and only once it really starts.
pub fn prepare(volumes: &mut [Volume], entry: &Entry) {
    if entry.kind.is_linux() {
        // The seed is on the partition that surtr was started from.
        seed::install(&mut volumes[0]);
    }
}
