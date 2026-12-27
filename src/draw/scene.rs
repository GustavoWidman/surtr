//! Where everything goes on the screen.

use alloc::{borrow::Cow, format, string::ToString, vec::Vec};
use core::ops::Range;

use super::{
    Canvas, Color, Horizon, MEDIUM, MONO, REGULAR,
    font::{Font, ONE, Shape},
    horizon::FULL,
};
use crate::menu::{Panel, Row, View};

const BRIGHT: Color = Color(0xf6efe7);
const SOFT: Color = Color(0xa89e95);
const DIM: Color = Color(0x786f68);
const EMBER: Color = Color(0xff9a52);

/// The menu on a screen of one size.
pub struct Scene {
    horizon: Horizon,
    /// The horizon without the menu in front of it, with its light at the moment.
    background: Canvas,
    canvas: Canvas,
    light: i32,
    /// The rows of the last picture that text was in.
    text: Range<i32>,
    size: Sizes,
}

/// Lengths in pixels.
struct Sizes {
    /// The font of names.
    name: i32,
    /// The font of everything else.
    text: i32,
    /// The most that text may be wide.
    width: i32,
    /// The rows that the list may take.
    list: Range<i32>,
    /// The baseline of the line at the bottom.
    foot: i32,
}

impl Scene {
    /// A scene for a screen of `width` and `height` pixels.
    pub fn new(width: i32, height: i32) -> Scene {
        // Screens that stand on their short side have no use for text that fits their height.
        let short = height.min(width * 3 / 4);
        let unit = (short * 256 / 1080).max(150);
        let pixels = |length: i32| length * unit / 256;
        let edge = height * 79 / 100;
        let horizon = Horizon::new(width, edge, unit);
        let size = Sizes {
            name: pixels(34),
            text: pixels(21),
            width: (width * 9 / 10).min(pixels(1100)),
            list: height / 12..edge - pixels(56),
            foot: height - pixels(64),
        };
        let mut background = Canvas::new(width, height);
        horizon.draw(&mut background, 0, height, 0);
        let mut canvas = Canvas::new(width, height);
        canvas.copy(&background, 0..height);
        Scene { horizon, background, canvas, light: 0, text: 0..0, size }
    }

    /// The picture.
    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    /// Draws `view` with a fire of `light` in 1024 parts. Gives back the rows that changed.
    pub fn draw(&mut self, view: Option<&View>, light: i32) -> Range<i32> {
        let height = self.canvas.height();
        let mut changed = self.text.clone();
        if light != self.light {
            self.light = light;
            let glow = self.horizon.top().max(0)..height;
            self.horizon.draw(&mut self.background, glow.start, glow.end, light.min(FULL));
            changed = join(changed, glow);
        }
        self.canvas.copy(&self.background, changed.clone());
        self.canvas.drawn = 0..0;
        if let Some(view) = view {
            match &view.panel {
                Some(panel) => self.panel(panel),
                None => self.list(view),
            }
            self.foot(view);
        }
        self.text = self.canvas.drawn.clone();
        join(changed, self.text.clone())
    }

    /// Draws `text` around the middle of the screen.
    fn centered(&mut self, font: &Font, text: &str, size: i32, y: i32, color: Color) -> Range<i32> {
        let text = shortened(font, text, size, self.size.width);
        let x = (self.canvas.width() - font.width(&text, size)) / 2;
        x..font.draw(&mut self.canvas, &text, size, x, y, color)
    }

    /// Draws `text` from `x` on.
    fn line(&mut self, text: &str, size: i32, x: i32, y: i32, color: Color) -> Range<i32> {
        let text = shortened(&REGULAR, text, size, self.size.width);
        x..REGULAR.draw(&mut self.canvas, &text, size, x, y, color)
    }

    fn list(&mut self, view: &View) {
        let Sizes { name, text, ref list, .. } = self.size;
        let list = list.clone();
        // The height of each row. The versions of one system are only told apart by one line.
        let versions = view.system.is_some();
        let height = |row: &Row| match row {
            _ if versions => text * 2,
            Row { tool: true, .. } => text * 5 / 2,
            Row { detail: None, versions: 1, failed: false, .. } => name * 2,
            _ => name * 2 + text * 3 / 2,
        };
        let gap = name * 3 / 4;
        let mut tops = Vec::with_capacity(view.rows.len() + 1);
        let mut y = 0;
        let mut tools = false;
        for row in &view.rows {
            if row.tool && !tools && y > 0 {
                y += gap;
            }
            tools = row.tool;
            tops.push(y);
            y += height(row);
        }
        let head = if versions { name * 5 / 2 } else { 0 };
        let room = list.end - list.start - head;
        let top = if y <= room {
            list.start + head + (room - y) * 9 / 20
        } else {
            // The selected row stays in the middle, except at both ends of the list.
            let middle = tops[view.selected] + height(&view.rows[view.selected]) / 2;
            list.start + head - (middle - room / 2).clamp(0, y - room)
        };
        if let Some(system) = view.system {
            let y = if y <= room { top - head } else { list.start };
            self.centered(&MEDIUM, system, name, y + name, BRIGHT);
        }
        // The versions of a system are lines of much the same text, which only line up from the left.
        let widest = |row: &Row| REGULAR.width(row.detail.unwrap_or(row.name), text);
        let widest = view.rows.iter().map(widest).max().unwrap_or(0).min(self.size.width);
        let left = versions.then_some((self.canvas.width() - widest) / 2);
        for (index, (row, offset)) in view.rows.iter().zip(tops).enumerate() {
            let y = top + offset;
            if y < list.start + head - 1 || y + height(row) > list.end + 1 {
                continue;
            }
            self.row(row, y, index == view.selected, left);
        }
    }

    fn row(&mut self, row: &Row, y: i32, selected: bool, version_at: Option<i32>) {
        let Sizes { name, text, .. } = self.size;
        let color = if selected { BRIGHT } else { DIM };
        if version_at.is_some() || row.tool {
            let base = y + text * 13 / 10;
            let place = match version_at {
                Some(x) => self.line(row.detail.unwrap_or(row.name), text, x, base, color),
                None => self.centered(&REGULAR, row.name, text, base, color),
            };
            if row.failed {
                REGULAR.draw(&mut self.canvas, "failed", text, place.end + text, base, EMBER);
            }
            if selected {
                self.pointer(place.start - text, base - REGULAR.x_height(text) / 2, text);
            }
            return;
        }
        let base = y + name * 5 / 4;
        let place = self.centered(&MEDIUM, row.name, name, base, color);
        if selected {
            self.pointer(place.start - name * 4 / 5, base - MEDIUM.x_height(name) / 2, name);
        }
        let color = if selected { SOFT } else { DIM };
        let below = base + text * 8 / 5;
        match (row.failed, row.detail) {
            (true, _) => drop(self.centered(&REGULAR, "failed to start", text, below, EMBER)),
            (_, Some(detail)) => drop(self.centered(&REGULAR, detail, text, below, color)),
            _ => {}
        }
    }

    /// A small flame-colored triangle in front of what's selected.
    fn pointer(&mut self, x: i32, y: i32, size: i32) {
        let (x, y, half) = (x * ONE, y * ONE, size * ONE / 6);
        let mut shape = Shape::default();
        let mut at = (x, y - half);
        for to in [(x + half * 5 / 3, y), (x, y + half), (x, y - half)] {
            shape.line(&mut at, to);
        }
        shape.fill(&mut self.canvas, EMBER);
    }

    fn foot(&mut self, view: &View) {
        let Sizes { text, foot, .. } = self.size;
        if let Some(notice) = view.notice {
            self.centered(&REGULAR, notice, text, foot, SOFT);
        } else if let Some(seconds) = view.starts_in {
            self.centered(&REGULAR, &format!("starts in {seconds}"), text, foot, SOFT);
        } else {
            let (space, gap) = (text / 2, text * 2);
            let width = |&(key, what): &(&str, &str)| {
                MEDIUM.width(key, text) + space + REGULAR.width(what, text)
            };
            let all: i32 = view.hints.iter().map(width).sum();
            let gaps = gap * (view.hints.len() as i32 - 1).max(0);
            let mut x = (self.canvas.width() - all - gaps) / 2;
            for (key, what) in &view.hints {
                x = MEDIUM.draw(&mut self.canvas, key, text, x, foot, SOFT) + space;
                x = REGULAR.draw(&mut self.canvas, what, text, x, foot, DIM) + gap;
            }
        }
    }

    fn panel(&mut self, panel: &Panel) {
        let Sizes { name, text, width, ref list, .. } = self.size;
        let (top, bottom) = (list.start, list.end);
        let left = (self.canvas.width() - width) / 2;
        match panel {
            Panel::Editor { name: system, text: line, cursor } => {
                let cell = MONO.width("0", text).max(1);
                let columns = (width / cell).max(1) as usize;
                let characters: Vec<char> = line.chars().collect();
                let cursor = line[..*cursor].chars().count();
                let starts = line_starts(&characters, columns);
                let at = starts.partition_point(|&start| start <= cursor) - 1;
                let step = text * 8 / 5;
                let room = ((bottom - top - name * 3) / step).max(1) as usize;
                let first = (at + 1).saturating_sub(room);
                let rows = first..starts.len().min(first + room);
                let height = name * 3 + rows.len() as i32 * step;
                let y = top + (bottom - top - height) * 9 / 20;
                self.centered(&MEDIUM, system, name, y + name, BRIGHT);
                for (y, row) in (0..).map(|index| y + name * 3 + index * step).zip(rows) {
                    let end = starts.get(row + 1).copied().unwrap_or(characters.len());
                    let place = |column: usize| left + column as i32 * cell;
                    for (column, character) in characters[starts[row]..end].iter().enumerate() {
                        let character = character.encode_utf8(&mut [0; 4]).to_string();
                        MONO.draw(&mut self.canvas, &character, text, place(column), y, BRIGHT);
                    }
                    if row == at {
                        let x = place(cursor - starts[row]);
                        let wide = (text / 9).max(1);
                        self.canvas.fill(
                            x - wide / 2..x - wide / 2 + wide,
                            y - text..y + text / 3,
                            EMBER,
                        );
                    }
                }
            }
            Panel::Confirm { question, typed } => {
                let y = (top + bottom) / 2 - name;
                self.centered(&MEDIUM, question, name, y, BRIGHT);
                self.centered(
                    &REGULAR,
                    "Type YES and press enter to go on.",
                    text,
                    y + name * 3 / 2,
                    SOFT,
                );
                self.centered(&MONO, typed, name, y + name * 7 / 2, EMBER);
            }
            Panel::Facts { name: heading, facts } => {
                let step = text * 17 / 10;
                let names =
                    facts.iter().map(|(name, _)| MEDIUM.width(name, text)).max().unwrap_or(0);
                let gap = text * 3 / 2;
                let room = (width - names - gap).max(text);
                let mut lines: Vec<(&str, Cow<str>)> = Vec::new();
                for (name, value) in facts {
                    let mut name = *name;
                    for line in wrapped(value, text, room) {
                        lines.push((name, line));
                        name = "";
                    }
                }
                let widest =
                    lines.iter().map(|(_, line)| REGULAR.width(line, text)).max().unwrap_or(0);
                let left = (self.canvas.width() - names - gap - widest) / 2;
                let fit = (((bottom - top) - name * 5 / 2) / step).max(1) as usize;
                let lines = &lines[..lines.len().min(fit)];
                let height = name * 5 / 2 + lines.len() as i32 * step;
                let y = top + ((bottom - top) - height) * 9 / 20;
                self.centered(&MEDIUM, heading, name, y + name, BRIGHT);
                for (index, (name_of, line)) in lines.iter().enumerate() {
                    let y = y + name * 5 / 2 + index as i32 * step + text;
                    let x = left + names - MEDIUM.width(name_of, text);
                    MEDIUM.draw(&mut self.canvas, name_of, text, x, y, SOFT);
                    REGULAR.draw(&mut self.canvas, line, text, left + names + gap, y, BRIGHT);
                }
            }
        }
    }
}

fn shortened<'a>(font: &Font, text: &'a str, size: i32, width: i32) -> Cow<'a, str> {
    match font.fit(text, size, width) {
        (text, false) => Cow::Borrowed(text),
        (text, true) => Cow::Owned(format!("{text}…")),
    }
}

/// Where each line of `text` starts if a line has room for so many characters. Lines end behind
/// a space where there is one.
fn line_starts(text: &[char], columns: usize) -> Vec<usize> {
    let mut starts = alloc::vec![0];
    let mut start = 0;
    // The cursor may stand behind the last character, so a full line has another one below it.
    while text.len() - start >= columns {
        let line = &text[start..start + columns];
        start += line.iter().rposition(|&character| character == ' ').map_or(columns, |at| at + 1);
        starts.push(start);
    }
    starts
}

/// Lines of `text` that are at most `width` pixels wide, broken at spaces where there are any.
fn wrapped(text: &str, size: i32, width: i32) -> Vec<Cow<'_, str>> {
    let mut lines = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if REGULAR.width(rest, size) <= width {
            lines.push(Cow::Borrowed(rest));
            break;
        }
        let fits = |&(end, _): &(usize, char)| REGULAR.width(&rest[..end], size) <= width;
        let end = rest.char_indices().skip(1).take_while(fits).last().map_or(1, |(end, _)| end);
        let end = (end..=rest.len()).find(|&end| rest.is_char_boundary(end)).unwrap_or(rest.len());
        let end = rest[..end].rfind(' ').filter(|&space| space > 0).unwrap_or(end);
        lines.push(Cow::Borrowed(rest[..end].trim_end()));
        rest = rest[end..].trim_start();
    }
    lines
}

fn join(a: Range<i32>, b: Range<i32>) -> Range<i32> {
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b,
        (_, true) => a,
        _ => a.start.min(b.start)..a.end.max(b.end),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Entry, Kind, Timeout,
        menu::{Key, Menu, Settings},
    };

    #[test]
    fn breaks_lines_behind_spaces() {
        let characters = |text: &str| text.chars().collect::<Vec<_>>();
        assert_eq!(line_starts(&characters("ab cd efghijk"), 6), [0, 6, 12]);
        assert_eq!(line_starts(&characters("abcdef"), 6), [0, 6]);
        assert_eq!(line_starts(&characters(""), 6), [0]);
        assert_eq!(wrapped("", 20, 100), [] as [&str; 0]);
        for width in 0..60 {
            let lines = wrapped("eins zwei\u{4e16}\u{754c}  drei", 20, width);
            let text: alloc::string::String = lines.concat().replace(' ', "");
            assert_eq!(text, "einszwei\u{4e16}\u{754c}drei");
        }
    }

    /// Every state of the menu, on screens of every shape.
    #[test]
    fn draws_on_any_screen() {
        let long = "word ".repeat(400);
        let mut entries = Vec::new();
        for version in 0..60 {
            entries.push(Entry {
                title: Some(format!("Linux (version {version} {})", &long[..version * 5])),
                options: Some(long.clone()),
                ..Entry::new(format!("{version}.conf"), Kind::Linux, "\\linux")
            });
        }
        let settings = Settings { timeout: Timeout::Seconds(3), editor: true, firmware: true };
        for (width, height) in [(320, 200), (640, 480), (1200, 1920), (3840, 2160)] {
            let mut scene = Scene::new(width, height);
            let mut menu = Menu::new(&entries, 40, settings);
            let mut steps: Vec<Key> = alloc::vec![Key::Right, Key::Home, Key::Down, Key::End];
            steps.extend(['i', 'x', '?', 'x', 'e'].map(Key::Char));
            steps.extend([Key::Home, Key::Char('x'), Key::Escape, Key::Left]);
            for (light, key) in (0..).step_by(100).zip(steps) {
                let changed = scene.draw(Some(&menu.view()), light);
                assert!(changed.start >= 0 && changed.end <= height && !changed.is_empty());
                menu.press(key);
            }
            let changed = scene.draw(None, FULL);
            assert_eq!(changed.end, height);
            assert_eq!(scene.draw(None, FULL), 0..0);
        }
        let mut scene = Scene::new(800, 600);
        scene.draw(Some(&Menu::new(&[], 0, settings).view()), 0);
    }
}
