//! The seal of a signed surtr, which says what it may go by.
//!
//! With Secure Boot, the firmware checks the signature of surtr and of each program that surtr
//! has it load. Entry files, initrds and device trees have no signature. So `surtr-install
//! --sign` writes a list with a hash of each, and the hash of the list goes into surtr before
//! surtr is signed. Whoever changes one of these files would have to sign surtr again.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use surtr::{Blake2b, Hash, hashes, parse_hash};

use super::disk::{Volume, reason};

/// What the installer looks for, and the hash of the list after it. Zeros are no seal.
#[used]
#[unsafe(link_section = ".seal")]
static SEAL: [u8; MARK.len() + DIGITS + 1] = {
    let mut bytes = [b'0'; MARK.len() + DIGITS + 1];
    let (mark, _) = bytes.split_at_mut(MARK.len());
    mark.copy_from_slice(MARK);
    bytes[MARK.len() + DIGITS] = b'\n';
    bytes
};
const MARK: &[u8] = b"#### surtr seal: ";
const DIGITS: usize = 2 * size_of::<Hash>();

/// Which files surtr may go by.
pub enum Seal {
    /// All that it finds.
    Open,
    /// Those with one of these hashes.
    Closed(Vec<Hash>),
    /// None, because there is something wrong with the list.
    Broken(String),
}

impl Seal {
    /// Reads the list from the partition that surtr was started from.
    pub fn read(volume: &mut Volume) -> Seal {
        // SAFETY: A static can be read. The compiler must not take the zeros for what is there.
        let seal = unsafe { (&raw const SEAL).read_volatile() };
        let digits = &seal[MARK.len()..][..DIGITS];
        if digits.iter().all(|&digit| digit == b'0') {
            return Seal::Open;
        }
        let digits = String::from_utf8_lossy(digits);
        let path = format!("\\EFI\\surtr\\{digits}.sums");
        match volume.read(&path) {
            Ok(list) if Some(Blake2b::hash(&list)) == parse_hash(&digits) => {
                Seal::Closed(hashes(&String::from_utf8_lossy(&list)).collect())
            }
            Ok(_) => Seal::Broken("The list of signed files was changed.".to_string()),
            Err(error) => {
                Seal::Broken(format!("The list of signed files: {}", reason(error.status())))
            }
        }
    }

    /// Whether files are not checked at all.
    pub fn is_open(&self) -> bool {
        matches!(self, Seal::Open)
    }

    /// Says what's wrong with the file `name`, whose hash this is, unless it may be used.
    pub fn check(&self, name: &str, hash: &Hash) -> Result<(), String> {
        match self {
            Seal::Open => Ok(()),
            Seal::Closed(list) if list.contains(hash) => Ok(()),
            Seal::Closed(_) => Err(format!("{name} is not one of the signed files.")),
            Seal::Broken(what) => Err(what.clone()),
        }
    }
}
