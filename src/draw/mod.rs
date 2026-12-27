//! The menu as a picture. Everything is in whole numbers, since code for UEFI on x86_64 has no
//! floating point registers.

mod blaze;
mod canvas;
mod font;
mod look;
mod marks;
mod scene;

pub use blaze::{Blaze, FULL};
pub use canvas::{Canvas, Color};
pub use font::{Font, MARKS_BOLD, MONO, NAMES};
pub use look::Look;
pub use marks::{ACROSS, DOWN, Marks, marks};
pub use scene::{Area, Scene};
