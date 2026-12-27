//! The order of the entries, and the one that starts by itself.

use alloc::string::String;
use core::cmp::{Ordering, Reverse};

use crate::{Config, Entry, Pick, Timeout, compare_versions, matches};

/// What the running system left in EFI variables for the next boot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Variables {
    /// `LoaderEntryOneShot`: starts this entry once.
    pub one_shot: Option<String>,
    /// `LoaderEntryPreferred`, which goes before the setting in `loader.conf`.
    pub preferred: Option<Pick>,
    /// `LoaderEntryDefault`, which goes before the setting in `loader.conf`.
    pub default: Option<Pick>,
    /// `LoaderEntryLastBooted`, which is what `@saved` stands for.
    pub last_booted: Option<String>,
    /// `LoaderConfigTimeout`, which goes before the setting in `loader.conf`.
    pub timeout: Option<Timeout>,
}

/// The setting that an entry was chosen by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It was asked for once.
    OneShot,
    /// The variable for the preferred entry names it.
    PreferredVariable,
    /// `preferred` in `loader.conf` names it.
    Preferred,
    /// The variable for the default entry names it.
    DefaultVariable,
    /// `default` in `loader.conf` names it.
    Default,
    /// Nothing names an entry that is there, and this one is the first.
    First,
    /// Someone picked it in the menu. [`choose`] never says this.
    Picked,
}

impl Why {
    pub(crate) const ALL: [Why; 7] = [
        Why::OneShot,
        Why::PreferredVariable,
        Why::Preferred,
        Why::DefaultVariable,
        Why::Default,
        Why::First,
        Why::Picked,
    ];

    /// One word for it.
    pub fn as_str(self) -> &'static str {
        match self {
            Why::OneShot => "one-shot",
            Why::PreferredVariable => "preferred-variable",
            Why::Preferred => "preferred",
            Why::DefaultVariable => "default-variable",
            Why::Default => "default",
            Why::First => "first",
            Why::Picked => "picked",
        }
    }
}

/// The entry to start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    /// Its place among the entries.
    pub index: usize,
    /// How it came to that.
    pub why: Why,
}

/// The order of the menu, newest first. Entries without a try left go to the end, and those
/// without a sort key behind those with one.
pub fn order(a: &Entry, b: &Entry) -> Ordering {
    fn version(entry: &Entry) -> &str {
        entry.version.as_deref().unwrap_or_default()
    }
    fn image(entry: &Entry) -> &str {
        entry.image_id.as_deref().unwrap_or(&entry.id)
    }
    let mut order =
        has_try(b).cmp(&has_try(a)).then_with(|| a.sort_key.is_none().cmp(&b.sort_key.is_none()));
    if a.sort_key.is_some() && b.sort_key.is_some() {
        order = order
            .then_with(|| a.sort_key.cmp(&b.sort_key))
            .then_with(|| a.machine_id.cmp(&b.machine_id))
            .then_with(|| compare_versions(version(b), version(a)))
            .then_with(|| a.profile.cmp(&b.profile));
    }
    order
        .then_with(|| compare_versions(image(b), image(a)))
        .then_with(|| a.profile.cmp(&b.profile))
        .then_with(|| match (a.tries, b.tries) {
            (Some(a), Some(b)) => (Reverse(a.left), a.done).cmp(&(Reverse(b.left), b.done)),
            _ => Ordering::Equal,
        })
}

/// Picks the entry to start by itself. `entries` are in the [`order`] of the menu.
///
/// The first of these that names an entry wins:
///
/// 1. the entry asked for once,
/// 2. the preferred one, unless it has no try left,
/// 3. the default one, tries or not,
/// 4. the first that is a system.
///
/// For 2 and 3 a variable goes before `loader.conf`. That is how systemd-boot does it, but for
/// two things. It takes a [tool](Entry::is_tool) for a system, so memtest86 may come first in 4.
/// And it doesn't have [`Entry::passed_over`]: an entry whose try could not be written to disk
/// would start for ever if it's broken, so 2 to 4 leave it out.
pub fn choose<E: AsRef<Entry>>(
    entries: &[E],
    config: &Config,
    variables: &Variables,
) -> Option<Choice> {
    let find = |pick: Option<&Pick>, usable: fn(&Entry) -> bool| {
        let pattern = match pick? {
            Pick::Pattern(pattern) => pattern,
            Pick::Saved => variables.last_booted.as_ref()?,
        };
        position(entries, |entry| usable(entry) && is_named(entry, pattern))
    };
    let preferred = |pick| find(pick, |entry| !entry.passed_over && has_try(entry));
    let default = |pick| find(pick, |entry| !entry.passed_over);

    let one_shot = variables
        .one_shot
        .as_ref()
        .and_then(|pattern| position(entries, |entry| is_named(entry, &pattern.to_lowercase())));
    [
        (one_shot, Why::OneShot),
        (preferred(variables.preferred.as_ref()), Why::PreferredVariable),
        (preferred(config.preferred.as_ref()), Why::Preferred),
        (default(variables.default.as_ref()), Why::DefaultVariable),
        (default(config.default.as_ref()), Why::Default),
        (
            position(entries, |entry| {
                !entry.passed_over
                    && entry.kind.starts_by_itself()
                    && !entry.is_tool()
                    && is_main_profile(entry)
            }),
            Why::First,
        ),
    ]
    .into_iter()
    .find_map(|(index, why)| Some(Choice { index: index?, why }))
}

/// The entry for the menu to start on when [`choose`] finds none to start by itself.
pub fn fallback<E: AsRef<Entry>>(entries: &[E]) -> usize {
    position(entries, |entry| !entry.is_tool() && is_main_profile(entry)).unwrap_or(0)
}

fn position<E: AsRef<Entry>>(entries: &[E], wanted: impl Fn(&Entry) -> bool) -> Option<usize> {
    entries.iter().position(|entry| wanted(entry.as_ref()))
}

fn has_try(entry: &Entry) -> bool {
    entry.tries.is_none_or(|tries| tries.left > 0)
}

fn is_main_profile(entry: &Entry) -> bool {
    entry.profile == 0 || entry.default_profile
}

/// The id of an image also names the profile that it starts with.
fn is_named(entry: &Entry, pattern: &str) -> bool {
    matches(pattern, &entry.id)
        || entry.default_profile
            && entry.image_id.as_ref().is_some_and(|image| matches(pattern, image))
}

impl AsRef<Entry> for Entry {
    fn as_ref(&self) -> &Entry {
        self
    }
}

#[cfg(test)]
mod tests {
    use alloc::{format, vec::Vec};

    use super::*;
    use crate::Kind;

    fn entry(file: &str, rest: &str) -> Entry {
        Entry::parse(file, &format!("linux /kernel\n{rest}"), "x64").unwrap()
    }

    fn sorted(mut entries: Vec<Entry>) -> Vec<Entry> {
        entries.sort_by(order);
        entries
    }

    fn generations() -> Vec<Entry> {
        sorted(
            [
                ("nixos-c.conf", 9),
                ("nixos-a+2.conf", 11),
                ("nixos-b+0-3.conf", 12),
                ("nixos-d.conf", 10),
            ]
            .iter()
            .map(|(file, version)| entry(file, &format!("sort-key nixos\nversion {version}")))
            .collect(),
        )
    }

    fn chosen(
        entries: &[Entry],
        config: &str,
        variables: &Variables,
    ) -> (alloc::string::String, Why) {
        let choice = choose(entries, &Config::parse(config), variables).unwrap();
        (entries[choice.index].id.clone(), choice.why)
    }

    #[test]
    fn puts_the_newest_first_and_what_failed_last() {
        let entries = sorted(alloc::vec![
            entry("old.conf", "version 99"),
            entry("nixos-1.conf", "sort-key nixos\nversion 9"),
            entry("arch.conf", "sort-key arch\nversion 1"),
            entry("nixos-2+0-3.conf", "sort-key nixos\nversion 11"),
            entry("nixos-3.conf", "sort-key nixos\nversion 10"),
            entry("nixos-4.conf", "sort-key nixos\nmachine-id b\nversion 99"),
            entry("older.conf", "version 100"),
        ]);
        let ids: Vec<_> = entries.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "arch.conf",
                "nixos-3.conf",
                "nixos-1.conf",
                "nixos-4.conf",
                "older.conf",
                "old.conf",
                "nixos-2.conf"
            ]
        );
    }

    #[test]
    fn follows_the_settings_in_order() {
        let entries = generations();
        let config = "preferred nixos-a.conf\ndefault nixos-c*";
        let mut variables = Variables {
            one_shot: Some("NixOS-B.conf".into()),
            preferred: Pick::parse("nixos-d.conf"),
            default: Pick::parse("nixos-b.conf"),
            ..Variables::default()
        };
        assert_eq!(chosen(&entries, config, &variables), ("nixos-b.conf".into(), Why::OneShot));
        variables.one_shot = Some("gone.conf".into());
        assert_eq!(
            chosen(&entries, config, &variables),
            ("nixos-d.conf".into(), Why::PreferredVariable)
        );
        variables.preferred = None;
        assert_eq!(chosen(&entries, config, &variables), ("nixos-a.conf".into(), Why::Preferred));
        assert_eq!(
            chosen(&entries, "default nixos-c*", &variables),
            ("nixos-b.conf".into(), Why::DefaultVariable)
        );
        variables.default = None;
        assert_eq!(
            chosen(&entries, "default nixos-c*", &variables),
            ("nixos-c.conf".into(), Why::Default)
        );
        assert_eq!(
            chosen(&entries, "default gone", &variables),
            ("nixos-a.conf".into(), Why::First)
        );
    }

    #[test]
    fn prefers_an_entry_only_while_it_has_tries() {
        let entries = generations();
        let config = "preferred nixos-b.conf\ndefault nixos-*";
        let nothing = Variables::default();
        assert_eq!(chosen(&entries, config, &nothing), ("nixos-a.conf".into(), Why::Default));
        // `default` is what someone insists on.
        assert_eq!(
            chosen(&entries, "default nixos-b.conf", &nothing),
            ("nixos-b.conf".into(), Why::Default)
        );
    }

    #[test]
    fn goes_on_to_the_next_when_a_try_could_not_be_taken() {
        let mut entries = generations();
        let config = "preferred nixos-a.conf\ndefault nixos-a.conf";
        let once = Variables { one_shot: Some("nixos-a.conf".into()), ..Variables::default() };
        for entry in &mut entries {
            entry.passed_over = entry.id == "nixos-a.conf";
        }
        assert_eq!(
            chosen(&entries, config, &Variables::default()),
            ("nixos-d.conf".into(), Why::First)
        );
        // Once is once, whether it's counted or not.
        assert_eq!(chosen(&entries, config, &once), ("nixos-a.conf".into(), Why::OneShot));
    }

    #[test]
    fn saved_is_the_last_boot() {
        let entries = generations();
        let mut variables =
            Variables { last_booted: Some("nixos-c.conf".into()), ..Variables::default() };
        assert_eq!(
            chosen(&entries, "default @saved", &variables),
            ("nixos-c.conf".into(), Why::Default)
        );
        variables.last_booted = None;
        assert_eq!(
            chosen(&entries, "default @saved", &variables),
            ("nixos-a.conf".into(), Why::First)
        );
    }

    #[test]
    fn starts_nothing_that_is_no_system() {
        let entries = [
            Entry::new("auto-efi-shell", Kind::Shell, "\\shellx64.efi"),
            Entry::new("auto-windows", Kind::Windows, "\\bootmgfw.efi"),
        ];
        assert_eq!(choose(&entries, &Config::default(), &Variables::default()), None);
        assert_eq!(fallback(&entries), 1);
        assert_eq!(fallback::<Entry>(&[]), 0);
    }

    #[test]
    fn names_the_main_profile_by_its_image() {
        let profile = |number: u32, default_profile| Entry {
            image_id: Some("os.efi".into()),
            profile: number,
            default_profile,
            ..Entry::new(format!("os.efi@{number}"), Kind::BundledUki, "\\os.efi")
        };
        let entries = [profile(1, false), profile(2, true)];
        assert_eq!(
            chosen(&entries, "default os.efi", &Variables::default()),
            ("os.efi@2".into(), Why::Default)
        );
        assert_eq!(chosen(&entries, "", &Variables::default()), ("os.efi@2".into(), Why::First));
        assert_eq!(
            chosen(&entries, "default os.efi@1", &Variables::default()),
            ("os.efi@1".into(), Why::Default)
        );
    }

    #[test]
    fn starts_no_tool_unless_it_is_named() {
        let tool = Entry::parse("memtest.conf", "efi /memtest.efi\nsort-key a", "x64").unwrap();
        let entries = [tool.clone(), entry("os.conf", "sort-key b")];
        let variables = Variables::default();
        assert_eq!(chosen(&entries, "", &variables), ("os.conf".into(), Why::First));
        let named = ("memtest.conf".into(), Why::Default);
        assert_eq!(chosen(&entries, "default memtest.conf", &variables), named);
        assert_eq!(choose(&[tool], &Config::default(), &variables), None);
    }
}
