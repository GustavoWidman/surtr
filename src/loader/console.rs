//! Keys, the screen, and terminals on serial ports.

use alloc::{string::String, vec::Vec};

use surtr::{
    ConsoleMode, Label,
    draw::{Area, Look, Scene},
    menu::{Key, Panel, View},
};
use uefi::{
    CString16, Handle,
    boot::{self, ScopedProtocol},
    proto::{
        console::{
            gop::{BltOp, BltPixel, BltRegion, GraphicsOutput},
            text::{Color, Input, InputEx, Key as Typed, Output, ScanCode},
        },
        device_path::{DevicePath, DeviceSubType, DeviceType},
    },
    system, table,
};

use super::disk::protocol;

/// Everything that types.
pub struct Keyboard {
    main: Option<ScopedProtocol<InputEx>>,
    /// Tablets have a keyboard on their screen that isn't part of the console.
    other: Option<ScopedProtocol<InputEx>>,
    plain: Option<ScopedProtocol<Input>>,
}

fn console_in() -> Option<Handle> {
    let table = table::system_table_raw()?;
    // SAFETY: The table is there until the system takes over.
    unsafe { Handle::from_ptr(table.as_ref().stdin_handle) }
}

fn console_out() -> Option<Handle> {
    let table = table::system_table_raw()?;
    // SAFETY: As above.
    unsafe { Handle::from_ptr(table.as_ref().stdout_handle) }
}

impl Keyboard {
    pub fn new() -> Keyboard {
        let console = console_in();
        let main = console.and_then(|handle| protocol::<InputEx>(handle).ok());
        let plain =
            console.filter(|_| main.is_none()).and_then(|handle| protocol::<Input>(handle).ok());
        let other = boot::get_handle_for_protocol::<InputEx>()
            .ok()
            .filter(|&handle| Some(handle) != console)
            .and_then(|handle| protocol::<InputEx>(handle).ok());
        Keyboard { main, other, plain }
    }

    /// The next key that was pressed, if there is one.
    pub fn next(&mut self) -> Option<Key> {
        for keyboard in [&mut self.main, &mut self.other].into_iter().flatten() {
            while let Ok(Some(typed)) = keyboard.read_key() {
                // The left control key and the right one.
                const CONTROL: u32 = 0x8 | 0x4;
                let held = typed.key_state.key_shift_state;
                let held = held.is_some_and(|held| held.bits() & CONTROL != 0);
                if let Some(key) = translated(typed.key, held) {
                    return Some(key);
                }
            }
        }
        let plain = self.plain.as_mut()?;
        while let Ok(Some(typed)) = plain.read_key() {
            if let Some(key) = translated(typed, false) {
                return Some(key);
            }
        }
        None
    }
}

fn translated(typed: Typed, control: bool) -> Option<Key> {
    Some(match typed {
        Typed::Special(code) => match code {
            ScanCode::UP => Key::Up,
            ScanCode::DOWN => Key::Down,
            ScanCode::RIGHT => Key::Right,
            ScanCode::LEFT => Key::Left,
            ScanCode::HOME => Key::Home,
            ScanCode::END => Key::End,
            ScanCode::DELETE => Key::Delete,
            ScanCode::PAGE_UP => Key::PageUp,
            ScanCode::PAGE_DOWN => Key::PageDown,
            ScanCode::ESCAPE => Key::Escape,
            ScanCode(code @ 0x0b..=0x16) => Key::Function((code - 0x0a) as u8),
            _ => return None,
        },
        Typed::Printable(character) => match char::from(character) {
            '\r' | '\n' => Key::Enter,
            '\u{8}' | '\u{7f}' => Key::Backspace,
            '\u{1b}' => Key::Escape,
            '\0' => return None,
            letter if control && letter.is_ascii_alphabetic() => {
                Key::Char(char::from(letter as u8 & 0x1f))
            }
            character => Key::Char(character),
        },
    })
}

/// A screen that can be drawn on.
pub struct Screen {
    graphics: ScopedProtocol<GraphicsOutput>,
    scene: Scene,
}

impl Screen {
    pub fn new(mode: ConsoleMode, look: &Look) -> Option<Screen> {
        // The console's own one draws on all screens at once.
        let mut graphics = console_out()
            .and_then(|handle| protocol::<GraphicsOutput>(handle).ok())
            .or_else(|| protocol(boot::get_handle_for_protocol::<GraphicsOutput>().ok()?).ok())?;
        let size = |(width, height): (usize, usize)| width * height;
        let largest = graphics.modes().max_by_key(|mode| size(mode.info().resolution()));
        if let Some(largest) = largest.filter(|_| mode == ConsoleMode::Max)
            && size(largest.info().resolution()) > size(graphics.current_mode_info().resolution())
        {
            // The screen that is there will do otherwise.
            let _ = graphics.set_mode(&largest);
        }
        let (width, height) = graphics.current_mode_info().resolution();
        if width == 0 || height == 0 {
            return None;
        }
        system::with_stdout(|console| {
            let _ = console.enable_cursor(false);
        });
        let scene = Scene::new(width as i32, height as i32, look);
        let mut screen = Screen { graphics, scene };
        screen.show(Area { x: 0, y: 0, width: width as i32, height: height as i32 });
        Some(screen)
    }

    /// Draws the menu, or takes it away.
    pub fn write(&mut self, view: Option<&View>) {
        let area = self.scene.write(view);
        self.show(area);
    }

    /// Draws the fire.
    pub fn burn(&mut self, milliseconds: u32, heat: i32) {
        let area = self.scene.burn(milliseconds, heat);
        self.show(area);
    }

    fn show(&mut self, area: Area) {
        if area.width <= 0 || area.height <= 0 {
            return;
        }
        let canvas = self.scene.canvas();
        let pixels = canvas.pixels();
        // SAFETY: Both are four bytes: blue, green, red, and one that means nothing.
        let buffer = unsafe {
            core::slice::from_raw_parts(pixels.as_ptr().cast::<BltPixel>(), pixels.len())
        };
        let corner = (area.x as usize, area.y as usize);
        // A picture that doesn't get to the screen is no reason not to boot.
        let _ = self.graphics.blt(BltOp::BufferToVideo {
            buffer,
            src: BltRegion::SubRectangle { coords: corner, px_stride: canvas.width() as usize },
            dest: corner,
            dims: (area.width as usize, area.height as usize),
        });
    }
}

/// Terminals that show the menu as text.
pub struct Terminals {
    outputs: Vec<ScopedProtocol<Output>>,
    shown: String,
}

impl Terminals {
    /// All serial ports that the firmware's console is on, or the console itself if there is
    /// no `screen`.
    pub fn new(screen: bool) -> Terminals {
        let console = console_out();
        let handles = if screen {
            let all = boot::find_handles::<Output>().unwrap_or_default();
            all.into_iter().filter(|&handle| Some(handle) != console && is_serial(handle)).collect()
        } else {
            Vec::from_iter(console)
        };
        let outputs = handles.into_iter().filter_map(|handle| protocol(handle).ok()).collect();
        Terminals { outputs, shown: String::new() }
    }

    /// Shows the menu, or clears it away. Serial ports are slow, so this writes nothing if the
    /// same is there already.
    pub fn write(&mut self, view: Option<&View>) {
        if self.outputs.is_empty() {
            return;
        }
        let text = view.map(text).unwrap_or_default();
        if text == self.shown {
            return;
        }
        // Only the countdown at the end changes while nobody types.
        let (body, foot) = text.rsplit_once("\r\n").unwrap_or(("", &text));
        let same = self.shown.rsplit_once("\r\n").is_some_and(|(shown, _)| shown == body);
        for output in &mut self.outputs {
            let wrote = if same && !foot.is_empty() {
                output
                    .output_string(&encoded("\r"))
                    .and_then(|()| output.output_string(&encoded(foot)))
            } else {
                output
                    .set_color(Color::LightGray, Color::Black)
                    .and_then(|()| output.clear())
                    .and_then(|()| output.output_string(&encoded(&text)))
            };
            // A terminal nobody listens to.
            let _ = wrote;
        }
        self.shown = text;
    }
}

/// Whether the path of a console goes over a serial port.
fn is_serial(handle: Handle) -> bool {
    protocol::<DevicePath>(handle).is_ok_and(|path| {
        path.node_iter()
            .any(|node| node.full_type() == (DeviceType::MESSAGING, DeviceSubType::MESSAGING_UART))
    })
}

fn encoded(text: &str) -> CString16 {
    let plain: String = text
        .chars()
        .map(|character| match character {
            '→' => '>',
            '←' => '<',
            '↑' => '^',
            '↓' => 'v',
            '−' => '-',
            other => other,
        })
        .collect();
    CString16::try_from(plain.as_str()).unwrap_or_default()
}

/// `NixOS (epitaph 0.277.1)`
fn name(label: &Label) -> String {
    match label.kernel {
        Some(kernel) => alloc::format!("{} ({})", label.name, kernel.to_lowercase()),
        None => String::from(label.name),
    }
}

/// The menu as lines of text, with the one that changes most at the end.
fn text(view: &View) -> String {
    let mut lines: Vec<String> = Vec::new();
    match &view.panel {
        None => {
            if let Some(system) = &view.system {
                lines.push(alloc::format!("  {}\r\n", name(system)));
            }
            // A terminal has at least 24 lines.
            const LINES: usize = 18;
            let last = view.rows.len().saturating_sub(LINES);
            let first = view.selected.saturating_sub(LINES / 2).min(last);
            for (index, row) in view.rows.iter().enumerate().skip(first).take(LINES) {
                let mut line = String::from(if index == view.selected { "> " } else { "  " });
                match (row.label.detail, &view.system) {
                    (Some(detail), Some(_)) => line.push_str(detail),
                    (Some(detail), None) => {
                        line.push_str(&name(&row.label));
                        line.push_str("  ");
                        line.push_str(detail);
                    }
                    (None, _) => line.push_str(&name(&row.label)),
                }
                if row.failed {
                    line.push_str("  failed");
                }
                lines.push(line);
            }
        }
        Some(Panel::Editor { name, text, cursor }) => {
            lines.push(alloc::format!("  {name}\r\n"));
            // The cursor is a bar between the characters.
            lines.push(alloc::format!("{}|{}", &text[..*cursor], &text[*cursor..]));
        }
        Some(Panel::Confirm { question, typed }) => {
            lines.push(alloc::format!("  {question}\r\n"));
            lines.push(alloc::format!("  type YES and press enter to go on: {typed}"));
        }
        Some(Panel::Facts { name, facts }) => {
            lines.push(alloc::format!("  {name}\r\n"));
            lines.extend(facts.iter().map(|(name, value)| alloc::format!("  {name:<12}{value}")));
        }
    }
    let foot = match (view.notice, view.starts_in) {
        (Some(notice), _) => String::from(notice),
        (_, Some(seconds)) => alloc::format!("starts in {seconds}  "),
        _ => {
            let hints: Vec<String> =
                view.hints.iter().map(|(key, what)| alloc::format!("{key} {what}")).collect();
            hints.join("   ")
        }
    };
    alloc::format!("\r\n{}\r\n\r\n  {foot}", lines.join("\r\n"))
}
