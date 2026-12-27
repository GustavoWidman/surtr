//! The half that talks to the firmware: finds what can be started, asks or waits if it should,
//! and starts it.

mod clock;
mod console;
mod disk;
mod find;
mod menu;
mod platform;
mod seal;
mod seed;
mod start;
mod variables;

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::panic::PanicInfo;

use surtr::{
    Choice, Config, Counted, Kind, Pick, RebootOnError, Report, Timeout, Variables, Why, choose,
    draw::Look, fallback, menu::Request,
};
use uefi::{Status, boot, cstr16, println, proto::loaded_image::LoadedImage, runtime::ResetType};

use console::Keyboard;
use disk::{Volume, protocol, reason};
use find::Found;
use menu::Screens;
use seal::Seal;
use start::Files;

/// The machine, as the names of files have it.
const ARCHITECTURE: &str = if cfg!(target_arch = "x86_64") { "x64" } else { "aa64" };

/// `bootctl` looks for this in the files of loaders, to tell which one a file is.
#[used]
#[unsafe(link_section = ".sdmagic")]
static MAGIC: [u8; MAGIC_TEXT.len()] = {
    let mut bytes = [0; MAGIC_TEXT.len()];
    bytes.copy_from_slice(MAGIC_TEXT.as_bytes());
    bytes
};
const MAGIC_TEXT: &str = concat!("#### LoaderInfo: surtr ", env!("CARGO_PKG_VERSION"), " ####\0");

/// How long after surtr's start the firmware may take to tell which keys are held down, in
/// microseconds.
const KEYS_ARRIVE: u64 = 100_000;

#[uefi::entry]
fn main() -> Status {
    let started = clock::now();
    match Loader::new(started) {
        Ok(loader) => loader.run(),
        Err(message) => {
            println!("surtr: {message}");
            clock::wait(5_000_000);
            Status::LOAD_ERROR
        }
    }
}

/// Why nothing was started.
enum Failure {
    /// The try could not be counted, so the entry was left alone.
    Uncounted(String),
    /// The entry can't be started, or it gave up.
    Broken(String),
    /// It ran, and ended without an error.
    Ended,
}

/// How an entry is started.
struct Start {
    entry: usize,
    why: Why,
    /// Whether it starts even if its try can't be counted.
    insists: bool,
    /// The command line to use instead of its own.
    options: Option<String>,
    files: Option<Files>,
}

impl Start {
    fn new(entry: usize, why: Why) -> Start {
        // Whoever asked for it can see what it does.
        let insists = matches!(why, Why::Picked | Why::OneShot);
        Start { entry, why, insists, options: None, files: None }
    }
}

struct Loader {
    /// When surtr started.
    started: u64,
    volumes: Vec<Volume>,
    found: Vec<Found>,
    config: Config,
    seal: Seal,
    variables: Variables,
    timeout: Timeout,
    report: Report,
    looked_elsewhere: bool,
    screens: Option<Screens>,
}

impl Loader {
    fn new(started: u64) -> Result<Loader, String> {
        let said = |error: uefi::Error| {
            format!("can't read the partition it was started from: {}", reason(error.status()))
        };
        let (device, own) = {
            let image = protocol::<LoadedImage>(boot::image_handle()).map_err(said)?;
            let device = image.device().ok_or(Status::NO_MEDIA.into()).map_err(said)?;
            (device, image.file_path().map(disk::file_path).unwrap_or_default())
        };
        let mut volumes = Vec::from([Volume::open(device).map_err(said)?]);
        variables::introduce(started);
        variables::set(cstr16!("LoaderImageIdentifier"), &own);
        if let Some(partition) = volumes[0].partition() {
            variables::set(cstr16!("LoaderDevicePartUUID"), &partition);
        }

        let text = volumes[0].read_text("\\loader\\loader.conf").unwrap_or_default();
        let config = Config::parse(&text);
        let variables = variables::read();
        platform::start_drivers(&mut volumes[0]);
        let extension = volumes[0].extension();
        volumes.extend(extension);
        let seal = Seal::read(&mut volumes[0]);
        let found = find::entries(&mut volumes, &config, &seal, &own);

        let timeout = variables.timeout.or(config.timeout).unwrap_or(Timeout::Hidden);
        let mut loader = Loader {
            started,
            volumes,
            found,
            config,
            seal,
            variables,
            timeout,
            report: Report::default(),
            looked_elsewhere: false,
            screens: None,
        };
        if loader.shows_menu() || loader.asks_for_elsewhere() {
            loader.look_elsewhere();
        } else {
            loader.list();
        }
        Ok(loader)
    }

    /// Whether the menu comes up without anyone pressing a key.
    fn shows_menu(&self) -> bool {
        matches!(self.timeout, Timeout::Seconds(_) | Timeout::Forced)
    }

    /// Whether something is to be started by itself that is only on other partitions.
    fn asks_for_elsewhere(&self) -> bool {
        let Variables { one_shot, preferred, default, last_booted, .. } = &self.variables;
        let picks = [preferred, default, &self.config.preferred, &self.config.default];
        let names = picks.into_iter().flatten().filter_map(|pick| match pick {
            Pick::Pattern(name) => Some(name),
            Pick::Saved => last_booted.as_ref(),
        });
        names.chain(one_shot).any(|name| {
            name.starts_with("auto-") && !self.found.iter().any(|found| found.entry.id == *name)
        })
    }

    /// Adds what is on other partitions, once. This moves the entries that are behind it.
    fn look_elsewhere(&mut self) {
        if self.looked_elsewhere {
            return;
        }
        self.looked_elsewhere = true;
        if self.config.auto_entries {
            find::elsewhere(&mut self.volumes, &mut self.found);
        }
        self.list();
    }

    /// Tells the system which entries there are.
    fn list(&self) {
        variables::list(self.found.iter().map(|found| found.entry.id.as_str()));
    }

    fn choose(&self) -> Option<Choice> {
        choose(&self.found, &self.config, &self.variables)
    }

    /// Starts entries until one of them takes over.
    fn run(mut self) -> Status {
        let mut asks = self.shows_menu();
        let mut notice: Option<String> = None;
        let mut uncounted: Option<Choice> = None;
        let mut counted = false;
        loop {
            if !asks && uncounted.is_none() && self.choose().is_none() {
                // With nothing to start by itself, someone has to say what to do.
                asks = true;
                self.timeout = Timeout::Forced;
            }
            if asks {
                self.look_elsewhere();
            }
            let choice = self.choose();
            let start = match choice {
                // One that is started without a count is better than none.
                None if !asks && uncounted.is_some() => {
                    let choice = uncounted.take();
                    let choice = choice.unwrap_or(Choice { index: 0, why: Why::First });
                    Start { insists: true, ..Start::new(choice.index, choice.why) }
                }
                Some(choice) if !asks => match self.load_or_ask(choice) {
                    Some(start) => start,
                    None => {
                        asks = true;
                        self.timeout = Timeout::Forced;
                        continue;
                    }
                },
                _ => {
                    if choice.is_none() {
                        self.timeout = Timeout::Forced;
                    }
                    match self.ask(choice, notice.take()) {
                        Ok(start) => start,
                        Err(status) => return status,
                    }
                }
            };

            let (index, why) = (start.entry, start.why);
            let picked = why == Why::Picked;
            let name = self.found[index].entry.label().name.to_string();
            let failure = self.start(start);
            if self.report.counted == Counted::Yes {
                counted = true;
                // The next one must not have the system say that this one worked.
                let _ = variables::keep(variables::BOOT_COUNT_PATH, None);
            }
            // Whatever is asked for once is only tried once.
            self.variables.one_shot = None;
            // The program may have drawn over everything.
            self.screens = None;
            self.timeout = Timeout::Forced;
            asks = true;
            let what = match failure {
                Failure::Ended => continue,
                Failure::Broken(what) => what,
                Failure::Uncounted(what) => {
                    uncounted = uncounted.or(Some(Choice { index, why }));
                    format!("Its try could not be counted: {what}")
                }
            };
            if !picked {
                // Nobody may be there to pick another one, so the next in line gets its turn.
                let entry = &mut self.found[index].entry;
                entry.passed_over = true;
                self.report.skipped.push((entry.id.clone(), what.clone()));
                asks = false;
            }
            notice = Some(format!("{name} didn't start. {what}"));
            let restart = match self.config.reboot_on_error {
                RebootOnError::No => false,
                RebootOnError::Yes => true,
                // Each restart uses up a try, so this ends.
                RebootOnError::Auto => !picked && counted,
            };
            if restart && (picked || self.choose().is_none() && uncounted.is_none()) {
                println!("{name} didn't start. {what}\r\nRestarting in 5 seconds.");
                clock::wait(5_000_000);
                platform::reset(ResetType::COLD);
            }
        }
    }

    /// Reads the files of the entry that starts by itself. `None` if a key asks for the menu.
    fn load_or_ask(&mut self, choice: Choice) -> Option<Start> {
        let mut start = Start::new(choice.index, choice.why);
        // What's wrong with the files will come up again when it's started.
        let found = &self.found[start.entry];
        let volume = &mut self.volumes[found.volume];
        start.files = Files::open(volume, &found.entry, &self.seal).ok();
        if self.timeout == Timeout::Disabled {
            return Some(start);
        }
        let mut keyboard = Keyboard::new();
        let until = self.started + KEYS_ARRIVE;
        loop {
            if let Some(key) = keyboard.next() {
                // The letter of a system starts it without the menu.
                let letter = |found: &Found| match (key, found.entry.kind.letter()) {
                    (surtr::menu::Key::Char(key), Some(letter)) => key == letter,
                    _ => false,
                };
                if letter(&self.found[start.entry]) {
                    return Some(start);
                }
                let mut entry = self.found.iter().position(letter);
                if entry.is_none() {
                    self.look_elsewhere();
                    entry = self.found.iter().position(letter);
                }
                return Some(Start::new(entry?, Why::Picked));
            }
            let reads = start.files.as_mut().is_some_and(Files::step);
            if !reads {
                if clock::now() >= until {
                    return Some(start);
                }
                clock::wait(1000);
            }
        }
    }

    /// Shows the menu until something is to be started.
    fn ask(&mut self, choice: Option<Choice>, notice: Option<String>) -> Result<Start, Status> {
        // Someone may take longer than the firmware gives a loader.
        let _ = boot::set_watchdog_timer(0, 0x10000, None);
        let at = choice.map_or_else(|| fallback(&self.found), |choice| choice.index);
        let screens = self.screens.get_or_insert_with(|| {
            let text = self.volumes[0].read_text("\\loader\\surtr.conf").unwrap_or_default();
            Screens::new(self.config.console_mode, &Look::parse(&text))
        });
        let settings = surtr::menu::Settings {
            timeout: self.timeout,
            // Its command lines are not on the list of what was signed.
            editor: self.config.editor && self.seal.is_open(),
            firmware: platform::has_setup(),
            preferred: match &self.variables.preferred {
                Some(Pick::Pattern(name)) => {
                    self.found.iter().position(|found| found.entry.id == *name)
                }
                _ => None,
            },
        };
        let (found, volumes) = (&self.found, &mut self.volumes);
        let answer = menu::ask(screens, found, volumes, &self.seal, at, settings, notice);
        // Once the menu has waited, it doesn't do that again.
        self.timeout = Timeout::Forced;
        match answer.request {
            Request::Start { entry, options } => {
                let why = match choice {
                    Some(choice) if answer.by_itself => choice.why,
                    _ => Why::Picked,
                };
                Ok(Start { options, files: answer.files, ..Start::new(entry, why) })
            }
            Request::Quit => {
                screens.leave();
                Err(Status::ABORTED)
            }
            Request::Firmware => Err(platform::restart_into_setup().status()),
            Request::Reboot => platform::reset(ResetType::COLD),
            Request::PowerOff => platform::reset(ResetType::SHUTDOWN),
            // The menu does these itself.
            Request::SetPreferred(_) | Request::SetTimeout(_) => Err(Status::ABORTED),
        }
    }

    /// Hands the machine to an entry. Comes back only if that didn't work, or the program ended.
    fn start(&mut self, start: Start) -> Failure {
        match self.found[start.entry].entry.kind {
            Kind::Firmware => {
                return Failure::Broken(reason(platform::restart_into_setup().status()));
            }
            Kind::Reboot => platform::reset(ResetType::COLD),
            Kind::PowerOff => platform::reset(ResetType::SHUTDOWN),
            _ => {}
        }
        if let Some(what) = &self.found[start.entry].refused {
            return Failure::Broken(what.clone());
        }
        match self.count_try(start.entry) {
            Ok(counted) => self.report.counted = counted,
            // One that doesn't count can't run out of tries, and would start for ever if it's
            // broken.
            Err(what) if !start.insists => {
                self.report.counted = Counted::No;
                return Failure::Uncounted(what);
            }
            Err(_) => self.report.counted = Counted::Failed,
        }

        if let Some(screens) = &mut self.screens {
            screens.go_dark();
        }
        let Found { entry, volume, .. } = &self.found[start.entry];
        let volume = &mut self.volumes[*volume];
        let options = start.options.as_deref();
        let loaded = match start::load(volume, entry, options, start.files, &self.seal) {
            Ok(loaded) => loaded,
            Err(what) => return Failure::Broken(what),
        };
        start::prepare(&mut self.volumes, entry);

        self.report.entry.clone_from(&entry.id);
        self.report.skipped.retain(|(skipped, _)| *skipped != entry.id);
        self.report.why = Some(start.why);
        variables::report(&self.report);
        variables::set(cstr16!("LoaderEntrySelected"), &entry.id);
        let picks = [&self.variables.preferred, &self.variables.default];
        let picks = picks.into_iter().chain([&self.config.preferred, &self.config.default]);
        let remembers = picks.flatten().any(|pick| *pick == Pick::Saved);
        // Writing wears the memory of the firmware.
        let is_news = self.variables.last_booted.as_ref() != Some(&entry.id);
        if remembers && is_news && start.why != Why::OneShot {
            let _ = variables::keep(variables::LAST_BOOTED, Some(&entry.id));
        }
        variables::remember(entry);

        // A system that hangs before it has a watchdog of its own restarts the machine.
        let _ = boot::set_watchdog_timer(5 * 60, 0x10000, None);
        variables::set_time(cstr16!("LoaderTimeExecUSec"), clock::now());
        match loaded.run() {
            Ok(()) => Failure::Ended,
            Err(error) => Failure::Broken(format!("It gave up: {}", reason(error.status()))),
        }
    }

    /// Takes one of the tries of an entry, by renaming its file.
    fn count_try(&mut self, index: usize) -> Result<Counted, String> {
        let Found { entry, volume, file, .. } = &mut self.found[index];
        let Some((directory, name)) = file else { return Ok(Counted::No) };
        let Some(next) = name.taken() else { return Ok(Counted::No) };
        let path = format!("{directory}\\{next}");
        self.volumes[*volume]
            .rename(&format!("{directory}\\{name}"), &next.to_string())
            .map_err(|error| reason(error.status()))?;
        // The system finds the file by this to say that the boot worked.
        variables::set(variables::BOOT_COUNT_PATH, &path);
        if entry.kind == Kind::BundledUki {
            entry.program = path;
        }
        entry.tries = next.tries;
        *name = next;
        Ok(Counted::Yes)
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("surtr: {info}\r\nThe firmware goes on in 10 seconds.");
    clock::wait(10_000_000);
    // SAFETY: Nothing of surtr runs after this. Firmware frees what it knows of.
    let _ = unsafe { boot::exit(boot::image_handle(), Status::ABORTED, 0, core::ptr::null_mut()) };
    platform::reset(ResetType::COLD)
}
