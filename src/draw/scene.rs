//! Where everything goes on the screen.

use alloc::{borrow::Cow, format, string::ToString, vec::Vec};
use core::ops::Range;

use super::{Blaze, Canvas, Color, Font, Look, MONO, NAMES};
use crate::{
    Label,
    menu::{Panel, Row, View},
};

/// What things are drawn in.
#[derive(Clone, Copy)]
struct Colors {
    ground: Color,
    bright: Color,
    soft: Color,
    dim: Color,
    ember: Color,
}

impl Colors {
    fn new(look: &Look) -> Colors {
        let ground = look.background;
        let (bright, ember) = if look.is_light() {
            (Color(0x1b1512), Color(0xbc4a10))
        } else {
            (Color(0xf7f1ec), Color(0xff9a4d))
        };
        Colors {
            ground,
            bright,
            soft: bright.over(ground, 181),
            dim: bright.over(ground, 124),
            ember,
        }
    }
}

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
    colors: Colors,
    /// The picture, unless it's turned off.
    blaze: Option<Blaze>,
    moves: bool,
    size: Sizes,
}

/// Lengths in pixels.
struct Sizes {
    /// The font of names.
    name: i32,
    /// The font of everything else, and how wide its characters are.
    text: i32,
    cell: i32,
    /// The columns that text may take, and whether it's in the middle of them.
    text_columns: Range<i32>,
    centered: bool,
    /// The columns that belong to the menu, with what's empty around the text.
    own_columns: Range<i32>,
    /// The rows that the list may take.
    list: Range<i32>,
    /// The baseline of the line at the bottom.
    foot: i32,
}

impl Scene {
    /// A scene for a screen of `width` and `height` pixels.
    pub fn new(width: i32, height: i32, look: &Look) -> Scene {
        // Screens that stand on their short side have no use for text that fits their height.
        let unit = height.min(width * 3 / 4).max(480);
        let pixels = |length: i32| length * unit / 1080;
        let colors = Colors::new(look);
        // The picture is light on dark. The other way round it looks like a negative.
        let has_picture = look.sword && !look.is_light();
        let blaze = has_picture.then(|| Blaze::new(width, height, look.background));
        let text = pixels(20).max(12);
        let cell = MONO.width("0", text).max(1);
        let left = (width / 15).max(text * 2);
        let text_columns = match &blaze {
            Some(blaze) => left..blaze.left(),
            None => {
                // Lines that go on and on are hard to read.
                let half = (width / 2 - left).min(cell * 48);
                width / 2 - half..width / 2 + half
            }
        };
        let foot = height - pixels(88).max(text * 2);
        let size = Sizes {
            name: pixels(44).max(text * 3 / 2),
            text,
            cell,
            text_columns,
            centered: blaze.is_none(),
            own_columns: 0..blaze.as_ref().map_or(width, Blaze::left),
            list: height / 12..foot - text * 3,
            foot,
        };
        let mut canvas = Canvas::new(width, height);
        canvas.fill(0..width, 0..height, colors.ground);
        let mut scene = Scene { canvas, colors, blaze, moves: true, size };
        if !look.animation {
            scene.burn(0, 0);
            scene.moves = false;
        }
        scene
    }

    /// The picture.
    pub fn canvas(&self) -> &Canvas {
        &self.canvas
    }

    /// Draws the fire as it is after `time` milliseconds, with `heat` of 1024 parts. Gives back
    /// what changed, which is nothing if there is no fire, or it doesn't move.
    pub fn burn(&mut self, time: u32, heat: i32) -> Area {
        let Some(blaze) = self.blaze.as_mut().filter(|_| self.moves) else {
            return Area { x: 0, y: 0, width: 0, height: 0 };
        };
        let rows = blaze.draw(&mut self.canvas, time, heat);
        let x = blaze.left();
        Area { x, y: rows.start, width: self.canvas.width() - x, height: rows.len() as i32 }
    }

    /// Draws the menu, or nothing in its place. Gives back what may have changed.
    pub fn write(&mut self, view: Option<&View>) -> Area {
        let columns = self.size.own_columns.clone();
        self.canvas.fill(columns.clone(), 0..self.canvas.height(), self.colors.ground);
        if let Some(view) = view {
            match &view.panel {
                Some(panel) => self.panel(panel),
                None => self.list(view),
            }
            self.foot(view);
        }
        Area { x: 0, y: 0, width: columns.end, height: self.canvas.height() }
    }

    /// Draws `text` from the column `x` on, as far as there is room. Gives back where it ends.
    fn line(&mut self, font: &Font, text: &str, size: i32, x: i32, y: i32, color: Color) -> i32 {
        let text = shortened(font, text, size, self.size.text_columns.end - x);
        font.draw(&mut self.canvas, &text, size, x, y, color)
    }

    /// The column where something that is so wide starts.
    fn place(&self, width: i32) -> i32 {
        let Range { start, end } = self.size.text_columns;
        if self.size.centered { start + ((end - start - width) / 2).max(0) } else { start }
    }

    fn list(&mut self, view: &View) {
        let Sizes { name, text, centered, ref list, .. } = self.size;
        let list = list.clone();
        // The height of each row. The versions of one system only take a line.
        let versions = view.system.is_some();
        let height = |row: &Row| {
            let Label { kernel, detail, .. } = row.label;
            match row {
                _ if versions => text * 19 / 10,
                Row { tool: true, .. } => text * 5 / 2,
                _ => {
                    let has_detail = detail.is_some() || row.failed;
                    let lines = i32::from(has_detail) + i32::from(centered && kernel.is_some());
                    name * 7 / 4 + lines * text * 7 / 5
                }
            }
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
            self.name(&system, y + name, true);
        }
        for (index, (row, offset)) in view.rows.iter().zip(tops).enumerate() {
            let y = top + offset;
            if y >= list.start + head && y + height(row) <= list.end {
                self.row(row, y, index == view.selected, versions);
            }
        }
    }

    /// Draws the name of a system, and the kernel that it runs on beside it. Gives back where
    /// the name starts.
    fn name(&mut self, label: &Label, base: i32, selected: bool) -> i32 {
        let Sizes { name, text, cell, centered, .. } = self.size;
        let Colors { bright, dim, ember, .. } = self.colors;
        let (color, other) = if selected { (bright, ember) } else { (dim, dim) };
        let x = self.place(NAMES.width(label.name, name));
        let end = self.line(&NAMES, label.name, name, x, base, color);
        if let Some(kernel) = label.kernel.filter(|_| !centered) {
            self.line(&MONO, &kernel.to_lowercase(), text, end + cell * 3 / 2, base, other);
        }
        x
    }

    /// Draws a line of text. Gives back where it starts.
    fn small(&mut self, text: &str, base: i32, color: Color) -> i32 {
        let x = self.place(MONO.width(text, self.size.text));
        self.line(&MONO, text, self.size.text, x, base, color);
        x
    }

    fn row(&mut self, row: &Row, y: i32, selected: bool, version: bool) {
        let Sizes { name, text, cell, centered, .. } = self.size;
        let Colors { bright, soft, dim, ember, .. } = self.colors;
        let color = if selected { bright } else { dim };
        let small = version || row.tool;
        let base = y + if small { text * 5 / 4 } else { name };
        let left = if small {
            let Label { name, detail, .. } = row.label;
            let what = if version { detail.unwrap_or(name) } else { name };
            let x = self.small(what, base, color);
            if row.failed {
                let end = x + MONO.width(what, text) + cell * 2;
                self.line(&MONO, "failed", text, end, base, ember);
            }
            x
        } else {
            let mut below = base + text * 9 / 5;
            // In the middle of the screen it would pull the name to one side.
            if let Some(kernel) = row.label.kernel.filter(|_| centered) {
                self.small(&kernel.to_lowercase(), below, if selected { ember } else { dim });
                below += text * 7 / 5;
            }
            if row.failed {
                self.small("failed to start", below, ember);
            } else if let Some(detail) = row.label.detail {
                self.small(detail, below, if selected { soft } else { dim });
            }
            self.name(&row.label, base, selected)
        };
        if selected {
            let size = if small { text } else { name * 3 / 5 };
            let base = base - if small { 0 } else { name / 20 };
            MONO.draw(&mut self.canvas, ">", size, left - cell * 2 - size / 4, base, ember);
        }
    }

    fn foot(&mut self, view: &View) {
        let Sizes { text, cell, foot, .. } = self.size;
        let Colors { soft, dim, ember, .. } = self.colors;
        let seconds = view.starts_in.map(|seconds| seconds.to_string());
        // Pieces of text, how far each is from the one before, and their colors.
        let mut pieces: Vec<(&str, i32, Color)> = Vec::new();
        if let Some(notice) = view.notice {
            pieces.push((notice, 0, soft));
        } else if let Some(seconds) = &seconds {
            pieces.extend([("starts in", 0, dim), (seconds, cell, ember)]);
        } else {
            for (key, what) in &view.hints {
                let gap = if pieces.is_empty() { 0 } else { cell * 3 };
                pieces.extend([(*key, gap, ember), (*what, cell, dim)]);
            }
        }
        let width = pieces.iter().map(|(piece, gap, _)| gap + MONO.width(piece, text)).sum();
        let mut x = self.place(width);
        for (piece, gap, color) in pieces {
            x = self.line(&MONO, piece, text, x + gap, foot, color);
        }
    }

    fn panel(&mut self, panel: &Panel) {
        let Sizes { name, text, cell, ref text_columns, ref list, .. } = self.size;
        let Colors { ground, bright, soft, dim, ember } = self.colors;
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
                self.line(&NAMES, system, name, left, y + name, bright);
                for (y, row) in (0..).map(|index| y + head + text + index * step).zip(rows) {
                    let end = starts.get(row + 1).copied().unwrap_or(characters.len());
                    let place = |column: usize| left + column as i32 * cell;
                    if row == at {
                        let x = place(cursor - starts[row]);
                        self.canvas.fill(x..x + cell, y - text * 9 / 10..y + text * 2 / 5, ember);
                    }
                    for (column, character) in characters[starts[row]..end].iter().enumerate() {
                        let under_cursor = starts[row] + column == cursor;
                        let color = if under_cursor { ground } else { bright };
                        let character = character.to_string();
                        MONO.draw(&mut self.canvas, &character, text, place(column), y, color);
                    }
                }
            }
            Panel::Confirm { question, typed } => {
                let y = place(4);
                self.line(&NAMES, question, name, left, y + name, bright);
                let y = y + head + text;
                let ask = "type YES and press enter to go on";
                self.line(&MONO, ask, text, left, y, soft);
                MONO.draw(&mut self.canvas, ">", text, left, y + step * 2, ember);
                self.line(&MONO, typed, text, left + cell * 2, y + step * 2, bright);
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
                self.line(&NAMES, heading, name, left, y + name, bright);
                for (index, (of, value)) in (0..).zip(&lines) {
                    let y = y + head + text + index * step;
                    self.line(&MONO, of, text, left, y, dim);
                    self.line(&MONO, value, text, left + indent as i32 * cell, y, bright);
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
    use super::{super::FULL, *};
    use crate::{
        Entry, Kind, Timeout,
        menu::{Key, Menu, Settings},
    };

    #[test]
    fn stands_still_without_an_animation() {
        let mut scene = Scene::new(640, 480, &Look { animation: false, ..Look::default() });
        let before = scene.canvas().pixels().to_vec();
        assert!(before.iter().any(|&pixel| pixel != before[0]), "there is a picture");
        assert_eq!(scene.burn(5000, FULL).height, 0);
        assert_eq!(scene.canvas().pixels(), before);
    }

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
        let settings = Settings {
            timeout: Timeout::Seconds(3),
            editor: true,
            firmware: true,
            preferred: None,
        };
        let plain = Look { sword: false, ..Look::default() };
        let sizes = [(320, 200), (640, 480), (1200, 1920), (3840, 2160)];
        for ((width, height), look) in
            sizes.into_iter().flat_map(|size| [(size, Look::default()), (size, plain)])
        {
            let mut scene = Scene::new(width, height, &look);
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
            let columns = scene.size.own_columns.clone();
            for line in scene.canvas.pixels().chunks(width as usize) {
                let own = &line[columns.start as usize..columns.end as usize];
                assert!(own.iter().all(|&pixel| pixel == look.background.0), "nothing is left");
            }
        }
        let mut scene = Scene::new(800, 600, &Look::default());
        scene.write(Some(&Menu::new(&[], 0, settings).view()));
    }
}
