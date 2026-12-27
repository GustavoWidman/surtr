//! Where everything goes on the screen.

use alloc::{borrow::Cow, format, string::ToString, vec::Vec};
use core::ops::Range;

use super::{Blaze, Canvas, Color, Font, MONO, NAMES};
use crate::menu::{Panel, Row, View};

const GROUND: Color = Color(0x100c0b);
const BRIGHT: Color = Color(0xf7f1ec);
const SOFT: Color = Color(0xb3a9a3);
const DIM: Color = Color(0x7f746d);
const EMBER: Color = Color(0xff9a4d);

/// A part of the screen, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    /// Its left column.
    pub x: i32,
    /// Its upper row.
    pub y: i32,
    /// Its columns.
    pub width: i32,
    /// Its rows.
    pub height: i32,
}

/// The menu on a screen of one size.
pub struct Scene {
    canvas: Canvas,
    blaze: Blaze,
    size: Sizes,
}

/// Lengths in pixels.
struct Sizes {
    /// The font of names.
    name: i32,
    /// The font of everything else, and how wide its characters are.
    text: i32,
    cell: i32,
    /// The columns that text may take.
    text_columns: Range<i32>,
    /// The rows that the list may take.
    list: Range<i32>,
    /// The baseline of the line at the bottom.
    foot: i32,
}

impl Scene {
    /// A scene for a screen of `width` and `height` pixels.
    pub fn new(width: i32, height: i32) -> Scene {
        // Screens that stand on their short side have no use for text that fits their height.
        let unit = height.min(width * 3 / 4).max(480);
        let pixels = |length: i32| length * unit / 1080;
        let blaze = Blaze::new(width, height, GROUND);
        let text = pixels(20).max(12);
        let left = (width / 15).max(text * 2);
        let foot = height - pixels(88).max(text * 2);
        let size = Sizes {
            name: pixels(44).max(text * 3 / 2),
            text,
            cell: MONO.width("0", text).max(1),
            text_columns: left..blaze.left(),
            list: height / 12..foot - text * 3,
            foot,
        };
        let mut canvas = Canvas::new(width, height);
        canvas.fill(0..width, 0..height, GROUND);
        Scene { canvas, blaze, size }
    }

    /// The picture.
    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    /// Draws the fire as it is after `time` milliseconds, with `heat` of 1024 parts. Gives back
    /// what changed.
    pub fn burn(&mut self, time: u32, heat: i32) -> Area {
        let rows = self.blaze.draw(&mut self.canvas, time, heat);
        let x = self.blaze.left();
        Area { x, y: rows.start, width: self.canvas.width() - x, height: rows.len() as i32 }
    }

    /// Draws the menu, or nothing in its place. Gives back what may have changed.
    pub fn write(&mut self, view: Option<&View>) -> Area {
        let columns = 0..self.size.text_columns.end;
        let rows = self.size.list.start.min(0)..self.canvas.height();
        self.canvas.fill(columns.clone(), rows.clone(), GROUND);
        if let Some(view) = view {
            match &view.panel {
                Some(panel) => self.panel(panel),
                None => self.list(view),
            }
            self.foot(view);
        }
        Area { x: 0, y: rows.start, width: columns.end, height: rows.len() as i32 }
    }

    /// Draws `text` from the column `x` on, as far as there is room. Gives back where it ends.
    fn line(&mut self, font: &Font, text: &str, size: i32, x: i32, y: i32, color: Color) -> i32 {
        let text = shortened(font, text, size, self.size.text_columns.end - x);
        font.draw(&mut self.canvas, &text, size, x, y, color)
    }

    fn list(&mut self, view: &View) {
        let Sizes { name, text, ref text_columns, ref list, .. } = self.size;
        let (left, list) = (text_columns.start, list.clone());
        // The height of each row. The versions of one system only take a line.
        let versions = view.system.is_some();
        let height = |row: &Row| match row {
            _ if versions => text * 19 / 10,
            Row { tool: true, .. } => text * 5 / 2,
            Row { detail: None, versions: 1, failed: false, .. } => name * 7 / 4,
            _ => name * 7 / 4 + text * 7 / 5,
        };
        let gap = name * 2 / 3;
        let mut tops = Vec::with_capacity(view.rows.len());
        let mut end = 0;
        let mut tools = false;
        for row in &view.rows {
            if row.tool && !tools && end > 0 {
                end += gap;
            }
            tools = row.tool;
            tops.push(end);
            end += height(row);
        }
        let head = if versions { name * 9 / 4 } else { 0 };
        let room = list.end - list.start - head;
        let top = if end <= room {
            list.start + head + (room - end) / 2
        } else {
            // The selected row stays in the middle, except at both ends of the list.
            let middle = tops[view.selected] + height(&view.rows[view.selected]) / 2;
            list.start + head - (middle - room / 2).clamp(0, end - room)
        };
        if let Some(system) = view.system {
            let y = if end <= room { top - head } else { list.start };
            self.line(&NAMES, system, name, left, y + name, BRIGHT);
        }
        for (index, (row, offset)) in view.rows.iter().zip(tops).enumerate() {
            let y = top + offset;
            if y >= list.start + head && y + height(row) <= list.end {
                self.row(row, y, index == view.selected, versions);
            }
        }
    }

    fn row(&mut self, row: &Row, y: i32, selected: bool, version: bool) {
        let Sizes { name, text, cell, ref text_columns, .. } = self.size;
        let left = text_columns.start;
        let (color, soft) = if selected { (BRIGHT, SOFT) } else { (DIM, DIM) };
        let small = version || row.tool;
        let base = y + if small { text * 5 / 4 } else { name };
        if selected {
            let size = if small { text } else { name * 3 / 5 };
            let base = base - if small { 0 } else { name / 20 };
            MONO.draw(&mut self.canvas, ">", size, left - cell * 2 - size / 4, base, EMBER);
        }
        if small {
            let what = if version { row.detail.unwrap_or(row.name) } else { row.name };
            let end = self.line(&MONO, what, text, left, base, color);
            if row.failed {
                self.line(&MONO, "failed", text, end + cell * 2, base, EMBER);
            }
            return;
        }
        self.line(&NAMES, row.name, name, left, base, color);
        let below = base + text * 9 / 5;
        match (row.failed, row.detail) {
            (true, _) => self.line(&MONO, "failed to start", text, left, below, EMBER),
            (_, Some(detail)) => self.line(&MONO, detail, text, left, below, soft),
            _ => 0,
        };
    }

    fn foot(&mut self, view: &View) {
        let Sizes { text, cell, ref text_columns, foot, .. } = self.size;
        let mut x = text_columns.start;
        if let Some(notice) = view.notice {
            self.line(&MONO, notice, text, x, foot, SOFT);
        } else if let Some(seconds) = view.starts_in {
            x = self.line(&MONO, "starts in ", text, x, foot, DIM);
            self.line(&MONO, &seconds.to_string(), text, x, foot, EMBER);
        } else {
            for (key, what) in &view.hints {
                x = self.line(&MONO, key, text, x, foot, EMBER) + cell;
                x = self.line(&MONO, what, text, x, foot, DIM) + cell * 3;
            }
        }
    }

    fn panel(&mut self, panel: &Panel) {
        let Sizes { name, text, cell, ref text_columns, ref list, .. } = self.size;
        let (left, width) = (text_columns.start, text_columns.end - text_columns.start);
        let (top, room) = (list.start, list.end - list.start);
        let head = name * 9 / 4;
        let step = text * 8 / 5;
        let most = ((room - head) / step).max(1) as usize;
        let columns = (width / cell).max(1) as usize;
        // Where a panel with so many lines below its heading starts.
        let place = |lines: usize| top + (room - head - lines as i32 * step).max(0) / 2;
        match panel {
            Panel::Editor { name: system, text: line, cursor } => {
                // The cursor can be behind the last character, so that's a place as well.
                let characters: Vec<char> = line.chars().chain([' ']).collect();
                let cursor = line[..*cursor].chars().count();
                let starts = line_starts(&characters, columns);
                let at = starts.partition_point(|&start| start <= cursor) - 1;
                let first = (at + 1).saturating_sub(most);
                let rows = first..starts.len().min(first + most);
                let y = place(rows.len());
                self.line(&NAMES, system, name, left, y + name, BRIGHT);
                for (y, row) in (0..).map(|index| y + head + text + index * step).zip(rows) {
                    let end = starts.get(row + 1).copied().unwrap_or(characters.len());
                    let place = |column: usize| left + column as i32 * cell;
                    if row == at {
                        let x = place(cursor - starts[row]);
                        self.canvas.fill(x..x + cell, y - text * 9 / 10..y + text * 2 / 5, EMBER);
                    }
                    for (column, character) in characters[starts[row]..end].iter().enumerate() {
                        let under_cursor = starts[row] + column == cursor;
                        let color = if under_cursor { GROUND } else { BRIGHT };
                        let character = character.to_string();
                        MONO.draw(&mut self.canvas, &character, text, place(column), y, color);
                    }
                }
            }
            Panel::Confirm { question, typed } => {
                let y = place(4);
                self.line(&NAMES, question, name, left, y + name, BRIGHT);
                let y = y + head + text;
                let ask = "type YES and press enter to go on";
                self.line(&MONO, ask, text, left, y, SOFT);
                MONO.draw(&mut self.canvas, ">", text, left, y + step * 2, EMBER);
                self.line(&MONO, typed, text, left + cell * 2, y + step * 2, BRIGHT);
            }
            Panel::Facts { name: heading, facts } => {
                let names = facts.iter().map(|(name, _)| name.chars().count()).max().unwrap_or(0);
                let indent = names + 3;
                let mut lines: Vec<(&str, Cow<str>)> = Vec::new();
                for (name, value) in facts {
                    let mut name = *name;
                    for line in wrapped(value, columns.saturating_sub(indent).max(8)) {
                        lines.push((name, line));
                        name = "";
                    }
                }
                lines.truncate(most);
                let y = place(lines.len());
                self.line(&NAMES, heading, name, left, y + name, BRIGHT);
                for (index, (of, value)) in (0..).zip(&lines) {
                    let y = y + head + text + index * step;
                    self.line(&MONO, of, text, left, y, DIM);
                    self.line(&MONO, value, text, left + indent as i32 * cell, y, BRIGHT);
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
    while text.len() - start > columns {
        let line = &text[start..start + columns];
        start += line.iter().rposition(|&character| character == ' ').map_or(columns, |at| at + 1);
        starts.push(start);
    }
    starts
}

/// Lines of `text` that have at most so many characters.
fn wrapped(text: &str, columns: usize) -> Vec<Cow<'_, str>> {
    let characters: Vec<char> = text.chars().collect();
    let starts = line_starts(&characters, columns);
    let ends = starts.iter().skip(1).copied().chain([characters.len()]);
    let line = |(&start, end): (&usize, usize)| Cow::Owned(characters[start..end].iter().collect());
    starts.iter().zip(ends).map(line).collect()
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
        assert_eq!(line_starts(&characters("abcdef"), 6), [0]);
        assert_eq!(line_starts(&characters(""), 6), [0]);
        assert_eq!(wrapped("ab cd efghijk", 5), ["ab ", "cd ", "efghi", "jk"]);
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
                for area in [scene.burn(light as u32 * 7, light), scene.write(Some(&menu.view()))] {
                    assert!(area.x >= 0 && area.x + area.width <= width);
                    assert!(area.y >= 0 && area.y + area.height <= height);
                }
                menu.press(key);
            }
            scene.write(None);
            let left = scene.size.text_columns.start;
            let ground = |y| scene.canvas.pixels()[(y * width + left) as usize] == GROUND.0;
            assert!((0..height * 3 / 4).all(ground), "nothing is left of the menu");
        }
        let mut scene = Scene::new(800, 600);
        scene.write(Some(&Menu::new(&[], 0, settings).view()));
    }
}
