//! Shows the menu and waits. Meanwhile it reads the files of what will probably be started.

use alloc::{string::String, vec::Vec};
use core::time::Duration;

use surtr::{
    ConsoleMode, Entry,
    draw::{self, Look},
    menu::{Menu, Request, Settings, View},
};
use uefi::{
    Event,
    boot::{self, EventType, TimerTrigger, Tpl},
};

use super::{
    clock,
    console::{Keyboard, Screen, Terminals},
    disk::Volume,
    find::Found,
    platform,
    seal::Seal,
    start::Files,
    variables,
};

/// Everything the menu is shown on.
pub struct Screens {
    screens: Vec<Screen>,
    terminals: Terminals,
    fire: Fire,
}

/// The time between two pictures of the fire, in microseconds.
const PICTURE: u64 = 50_000;

/// How high the fire is, and when it's drawn next.
struct Fire {
    heat: i32,
    next: u64,
}

impl Screens {
    pub fn new(mode: ConsoleMode, look: &Look) -> Screens {
        let screens = Screen::all(mode, look);
        let terminals = Terminals::new(!screens.is_empty());
        Screens { screens, terminals, fire: Fire { heat: 0, next: 0 } }
    }

    fn write(&mut self, menu: &Menu) {
        let view = menu.view();
        for screen in &mut self.screens {
            screen.write(&view);
        }
        self.terminals.write(Some(&view));
    }

    /// Draws the fire if it's time. It climbs to `goal`, and falls back slowly.
    fn burn(&mut self, goal: i32) {
        let before = clock::now();
        if self.screens.is_empty() || before < self.fire.next {
            return;
        }
        const FALL: i32 = draw::FULL / 20;
        self.fire.heat = goal.max(self.fire.heat - FALL);
        for screen in &mut self.screens {
            screen.burn((before / 1000) as u32, self.fire.heat);
        }
        // Some screens are slow to draw on. Most of the time is for the keys and the disk.
        let took = clock::now() - before;
        self.fire.next = before + PICTURE.max(took * 4);
    }

    /// Leaves the name of what starts, and the burning sword, for the system to draw over.
    pub fn hand_over(&mut self, entry: &Entry) {
        let view = View::starting(entry);
        for screen in &mut self.screens {
            screen.write(&view);
            screen.burn((clock::now() / 1000) as u32, draw::FULL);
        }
        self.terminals.write(Some(&view));
    }

    /// Takes everything away.
    pub fn leave(&mut self) {
        self.screens.clear();
        self.terminals.write(None);
        uefi::system::with_stdout(|console| {
            let _ = console.clear();
        });
    }
}

/// What came of the menu.
pub struct Answer {
    pub request: Request,
    /// Whether nobody pressed a key.
    pub by_itself: bool,
    /// The files of the entry that's to be started, if they are partly read.
    pub files: Option<Files>,
}

/// The files of the entry that is selected.
struct Ahead {
    entry: usize,
    /// When to begin with them. Someone who goes down the list doesn't want each of them.
    from: u64,
    files: Option<Files>,
    is_open: bool,
}

const REST: u64 = 200_000;

/// Shows a menu that begins on the entry at `at`, until there's something to do that it can't.
pub fn ask(
    screens: &mut Screens,
    found: &[Found],
    volumes: &mut [Volume],
    seal: &Seal,
    at: usize,
    settings: Settings,
    notice: Option<String>,
) -> Answer {
    let mut menu = Menu::new(found.iter().map(|found| &found.entry), at, settings);
    if let Some(notice) = notice {
        menu.say(notice);
    }
    let mut keyboard = Keyboard::new();
    let timer = Timer::new();
    // What is read ahead is in memory twice while the kernel copies it.
    let room = platform::free_memory() / 4;
    let mut ahead = Ahead { entry: at, from: 0, files: None, is_open: false };
    screens.write(&menu);
    variables::menu_shown();

    let mut last = clock::now();
    let mut seconds = menu.view().starts_in;
    loop {
        let mut request = None;
        let mut by_itself = false;
        let mut pressed = false;
        while request.is_none()
            && let Some(key) = keyboard.next()
        {
            request = menu.press(key);
            pressed = true;
        }
        let passed = (clock::now() - last) / 1000;
        last += passed * 1000;
        if request.is_none() {
            request = menu.pass(passed as u32);
            by_itself = request.is_some();
        }

        match request {
            None => {}
            Some(Request::SetPreferred(entry)) => {
                let id = entry.map(|entry| found[entry].entry.id.as_str());
                if variables::keep(variables::PREFERRED, id).is_err() {
                    menu.say("The firmware refuses to remember that.");
                }
            }
            Some(Request::SetTimeout(timeout)) => {
                let text = alloc::format!("{timeout}");
                if variables::keep(variables::TIMEOUT, Some(&text)).is_err() {
                    menu.say("The firmware refuses to remember that.");
                }
            }
            Some(request) => {
                let entry = match request {
                    Request::Start { entry, .. } => Some(entry),
                    _ => None,
                };
                let files = ahead.files.filter(|_| entry == Some(ahead.entry));
                return Answer { request, by_itself, files };
            }
        }

        let left = menu.view().starts_in;
        if pressed || left != seconds {
            seconds = left;
            screens.write(&menu);
        }
        screens.burn(menu.progress().unwrap_or(0) as i32);

        let selected = menu.selected();
        if let Some(entry) = selected.filter(|&entry| entry != ahead.entry) {
            ahead = Ahead { entry, from: clock::now() + REST, files: None, is_open: false };
        }
        if !ahead.is_open && clock::now() >= ahead.from {
            ahead.is_open = true;
            let Found { entry, volume, .. } = &found[ahead.entry];
            let files = Files::open(&mut volumes[*volume], entry, seal).ok();
            ahead.files = files.filter(|files| files.size() <= room);
        }
        let reads = ahead.files.as_mut().is_some_and(Files::step);
        if !reads {
            timer.rest();
        }
    }
}

/// Lets the processor rest until the firmware's clock ticks.
struct Timer(Option<Event>);

impl Timer {
    fn new() -> Timer {
        // SAFETY: No function is called when the timer goes off.
        let event = unsafe { boot::create_event(EventType::TIMER, Tpl::APPLICATION, None, None) };
        Timer(event.ok())
    }

    fn rest(&self) {
        const A_WHILE: Duration = Duration::from_millis(10);
        let rested = self.0.as_ref().is_some_and(|event| {
            boot::set_timer(event, TimerTrigger::Relative(A_WHILE)).is_ok()
                && boot::wait_for_event(core::slice::from_ref(event)).is_ok()
        });
        if !rested {
            clock::wait(A_WHILE.as_micros() as u64);
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(event) = self.0.take() {
            let _ = boot::close_event(event);
        }
    }
}
