//! `loader/surtr.conf`, which says what the menu looks like.
//!
//! It's a file of its own since `bootctl` complains about lines in `loader.conf` that
//! systemd-boot doesn't know.

use super::Color;
use crate::text::{boolean, pairs};

/// How the menu looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// `background`, as `#rrggbb`. If it's light, the text on it is dark and there is no sword.
    pub background: Color,
    /// `sword`: whether there's a picture next to the menu. The menu is in the middle of the
    /// screen without it.
    pub sword: bool,
    /// `animation`: whether the picture moves.
    pub animation: bool,
}

impl Default for Look {
    fn default() -> Look {
        Look { background: Color(0x100c0b), sword: true, animation: true }
    }
}

impl Look {
    /// Reads `surtr.conf`. A line that makes no sense changes nothing.
    pub fn parse(text: &str) -> Look {
        let mut look = Look::default();
        for (key, value) in pairs(text, &[' ', '\t']) {
            match key {
                "background" => look.background = color(value).unwrap_or(look.background),
                "sword" => look.sword = boolean(value).unwrap_or(look.sword),
                "animation" => look.animation = boolean(value).unwrap_or(look.animation),
                _ => {}
            }
        }
        look
    }

    pub(super) fn is_light(&self) -> bool {
        let part = |shift: u32| self.background.0 >> shift & 0xff;
        // How bright the eye finds red, green and blue, of 256 parts.
        part(16) * 54 + part(8) * 183 + part(0) * 19 > 120 * 256
    }
}

fn color(value: &str) -> Option<Color> {
    let digits = value.strip_prefix('#').unwrap_or(value);
    let is_hex = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    is_hex.then(|| u32::from_str_radix(digits, 16).ok().map(Color))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_settings() {
        assert_eq!(Look::parse(""), Look::default());
        let look = Look::parse("# mine\nbackground #F4efe6\nsword no\nanimation off\n");
        assert_eq!(look, Look { background: Color(0xf4efe6), sword: false, animation: false });
        assert!(look.is_light() && !Look::default().is_light());
        let nonsense = "background red\nbackground #12345\nbackground +12345\nsword maybe\ncolor 1";
        assert_eq!(Look::parse(nonsense), Look::default());
    }
}
