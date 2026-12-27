//! The menu: what it shows, and what each key does. Nothing here draws or reads keys.

use alloc::{
    borrow::Cow,
    format,
    string::{String, ToString},
    vec::Vec,
};

use crate::{Entry, Kind, Label, Recent, Timeout};

/// A key, as far as the menu cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Enter,
    Escape,
    Backspace,
    Delete,
    /// F1 is `Function(1)`.
    Function(u8),
    /// Anything that's typed, also with the control key held down: Ctrl-A is `\u{1}`.
    Char(char),
}

/// What the menu wants done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Start an entry.
    Start {
        /// Its place among the entries.
        entry: usize,
        /// The command line to use instead of its own.
        options: Option<String>,
    },
    /// Make an entry the one that starts by itself, or let `loader.conf` say so again.
    SetPreferred(Option<usize>),
    /// Remember how long the menu waits.
    SetTimeout(Timeout),
    /// Restart into the firmware's setup.
    Firmware,
    /// Restart the machine.
    Reboot,
    /// Turn the machine off.
    PowerOff,
    /// Go back to the firmware, which tries the next loader it knows.
    Quit,
}

/// How the menu behaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// How long it waits before it starts the entry it begins on.
    pub timeout: Timeout,
    /// Whether command lines can be edited.
    pub editor: bool,
    /// Whether the firmware can be told to show its setup.
    pub firmware: bool,
    /// The entry that a variable makes the one to start by itself.
    pub preferred: Option<usize>,
}

/// What a menu shows at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View<'a> {
    /// The system whose versions are the rows, or none if the rows are systems.
    pub system: Option<Label<'a>>,
    /// The rows, from the top.
    pub rows: Vec<Row<'a>>,
    /// The row that Enter starts.
    pub selected: usize,
    /// The seconds until that row starts by itself.
    pub starts_in: Option<u32>,
    /// Something to say, until the next key.
    pub notice: Option<&'a str>,
    /// The keys that do something here, each with what it does.
    pub hints: Vec<(&'static str, &'static str)>,
    /// What covers the rows.
    pub panel: Option<Panel<'a>>,
}

/// A row of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// The name, and what tells it from others of the name.
    pub label: Label<'a>,
    /// How many versions the system has.
    pub versions: usize,
    /// Whether it used up its tries without a boot that worked.
    pub failed: bool,
    /// Whether it's a tool and not a system.
    pub tool: bool,
}

impl<'a> Row<'a> {
    fn new(entry: &'a Entry, versions: usize) -> Row<'a> {
        Row {
            label: entry.label(),
            versions,
            failed: entry.tries.is_some_and(|tries| tries.left == 0),
            tool: entry.is_tool(),
        }
    }
}

/// What covers the rows of the menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Panel<'a> {
    /// The command line of an entry, to be edited.
    Editor {
        /// The name of the entry.
        name: &'a str,
        /// The command line.
        text: &'a str,
        /// Where typing goes, in bytes.
        cursor: usize,
    },
    /// Something that has to be confirmed by typing YES.
    Confirm {
        /// What to think about first.
        question: &'a str,
        /// What is typed so far.
        typed: &'a str,
    },
    /// Names and what they stand for.
    Facts {
        /// The heading.
        name: &'a str,
        /// The names and what they stand for.
        facts: Vec<(&'static str, Cow<'a, str>)>,
    },
}

/// The entries of one system, in the order of the menu.
struct System {
    versions: Vec<usize>,
    /// Which of them stands for the system.
    shown: usize,
}

enum Open {
    Editor { text: String, cursor: usize },
    Confirm { options: Option<String>, typed: String },
    Info,
    Help,
}

/// The menu.
pub struct Menu<'a> {
    entries: Vec<&'a Entry>,
    settings: Settings,
    systems: Vec<System>,
    system: usize,
    /// The place among the versions of the system, if the rows are those.
    version: Option<usize>,
    /// The time that is left, in milliseconds.
    left: Option<u32>,
    notice: Option<String>,
    open: Option<Open>,
}

const CONFIRMATION: &str = "YES";

impl<'a> Menu<'a> {
    /// A menu of `entries` that begins on the one at `start`.
    pub fn new(
        entries: impl IntoIterator<Item = &'a Entry>,
        start: usize,
        settings: Settings,
    ) -> Menu<'a> {
        let entries: Vec<&Entry> = entries.into_iter().collect();
        let mut systems: Vec<System> = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let same = systems
                .iter_mut()
                .find(|system| entries[system.versions[0]].system() == entry.system());
            match same {
                Some(system) => system.versions.push(index),
                None => systems.push(System { versions: alloc::vec![index], shown: 0 }),
            }
        }
        // Tools go below the systems.
        systems.sort_by_key(|system| entries[system.versions[0]].is_tool());
        let mut first = 0;
        for (index, system) in systems.iter_mut().enumerate() {
            if let Some(shown) = system.versions.iter().position(|&version| version == start) {
                system.shown = shown;
                first = index;
            }
        }
        let left = match settings.timeout {
            Timeout::Seconds(seconds) if !entries.is_empty() => Some(seconds.saturating_mul(1000)),
            _ => None,
        };
        Menu {
            entries,
            settings,
            systems,
            system: first,
            version: None,
            left,
            notice: None,
            open: None,
        }
    }

    /// Puts the system that the menu begins on first, and behind it those that were started
    /// last. Tools stay at the end.
    pub fn recent_first(mut self, recent: &Recent) -> Menu<'a> {
        let mut systems: Vec<_> =
            core::mem::take(&mut self.systems).into_iter().enumerate().collect();
        systems.sort_by_cached_key(|(index, system)| {
            let entry = self.entries[system.versions[0]];
            (entry.is_tool(), *index != self.system, recent.place(entry))
        });
        self.system = systems.iter().position(|(index, _)| *index == self.system).unwrap_or(0);
        self.systems = systems.into_iter().map(|(_, system)| system).collect();
        self
    }

    /// The entry that Enter starts, if there is any.
    pub fn selected(&self) -> Option<usize> {
        let system = self.systems.get(self.system)?;
        system.versions.get(self.version.unwrap_or(system.shown)).copied()
    }

    /// How much of the wait is over, of 1024 parts. `None` once a key has stopped it.
    pub fn progress(&self) -> Option<u32> {
        let Timeout::Seconds(seconds) = self.settings.timeout else { return None };
        let all = u64::from(seconds) * 1000;
        Some(((all - u64::from(self.left?).min(all)) * 1024 / all.max(1)) as u32)
    }

    /// Lets time pass. The entry starts by itself once the wait is over.
    pub fn pass(&mut self, milliseconds: u32) -> Option<Request> {
        let left = self.left.as_mut()?;
        *left = left.saturating_sub(milliseconds);
        if *left > 0 {
            return None;
        }
        self.left = None;
        self.start(None)
    }

    /// Says `notice` until the next key.
    pub fn say(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
        self.left = None;
    }

    /// Does what `key` stands for.
    pub fn press(&mut self, key: Key) -> Option<Request> {
        self.left = None;
        self.notice = None;
        match self.open.take() {
            Some(Open::Editor { text, cursor }) => self.edit(text, cursor, key),
            Some(Open::Confirm { options, typed }) => self.confirm(options, typed, key),
            // Any key closes these.
            Some(Open::Info | Open::Help) => None,
            None => self.choose(key),
        }
    }

    fn choose(&mut self, key: Key) -> Option<Request> {
        let (at, rows) = match self.version {
            Some(version) => (version, self.systems[self.system].versions.len()),
            None => (self.system, self.systems.len()),
        };
        let mut go = |to: usize| {
            let to = to.min(rows.saturating_sub(1));
            match &mut self.version {
                Some(version) => *version = to,
                None => self.system = to,
            }
        };
        const PAGE: usize = 8;
        match key {
            Key::Up | Key::Char('k') => go(at.saturating_sub(1)),
            Key::Down | Key::Char('j') => go(at + 1),
            Key::Home => go(0),
            Key::End => go(usize::MAX),
            Key::PageUp => go(at.saturating_sub(PAGE)),
            Key::PageDown => go(at + PAGE),
            Key::Char(digit @ '1'..='9') => {
                let to = digit as usize - '1' as usize;
                if to < rows {
                    go(to);
                }
            }
            Key::Right if self.version.is_none() => {
                let system = self.systems.get(self.system)?;
                if system.versions.len() > 1 {
                    self.version = Some(system.shown);
                }
            }
            Key::Left | Key::Escape | Key::Backspace if self.version.is_some() => {
                self.version = None;
            }
            Key::Enter => return self.start(None),
            Key::Char(letter @ ('l' | 'w' | 'a' | 's')) => {
                let next =
                    (1..=self.systems.len()).map(|step| (self.system + step) % self.systems.len());
                let found = next.into_iter().find(|&index| {
                    let entry = self.entries[self.systems[index].versions[0]];
                    entry.kind.letter() == Some(letter)
                });
                if let Some(index) = found {
                    self.version = None;
                    self.system = index;
                }
            }
            Key::Char('e') => match self.entry() {
                Some(entry) if can_edit(entry) && self.settings.editor => {
                    let text = entry.options.clone().unwrap_or_default();
                    self.open = Some(Open::Editor { cursor: text.len(), text });
                }
                Some(entry) if can_edit(entry) => self.say("loader.conf turns the editor off."),
                _ => self.say("This one has no command line."),
            },
            Key::Char('d') => return self.prefer(),
            Key::Char('+' | '=' | 't') => return self.wait_longer(1),
            Key::Char('-' | 'T') => return self.wait_longer(-1),
            Key::Char('p' | 'v' | 'i') if self.selected().is_some() => self.open = Some(Open::Info),
            Key::Char('?' | 'h') | Key::Function(1) => self.open = Some(Open::Help),
            Key::Char('f') | Key::Function(2 | 10) | Key::Delete => {
                if self.settings.firmware {
                    return Some(Request::Firmware);
                }
                self.say("This firmware can't be told to show its setup.");
            }
            Key::Char('B') => return Some(Request::Reboot),
            Key::Char('O') => return Some(Request::PowerOff),
            Key::Char('Q') => return Some(Request::Quit),
            _ => {}
        }
        None
    }

    fn entry(&self) -> Option<&'a Entry> {
        Some(self.entries[self.selected()?])
    }

    fn start(&mut self, options: Option<String>) -> Option<Request> {
        let entry = self.selected()?;
        if self.entries[entry].confirm.is_some() {
            self.open = Some(Open::Confirm { options, typed: String::new() });
            return None;
        }
        Some(Request::Start { entry, options })
    }

    fn confirm(&mut self, options: Option<String>, mut typed: String, key: Key) -> Option<Request> {
        match key {
            Key::Escape => return None,
            Key::Enter if typed == CONFIRMATION => {
                return Some(Request::Start { entry: self.selected()?, options });
            }
            Key::Backspace => {
                typed.pop();
            }
            Key::Char(letter)
                if CONFIRMATION[typed.len()..].starts_with(letter.to_ascii_uppercase()) =>
            {
                typed.push(letter.to_ascii_uppercase());
            }
            _ => {}
        }
        self.open = Some(Open::Confirm { options, typed });
        None
    }

    fn edit(&mut self, mut text: String, mut cursor: usize, key: Key) -> Option<Request> {
        let before = text[..cursor].char_indices().next_back().map_or(0, |(at, _)| at);
        let after = cursor + text[cursor..].chars().next().map_or(0, char::len_utf8);
        match key {
            Key::Escape => return None,
            Key::Enter => return self.start(Some(text)),
            Key::Left => cursor = before,
            Key::Right => cursor = after,
            Key::Home | Key::Up | Key::Char('\u{1}') => cursor = 0,
            Key::End | Key::Down | Key::Char('\u{5}') => cursor = text.len(),
            Key::Backspace => {
                text.replace_range(before..cursor, "");
                cursor = before;
            }
            Key::Delete | Key::Char('\u{4}') => text.replace_range(cursor..after, ""),
            Key::Char('\u{b}') => text.truncate(cursor),
            Key::Char('\u{15}') => {
                text.replace_range(..cursor, "");
                cursor = 0;
            }
            Key::Char('\u{17}') => {
                let word = text[..cursor].trim_end().rfind(' ').map_or(0, |space| space + 1);
                text.replace_range(word..cursor, "");
                cursor = word;
            }
            Key::Char(character) if !character.is_control() => {
                text.insert(cursor, character);
                cursor += character.len_utf8();
            }
            _ => {}
        }
        self.open = Some(Open::Editor { text, cursor });
        None
    }

    /// Makes the selected entry the one that starts by itself, or takes that back.
    fn prefer(&mut self) -> Option<Request> {
        let selected = self.selected()?;
        let entry = self.entries[selected];
        if !entry.kind.is_program() {
            self.say("Only a system can start by itself.");
            return None;
        }
        self.settings.preferred =
            if self.settings.preferred == Some(selected) { None } else { Some(selected) };
        let name = entry.label().name;
        self.notice = Some(match self.settings.preferred {
            Some(_) => format!("{name} starts by itself from now on."),
            None => "loader.conf says what starts by itself again.".to_string(),
        });
        Some(Request::SetPreferred(self.settings.preferred))
    }

    fn wait_longer(&mut self, change: i32) -> Option<Request> {
        let seconds = match self.settings.timeout {
            Timeout::Disabled | Timeout::Hidden => 0,
            Timeout::Seconds(seconds) => seconds,
            Timeout::Forced => u32::MAX,
        };
        let timeout = match seconds.saturating_add_signed(change) {
            0 => Timeout::Hidden,
            u32::MAX => Timeout::Forced,
            seconds => Timeout::Seconds(seconds),
        };
        self.settings.timeout = timeout;
        self.notice = Some(match timeout {
            Timeout::Seconds(1) => "The menu waits for a second from now on.".to_string(),
            Timeout::Seconds(seconds) => {
                format!("The menu waits for {seconds} seconds from now on.")
            }
            Timeout::Forced => "The menu waits for a key from now on.".to_string(),
            _ => "The menu stays away from now on, unless a key is held down.".to_string(),
        });
        Some(Request::SetTimeout(timeout))
    }

    /// What to show.
    pub fn view(&self) -> View<'_> {
        let row = |system: &System, version: usize| {
            Row::new(self.entries[system.versions[version]], system.versions.len())
        };
        let open = self.systems.get(self.system).filter(|_| self.version.is_some());
        let rows = match open {
            Some(system) => {
                (0..system.versions.len()).map(|version| row(system, version)).collect()
            }
            None => self.systems.iter().map(|system| row(system, system.shown)).collect(),
        };
        View {
            system: open.map(|system| self.entries[system.versions[0]].label()),
            rows,
            selected: self.version.unwrap_or(self.system),
            starts_in: self.left.map(|left| left.div_ceil(1000)),
            notice: self.notice.as_deref(),
            hints: self.hints(),
            panel: self.panel(),
        }
    }

    fn hints(&self) -> Vec<(&'static str, &'static str)> {
        let mut hints = Vec::new();
        match &self.open {
            Some(Open::Editor { .. }) => hints.extend([("enter", "start"), ("esc", "leave")]),
            Some(Open::Confirm { .. }) => hints.push(("esc", "leave")),
            Some(_) => hints.push(("esc", "close")),
            None => {
                let many = self.systems.get(self.system).is_some_and(|s| s.versions.len() > 1);
                hints.push(("enter", "start"));
                match self.version {
                    Some(_) => hints.push(("←", "back")),
                    None if many => hints.push(("→", "versions")),
                    None => {}
                }
                if self.settings.editor && self.entry().is_some_and(can_edit) {
                    hints.push(("e", "edit"));
                }
                hints.push(("?", "help"));
            }
        }
        hints
    }

    fn panel(&self) -> Option<Panel<'_>> {
        let entry = self.entry();
        let name = entry.map_or("", |entry| entry.label().name);
        Some(match self.open.as_ref()? {
            Open::Editor { text, cursor } => Panel::Editor { name, text, cursor: *cursor },
            Open::Confirm { typed, .. } => {
                Panel::Confirm { question: entry?.confirm.as_deref()?, typed }
            }
            Open::Info => Panel::Facts { name, facts: facts(entry?) },
            Open::Help => Panel::Facts {
                name: "Keys",
                facts: HELP.iter().map(|&(key, what)| (key, Cow::Borrowed(what))).collect(),
            },
        })
    }
}

const HELP: [(&str, &str); 12] = [
    ("↑ ↓", "choose"),
    ("enter", "start"),
    ("→ ←", "open the versions of a system, and go back"),
    ("e", "edit the command line for one boot"),
    ("d", "start this one by itself from now on, or not any more"),
    ("+ −", "wait longer, or not as long"),
    ("i", "show what an entry is made of"),
    ("l w a s", "go to Linux, Windows, macOS or the shell"),
    ("f", "restart into the firmware's setup"),
    ("B", "restart"),
    ("O", "turn off"),
    ("Q", "go back to the firmware"),
];

fn facts(entry: &Entry) -> Vec<(&'static str, Cow<'_, str>)> {
    let mut facts = Vec::new();
    let mut add = |name, value: Option<&'_ str>| {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            facts.push((name, Cow::Owned(value.to_string())));
        }
    };
    add("id", Some(&entry.id));
    add("title", entry.title.as_deref());
    add("version", entry.version.as_deref());
    add("program", Some(&entry.program));
    for initrd in &entry.initrds {
        add("initrd", Some(initrd));
    }
    add("devicetree", entry.devicetree.as_deref());
    add("options", entry.options.as_deref());
    add("sort key", entry.sort_key.as_deref());
    add("machine", entry.machine_id.as_deref());
    if let Some(tries) = entry.tries {
        add("tries", Some(&format!("{} left, {} taken", tries.left, tries.done)));
    }
    facts
}

fn can_edit(entry: &Entry) -> bool {
    matches!(entry.kind, Kind::Linux | Kind::Uki | Kind::BundledUki | Kind::Efi | Kind::Shell)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::order;

    const SETTINGS: Settings =
        Settings { timeout: Timeout::Seconds(5), editor: true, firmware: true, preferred: None };

    fn entries() -> Vec<Entry> {
        let nixos = |version: u32, tries: &str| {
            let text = format!(
                "title NixOS (Generation {version} 26.05, built on 2026-12-24)\nversion {version}\n\
                 sort-key nixos\nlinux /k{version}.efi\noptions init=/{version} quiet"
            );
            Entry::parse(&format!("nixos-{version}{tries}.conf"), &text, "x64").unwrap()
        };
        let mut entries = vec![nixos(1, ""), nixos(3, "+0-3"), nixos(2, "")];
        entries.sort_by(order);
        entries.push(Entry {
            title: Some("firmware setup".into()),
            ..Entry::new("auto-reboot-to-firmware-setup", Kind::Firmware, "")
        });
        entries.push(Entry {
            title: Some("Windows 11".into()),
            ..Entry::new("auto-windows", Kind::Windows, "\\EFI\\Microsoft\\Boot\\bootmgfw.efi")
        });
        entries
    }

    fn names<'a>(view: &View<'a>) -> Vec<&'a str> {
        view.rows.iter().map(|row| row.label.name).collect()
    }

    fn start(entry: usize) -> Option<Request> {
        Some(Request::Start { entry, options: None })
    }

    #[test]
    fn shows_a_system_once_and_its_versions_when_asked() {
        let entries = entries();
        let mut menu = Menu::new(&entries, 1, SETTINGS);
        let view = menu.view();
        assert_eq!(names(&view), ["NixOS", "Windows 11", "firmware setup"]);
        assert_eq!(view.rows[0].versions, 3);
        assert_eq!(view.rows[0].label.detail, Some("Generation 1 26.05, built on 2026-12-24"));
        assert_eq!(view.system, None);

        assert_eq!(menu.press(Key::Right), None);
        let view = menu.view();
        assert_eq!((view.system.unwrap().name, view.selected), ("NixOS", 1));
        assert_eq!(
            view.rows.iter().map(|row| row.failed).collect::<Vec<_>>(),
            [false, false, true]
        );
        menu.press(Key::Up);
        assert_eq!(menu.press(Key::Enter), start(0));

        menu.press(Key::Left);
        assert_eq!(menu.press(Key::Enter), start(1), "the row still stands for what it shows");
    }

    #[test]
    fn puts_what_was_started_last_below_the_default() {
        let mut entries = entries();
        for id in ["auto-windows-2", "auto-windows-3"] {
            entries.push(Entry { title: Some(id.into()), ..Entry::new(id, Kind::Windows, "") });
        }
        let mut recent = Recent::default();
        for index in [5, 6, 0] {
            recent.add(&entries[index]);
        }
        let menu = |start| Menu::new(&entries, start, SETTINGS).recent_first(&recent);
        let after = |first: [&'static str; 4]| [&first[..], &["firmware setup"]].concat();
        let nixos = menu(1);
        let order = after(["NixOS", "auto-windows-3", "auto-windows-2", "Windows 11"]);
        assert_eq!(names(&nixos.view()), order);
        assert_eq!(nixos.selected(), Some(1));
        let windows = menu(4);
        let order = after(["Windows 11", "NixOS", "auto-windows-3", "auto-windows-2"]);
        assert_eq!(names(&windows.view()), order);
        assert_eq!(windows.selected(), Some(4));
    }

    #[test]
    fn starts_by_itself_unless_a_key_is_pressed() {
        let entries = entries();
        let mut menu = Menu::new(&entries, 0, SETTINGS);
        assert_eq!(menu.pass(1500), None);
        assert_eq!(menu.view().starts_in, Some(4));
        assert_eq!(menu.progress(), Some(307));
        assert_eq!(menu.pass(3499), None);
        assert_eq!(menu.pass(1), start(0));

        let mut menu = Menu::new(&entries, 0, SETTINGS);
        menu.press(Key::Down);
        assert_eq!(menu.pass(60_000), None);
        assert_eq!(menu.view().starts_in, None);
        let mut menu = Menu::new(&entries, 0, Settings { timeout: Timeout::Forced, ..SETTINGS });
        assert_eq!(menu.pass(u32::MAX), None);
    }

    #[test]
    fn edits_a_command_line() {
        let entries = entries();
        let mut menu = Menu::new(&entries, 0, SETTINGS);
        menu.press(Key::Char('e'));
        for key in [
            Key::Char('\u{17}'),
            Key::Char('é'),
            Key::Char('x'),
            Key::Backspace,
            Key::Home,
            Key::Delete,
        ] {
            assert_eq!(menu.press(key), None);
        }
        let Some(Panel::Editor { text, cursor, .. }) = menu.view().panel else { panic!() };
        assert_eq!((text, cursor), ("nit=/2 é", 0));
        assert_eq!(
            menu.press(Key::Enter),
            Some(Request::Start { entry: 0, options: Some("nit=/2 é".into()) })
        );

        let mut menu = Menu::new(&entries, 0, Settings { editor: false, ..SETTINGS });
        menu.press(Key::Char('e'));
        assert_eq!(menu.view().panel, None);
        assert!(menu.view().notice.is_some());
    }

    #[test]
    fn asks_before_it_starts_what_wants_to_be_confirmed() {
        let reset = Entry {
            confirm: Some("This erases everything.".into()),
            ..Entry::new("os.efi@reset", Kind::BundledUki, "\\EFI\\Linux\\os.efi")
        };
        let entries = [reset];
        let mut menu = Menu::new(&entries, 0, SETTINGS);
        assert_eq!(menu.pass(5000), None, "nobody has confirmed it");
        for key in [Key::Enter, Key::Char('y'), Key::Char('x'), Key::Char('E'), Key::Enter] {
            assert_eq!(menu.press(key), None);
        }
        assert_eq!(
            menu.view().panel,
            Some(Panel::Confirm { question: "This erases everything.", typed: "YE" })
        );
        menu.press(Key::Char('s'));
        assert_eq!(menu.press(Key::Enter), start(0));
    }

    #[test]
    fn sets_what_starts_by_itself_and_when() {
        let entries = entries();
        let mut menu = Menu::new(&entries, 0, SETTINGS);
        assert_eq!(menu.press(Key::Char('d')), Some(Request::SetPreferred(Some(0))));
        assert_eq!(menu.press(Key::Char('d')), Some(Request::SetPreferred(None)));
        menu.press(Key::End);
        assert_eq!(menu.press(Key::Char('d')), None);
        assert_eq!(menu.press(Key::Char('+')), Some(Request::SetTimeout(Timeout::Seconds(6))));
        assert_eq!(menu.press(Key::Char('-')), Some(Request::SetTimeout(Timeout::Seconds(5))));
    }

    /// Any row of keys, on any menu.
    #[test]
    fn survives_any_keys() {
        let keys = [
            Key::Up,
            Key::Down,
            Key::Left,
            Key::Right,
            Key::Home,
            Key::End,
            Key::PageUp,
            Key::PageDown,
            Key::Enter,
            Key::Escape,
            Key::Backspace,
            Key::Delete,
            Key::Function(1),
            Key::Char('e'),
            Key::Char('9'),
            Key::Char('w'),
            Key::Char('i'),
            Key::Char('ß'),
            Key::Char('\u{b}'),
            Key::Char('T'),
        ];
        let all = entries();
        let mut random = 7u32;
        for entries in [&all[..], &all[..1], &[]] {
            let mut menu = Menu::new(entries, 0, SETTINGS);
            for _ in 0..20_000 {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let request = menu.press(keys[(random >> 16) as usize % keys.len()]);
                if let Some(Request::Start { entry, .. }) = request {
                    assert!(entry < entries.len());
                }
                let view = menu.view();
                assert!(view.rows.is_empty() || view.selected < view.rows.len());
            }
        }
    }
}
