//! The menu as a picture. Everything is in whole numbers, since code for UEFI on x86_64 has no
//! floating point registers.

mod canvas;
mod font;
mod horizon;
mod scene;

pub use canvas::{Canvas, Color};
pub use font::{Font, MEDIUM, MONO, REGULAR};
pub use horizon::{FULL, Horizon};
pub use scene::Scene;
