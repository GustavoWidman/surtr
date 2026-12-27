//! `loader/loader.conf`.

use alloc::string::String;

use crate::text::{boolean, pairs};

/// How long the menu waits before it starts an entry by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timeout {
    /// No menu, and no key brings it up.
    Disabled,
    /// No menu, unless a key is held down.
    Hidden,
    /// The menu, for this many seconds.
    Seconds(u32),
    /// The menu, until someone picks an entry.
    Forced,
}

impl Timeout {
    /// Reads a timeout as `loader.conf`, the `LoaderConfigTimeout` variables and SMBIOS have it.
    pub fn parse(value: &str) -> Option<Timeout> {
        match value {
            "menu-disabled" => Some(Timeout::Disabled),
            "menu-hidden" => Some(Timeout::Hidden),
            "menu-force" => Some(Timeout::Forced),
            _ => match value.parse().ok()? {
                0 => Some(Timeout::Hidden),
                u32::MAX => Some(Timeout::Forced),
                seconds => Some(Timeout::Seconds(seconds)),
            },
        }
    }
}

impl core::fmt::Display for Timeout {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Timeout::Disabled => f.write_str("menu-disabled"),
            Timeout::Hidden => f.write_str("menu-hidden"),
            Timeout::Seconds(seconds) => write!(f, "{seconds}"),
            Timeout::Forced => f.write_str("menu-force"),
        }
    }
}

/// What `default` and `preferred` name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// `@saved`: the entry of the last boot.
    Saved,
    /// The first entry whose id matches this shell pattern, in small letters.
    Pattern(String),
}

impl Pick {
    /// Reads `value`. `None` for a name with an `@` that has no meaning.
    pub fn parse(value: &str) -> Option<Pick> {
        if value.eq_ignore_ascii_case("@saved") {
            Some(Pick::Saved)
        } else if value.is_empty() || value.starts_with('@') {
            None
        } else {
            Some(Pick::Pattern(value.to_lowercase()))
        }
    }
}

/// What to do about the screen's resolution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConsoleMode {
    /// Leave the one that the firmware set.
    #[default]
    Keep,
    /// Set the largest.
    Max,
}

/// Whether to restart the machine when an entry could not be started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RebootOnError {
    /// Go back to the menu.
    No,
    /// Restart.
    Yes,
    /// Restart if the entry has tries left, so they run out and another entry gets its turn.
    #[default]
    Auto,
}

/// The settings in `loader.conf`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// `timeout`, if it's set. The menu stays hidden otherwise.
    pub timeout: Option<Timeout>,
    /// `default`: the entry to start by itself.
    pub default: Option<Pick>,
    /// `preferred`: goes before `default`, as long as the entry has tries left.
    pub preferred: Option<Pick>,
    /// `editor`: whether the command line can be edited in the menu.
    pub editor: bool,
    /// `auto-entries`: whether to look for Windows, macOS, a shell and a fallback loader.
    pub auto_entries: bool,
    /// `auto-firmware`: whether the menu has the firmware's setup.
    pub auto_firmware: bool,
    /// `auto-reboot`: whether the menu has an entry that restarts the machine.
    pub auto_reboot: bool,
    /// `auto-poweroff`: whether the menu has an entry that turns the machine off.
    pub auto_poweroff: bool,
    /// `reboot-on-error`.
    pub reboot_on_error: RebootOnError,
    /// `console-mode`.
    pub console_mode: ConsoleMode,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            timeout: None,
            default: None,
            preferred: None,
            editor: true,
            auto_entries: true,
            auto_firmware: true,
            auto_reboot: false,
            auto_poweroff: false,
            reboot_on_error: RebootOnError::default(),
            console_mode: ConsoleMode::default(),
        }
    }
}

impl Config {
    /// Reads `loader.conf`. A setting that is unknown or makes no sense changes nothing, since
    /// a machine that doesn't boot is worse than one that ignores a line.
    pub fn parse(text: &str) -> Config {
        let mut config = Config::default();
        for (key, value) in pairs(text, &[' ', '\t']) {
            match key {
                "timeout" => config.timeout = Timeout::parse(value).or(config.timeout),
                "default" => config.default = Pick::parse(value).or(config.default),
                "preferred" => config.preferred = Pick::parse(value).or(config.preferred),
                "editor" => set(&mut config.editor, value),
                "auto-entries" => set(&mut config.auto_entries, value),
                "auto-firmware" => set(&mut config.auto_firmware, value),
                "auto-reboot" => set(&mut config.auto_reboot, value),
                "auto-poweroff" => set(&mut config.auto_poweroff, value),
                "reboot-on-error" => {
                    config.reboot_on_error = match boolean(value) {
                        Some(true) => RebootOnError::Yes,
                        Some(false) => RebootOnError::No,
                        None if value == "auto" => RebootOnError::Auto,
                        None => config.reboot_on_error,
                    }
                }
                // The other values are modes of the text console, which surtr draws no menu on.
                "console-mode" => {
                    config.console_mode =
                        if value == "max" { ConsoleMode::Max } else { ConsoleMode::Keep }
                }
                _ => {}
            }
        }
        config
    }
}

fn set(setting: &mut bool, value: &str) {
    *setting = boolean(value).unwrap_or(*setting);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_nixos_writes() {
        let config = Config::parse(
            "timeout 5\npreferred nixos-AB12.conf\ndefault nixos-*\neditor 0\nconsole-mode keep\n",
        );
        assert_eq!(
            config,
            Config {
                timeout: Some(Timeout::Seconds(5)),
                default: Some(Pick::Pattern("nixos-*".into())),
                preferred: Some(Pick::Pattern("nixos-ab12.conf".into())),
                editor: false,
                ..Config::default()
            }
        );
    }

    #[test]
    fn keeps_what_it_has_when_a_value_makes_no_sense() {
        let config = Config::parse(
            "timeout 3\ntimeout soon\ndefault a\ndefault @last\neditor maybe\nreboot-on-error ?\n",
        );
        assert_eq!(config.timeout, Some(Timeout::Seconds(3)));
        assert_eq!(config.default, Some(Pick::Pattern("a".into())));
        assert!(config.editor);
        assert_eq!(config.reboot_on_error, RebootOnError::Auto);
    }

    #[test]
    fn reads_every_kind_of_timeout() {
        for (value, timeout) in [
            ("0", Timeout::Hidden),
            ("menu-hidden", Timeout::Hidden),
            ("menu-disabled", Timeout::Disabled),
            ("menu-force", Timeout::Forced),
            ("4294967295", Timeout::Forced),
            ("7", Timeout::Seconds(7)),
        ] {
            assert_eq!(Timeout::parse(value), Some(timeout));
        }
        for value in ["", "-1", "1.5", "4294967296"] {
            assert_eq!(Timeout::parse(value), None, "{value}");
        }
    }
}
