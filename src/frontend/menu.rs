//! In-window menu bar, drawn with the UI overlay renderer.
//!
//! The bar is part of the OpenGL client area, so it can be fully dark-themed
//! and works the same on every platform. It owns its state machine (open
//! menus, hover, keyboard selection) and emits [`Command`] values; the app
//! applies them on the normal frame path.

use winit::keyboard::KeyCode;

use super::config::AspectMode;
use super::ui::{Color, DrawList, text_width};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    LoadDisc,
    ReloadDisc,
    EjectDisc,
    TogglePause,
    FrameStep,
    Reset,
    ToggleTurbo,
    Quit,
    Aspect(AspectMode),
    ToggleFullscreen,
    Screenshot,
    ToggleMute,
    VolumeUp,
    VolumeDown,
    Rebind,
    ResetSettings,
    Controls,
    About,
}

/// Snapshot of the options the menu mirrors in check marks and labels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub paused: bool,
    pub turbo: bool,
    pub muted: bool,
    pub fullscreen: bool,
    pub aspect: AspectMode,
    pub volume: f32,
    /// A disc is inserted and its path is known (eject/reload possible).
    pub has_disc: bool,
}

impl Default for State {
    fn default() -> State {
        State {
            paused: false,
            turbo: false,
            muted: false,
            fullscreen: false,
            aspect: AspectMode::Square,
            volume: 0.7,
            has_disc: false,
        }
    }
}

/// What the app should do after a key press went to the menu.
pub enum KeyOutcome {
    Ignored,
    Consumed,
    Command(Command),
}

#[derive(Clone, Copy)]
enum Label {
    Static(&'static str),
    Volume,
}

impl Label {
    fn text(&self, state: State) -> String {
        match self {
            Label::Static(text) => (*text).to_string(),
            Label::Volume => format!("Volume: {}%", (state.volume * 100.0).round() as i32),
        }
    }
}

#[derive(Clone, Copy)]
enum Mark {
    Check(Check),
    Radio(Check),
}

#[derive(Clone, Copy)]
enum Check {
    Paused,
    Turbo,
    Muted,
    Fullscreen,
    Aspect(AspectMode),
}

#[derive(Clone, Copy)]
enum Enable {
    Always,
    Paused,
    HasDisc,
    Never,
}

struct Item {
    label: Label,
    shortcut: &'static str,
    command: Option<Command>,
    mark: Option<Mark>,
    enabled: Enable,
}

enum Entry {
    Item(Item),
    Sub {
        label: &'static str,
        items: &'static [Entry],
    },
    Sep,
}

struct Top {
    title: &'static str,
    items: &'static [Entry],
}

const fn item(
    label: &'static str,
    shortcut: &'static str,
    command: Command,
    mark: Option<Mark>,
    enabled: Enable,
) -> Entry {
    Entry::Item(Item {
        label: Label::Static(label),
        shortcut,
        command: Some(command),
        mark,
        enabled,
    })
}

const fn sep() -> Entry {
    Entry::Sep
}

const ASPECT_ITEMS: &[Entry] = &[
    item(
        "Square Pixels",
        "",
        Command::Aspect(AspectMode::Square),
        Some(Mark::Radio(Check::Aspect(AspectMode::Square))),
        Enable::Always,
    ),
    item(
        "4:3 (CRT)",
        "",
        Command::Aspect(AspectMode::Aspect4x3),
        Some(Mark::Radio(Check::Aspect(AspectMode::Aspect4x3))),
        Enable::Always,
    ),
    item(
        "Integer Scale",
        "",
        Command::Aspect(AspectMode::Integer),
        Some(Mark::Radio(Check::Aspect(AspectMode::Integer))),
        Enable::Always,
    ),
];

const FILE_ITEMS: &[Entry] = &[
    item("Load Disc...", "F4", Command::LoadDisc, None, Enable::Always),
    item("Reload Disc", "", Command::ReloadDisc, None, Enable::HasDisc),
    item("Eject Disc", "", Command::EjectDisc, None, Enable::HasDisc),
    sep(),
    item("Exit", "Esc", Command::Quit, None, Enable::Always),
];

const EMULATION_ITEMS: &[Entry] = &[
    item(
        "Pause",
        "P",
        Command::TogglePause,
        Some(Mark::Check(Check::Paused)),
        Enable::Always,
    ),
    item("Frame Step", "F10", Command::FrameStep, None, Enable::Paused),
    item("Reset", "F5", Command::Reset, None, Enable::Always),
    sep(),
    item(
        "Fast Forward",
        "Tab",
        Command::ToggleTurbo,
        Some(Mark::Check(Check::Turbo)),
        Enable::Always,
    ),
];

const VIEW_ITEMS: &[Entry] = &[
    Entry::Sub {
        label: "Aspect Ratio",
        items: ASPECT_ITEMS,
    },
    item(
        "Fullscreen",
        "F11",
        Command::ToggleFullscreen,
        Some(Mark::Check(Check::Fullscreen)),
        Enable::Always,
    ),
    sep(),
    item(
        "Take Screenshot",
        "F12",
        Command::Screenshot,
        None,
        Enable::Always,
    ),
];

const AUDIO_ITEMS: &[Entry] = &[
    item(
        "Mute",
        "M",
        Command::ToggleMute,
        Some(Mark::Check(Check::Muted)),
        Enable::Always,
    ),
    sep(),
    item("Volume Up", "+", Command::VolumeUp, None, Enable::Always),
    item("Volume Down", "-", Command::VolumeDown, None, Enable::Always),
    sep(),
    Entry::Item(Item {
        label: Label::Volume,
        shortcut: "",
        command: None,
        mark: None,
        enabled: Enable::Never,
    }),
];

const SYSTEM_ITEMS: &[Entry] = &[
    item("Rebind Controls...", "F2", Command::Rebind, None, Enable::Always),
    sep(),
    item(
        "Reset Settings to Defaults",
        "",
        Command::ResetSettings,
        None,
        Enable::Always,
    ),
];

const HELP_ITEMS: &[Entry] = &[
    item("Controls...", "F1", Command::Controls, None, Enable::Always),
    item("About ps1_emu", "", Command::About, None, Enable::Always),
];

const MENUS: [Top; 6] = [
    Top {
        title: "File",
        items: FILE_ITEMS,
    },
    Top {
        title: "Emulation",
        items: EMULATION_ITEMS,
    },
    Top {
        title: "View",
        items: VIEW_ITEMS,
    },
    Top {
        title: "Audio",
        items: AUDIO_ITEMS,
    },
    Top {
        title: "System",
        items: SYSTEM_ITEMS,
    },
    Top {
        title: "Help",
        items: HELP_ITEMS,
    },
];

const BAR: Color = Color::rgb(30, 30, 30);
const HOVER: Color = Color::rgb(47, 47, 47);
const PANEL: Color = Color::rgb(37, 37, 37);
const TEXT: Color = Color::rgb(230, 230, 230);
const DIM: Color = Color::rgb(138, 138, 138);
const ACCENT: Color = Color::rgb(59, 130, 246);
const BORDER: Color = Color::rgb(58, 58, 58);
const SEPARATOR: Color = Color::rgb(62, 62, 62);
const DIVIDER: Color = Color::rgb(96, 96, 96);
const SHADOW: Color = Color::rgba(0, 0, 0, 0.35);

const CONTROLS_HELP: &str = "\
Escape        Quit\r
F1            This help\r
F2            Rebind controls\r
F3            Cycle aspect ratio\r
F4            Load disc image\r
F5            Reset console\r
F10           Step one frame (while paused)\r
F11           Toggle fullscreen\r
F12           Screenshot\r
Tab (hold)    Fast forward\r
P / Space     Pause\r
M             Mute\r
+ / -         Volume up / down\r
Alt           Open / close the menu\r
\r
Keyboard pad defaults:\r
Arrows        D-pad\r
Z X A S       Cross Circle Square Triangle\r
Enter         Start\r
Right Shift   Select\r
Q / W         L1 / R1\r
E / R         L2 / R2\r
\r
Gamepad:\r
Left stick    D-pad\r
A B X Y       Cross Circle Square Triangle\r
Bumpers       L1 / R1\r
Triggers      L2 / R2\r
Back / Start  Select / Start";

const ABOUT_TEXT: &str = "\
ps1_emu\r
\r
A PlayStation emulator written in Rust.\r
\r
CPU: MIPS R3000A interpreter\r
GPU: software rasterizer, OpenGL 3.3 display\r
Audio: SPU + cpal output\r
\r
BIOS: SCPH1001";

/// Win32 filter string; `wide()` appends the final terminator.
const DISC_FILTER: &str = "Disc images\0*.cue;*.bin;*.iso;*.img;*.cdz\0All files\0*.*\0";

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

struct RowGeom {
    index: usize,
    rect: Rect,
}

struct DropGeom {
    level: usize,
    rect: Rect,
    items: &'static [Entry],
    rows: Vec<RowGeom>,
}

struct Geom {
    bar: Rect,
    tops: Vec<Rect>,
    drops: Vec<DropGeom>,
}

pub struct Menu {
    state: State,
    bar_visible: bool,
    open: Option<usize>,
    hover_sub: Option<usize>,
    sub_focused: bool,
    selected: usize,
    selected_sub: usize,
    cursor: (f32, f32),
    view: (f32, f32),
    scale: f32,
    hwnd: isize,
}

impl Menu {
    pub fn new() -> Menu {
        Menu {
            state: State::default(),
            bar_visible: true,
            open: None,
            hover_sub: None,
            sub_focused: false,
            selected: 0,
            selected_sub: 0,
            cursor: (-1.0, -1.0),
            view: (640.0, 480.0),
            scale: 1.0,
            hwnd: 0,
        }
    }

    pub fn update_state(&mut self, state: State) {
        self.state = state;
    }

    pub fn bar_visible(&self) -> bool {
        self.bar_visible
    }

    pub fn set_bar_visible(&mut self, visible: bool) {
        self.bar_visible = visible;
        if !visible {
            self.close();
        }
    }

    pub fn update_view(&mut self, width: f32, height: f32, scale: f32) {
        self.view = (width, height);
        if scale.is_finite() && scale > 0.0 {
            self.scale = scale;
        }
    }

    /// Height of the bar in physical pixels.
    pub fn bar_height(&self) -> f32 {
        self.text_height() + 8.0 * self.scale
    }

    fn glyph_scale(&self) -> f32 {
        (self.scale * 2.0).round().clamp(1.0, 4.0)
    }

    fn text_height(&self) -> f32 {
        8.0 * self.glyph_scale()
    }

    fn pad_x(&self) -> f32 {
        6.0 * self.scale
    }

    fn check_column(&self) -> f32 {
        10.0 * self.glyph_scale()
    }

    fn row_height(&self) -> f32 {
        self.text_height() + 6.0 * self.scale
    }

    fn separator_height(&self) -> f32 {
        5.0 * self.scale
    }

    fn item_enabled(&self, item: &Item) -> bool {
        match item.enabled {
            Enable::Always => true,
            Enable::Paused => self.state.paused,
            Enable::HasDisc => self.state.has_disc,
            Enable::Never => false,
        }
    }

    fn mark_checked(&self, mark: Mark) -> bool {
        let check = match mark {
            Mark::Check(check) | Mark::Radio(check) => check,
        };

        match check {
            Check::Paused => self.state.paused,
            Check::Turbo => self.state.turbo,
            Check::Muted => self.state.muted,
            Check::Fullscreen => self.state.fullscreen,
            Check::Aspect(aspect) => self.state.aspect == aspect,
        }
    }

    fn selectable(&self, items: &[Entry], index: usize) -> bool {
        match items.get(index) {
            Some(Entry::Sep) | None => false,
            Some(Entry::Item(item)) => self.item_enabled(item),
            Some(Entry::Sub { .. }) => true,
        }
    }

    fn first_selectable(&self, items: &[Entry]) -> usize {
        (0..items.len())
            .find(|&index| self.selectable(items, index))
            .unwrap_or(0)
    }

    fn sub_items(&self) -> Option<&'static [Entry]> {
        let items = MENUS.get(self.open?)?.items;
        match items.get(self.hover_sub?) {
            Some(Entry::Sub { items, .. }) => Some(items),
            _ => None,
        }
    }

    fn menu_width(&self, items: &[Entry]) -> f32 {
        let glyph = self.glyph_scale();
        let pad = self.pad_x();
        let mut width = 0.0f32;

        for entry in items {
            let row = match entry {
                Entry::Item(item) => {
                    let label = item.label.text(self.state);
                    let mut width = self.check_column() + text_width(&label, glyph) + pad * 2.0;
                    let shortcut = text_width(item.shortcut, glyph);
                    if shortcut > 0.0 {
                        width += shortcut + pad * 2.0;
                    }
                    width
                }
                Entry::Sub { label, .. } => {
                    self.check_column() + text_width(label, glyph) + pad * 2.0 + glyph * 8.0
                }
                Entry::Sep => 0.0,
            };

            width = width.max(row);
        }

        width.max(glyph * 44.0)
    }

    fn dropdown(
        &self,
        items: &'static [Entry],
        level: usize,
        x: f32,
        y: f32,
        width: f32,
    ) -> DropGeom {
        let mut rows = Vec::with_capacity(items.len());
        let mut height = 0.0f32;

        for (index, entry) in items.iter().enumerate() {
            let row_height = match entry {
                Entry::Sep => self.separator_height(),
                _ => self.row_height(),
            };
            rows.push(RowGeom {
                index,
                rect: Rect {
                    x,
                    y: y + height,
                    w: width,
                    h: row_height,
                },
            });
            height += row_height;
        }

        DropGeom {
            level,
            rect: Rect { x, y, w: width, h: height },
            items,
            rows,
        }
    }

    fn compute(&self) -> Geom {
        let (view_w, view_h) = self.view;
        let glyph = self.glyph_scale();
        let bar_height = self.bar_height();
        let pad = self.pad_x();

        let sep_gap = (self.scale * 10.0).round().max(6.0);
        let mut tops = Vec::with_capacity(MENUS.len());
        let mut x = 0.0f32;
        for (index, top) in MENUS.iter().enumerate() {
            if index > 0 {
                x += sep_gap;
            }
            let width = text_width(top.title, glyph) + pad * 2.0;
            tops.push(Rect {
                x,
                y: 0.0,
                w: width,
                h: bar_height,
            });
            x += width;
        }

        let bar = Rect {
            x: 0.0,
            y: 0.0,
            w: view_w,
            h: bar_height,
        };

        let mut drops = Vec::with_capacity(2);
        let Some(open) = self.open.and_then(|index| MENUS.get(index)) else {
            return Geom { bar, tops, drops };
        };

        let width = self.menu_width(open.items);
        let mut x = tops[self.open.unwrap_or(0)].x;
        if x + width > view_w - 1.0 {
            x = (view_w - width - 1.0).max(0.0);
        }

        let mut primary = self.dropdown(open.items, 0, x, bar_height, width);
        self.clamp_vertically(&mut primary.rect, &mut primary.rows, view_h);
        drops.push(primary);

        if let Some(sub_index) = self.hover_sub {
            if let Some(Entry::Sub { items, .. }) = open.items.get(sub_index) {
                let sub_width = self.menu_width(items);
                let parent = drops[0].rows[sub_index].rect;

                let mut x = parent.x + width;
                if x + sub_width > view_w - 1.0 {
                    x = (parent.x - sub_width).max(0.0);
                }

                let mut sub = self.dropdown(items, 1, x, parent.y, sub_width);
                self.clamp_vertically(&mut sub.rect, &mut sub.rows, view_h);
                drops.push(sub);
            }
        }

        Geom { bar, tops, drops }
    }

    fn clamp_vertically(&self, rect: &mut Rect, rows: &mut [RowGeom], view_h: f32) {
        let overflow = rect.y + rect.h - (view_h - 1.0);
        if overflow > 0.0 {
            let shift = overflow.min(rect.y).max(0.0);
            rect.y -= shift;
            for row in rows {
                row.rect.y -= shift;
            }
        }
    }

    pub fn cursor_moved(&mut self, x: f32, y: f32) {
        self.cursor = (x, y);
        if !self.bar_visible {
            return;
        }

        let geom = self.compute();

        if let Some(index) = geom.tops.iter().position(|rect| rect.contains(x, y)) {
            if self.open.is_some() && self.open != Some(index) {
                self.open_menu(index);
            }
            return;
        }

        let Some(_) = self.open else {
            return;
        };

        if let Some((drop, row)) = Self::hit_drop_row(&geom, x, y) {
            if drop.level == 1 {
                self.selected_sub = row.index;
                return;
            }

            self.selected = row.index;
            self.sub_focused = false;
            self.hover_sub = match drop.items.get(row.index) {
                Some(Entry::Sub { .. }) => Some(row.index),
                _ => None,
            };
            return;
        }

        self.hover_sub = None;
        self.sub_focused = false;
    }

    /// Left click; returns a command when a menu item was activated.
    pub fn click(&mut self) -> Option<Command> {
        if !self.bar_visible {
            return None;
        }

        let (x, y) = self.cursor;
        let geom = self.compute();

        if let Some(index) = geom.tops.iter().position(|rect| rect.contains(x, y)) {
            if self.open == Some(index) {
                self.close();
            } else {
                self.open_menu(index);
            }
            return None;
        }

        if let Some((drop, row)) = Self::hit_drop_row(&geom, x, y) {
            return match drop.items.get(row.index) {
                Some(Entry::Item(item)) if self.item_enabled(item) => {
                    let command = item.command;
                    self.close();
                    command
                }
                Some(Entry::Sub { .. }) if drop.level == 0 => {
                    self.selected = row.index;
                    self.hover_sub = Some(row.index);
                    self.sub_focused = true;
                    self.selected_sub = self
                        .sub_items()
                        .map(|items| self.first_selectable(items))
                        .unwrap_or(0);
                    None
                }
                _ => None,
            };
        }

        self.close();
        None
    }

    pub fn key_event(&mut self, code: KeyCode, pressed: bool) -> KeyOutcome {
        if !pressed {
            return KeyOutcome::Ignored;
        }

        if matches!(code, KeyCode::AltLeft | KeyCode::AltRight) {
            if !self.bar_visible {
                self.bar_visible = true;
                self.open_menu(0);
            } else if self.open.is_some() {
                self.close();
            } else {
                self.open_menu(0);
            }
            return KeyOutcome::Consumed;
        }

        if self.open.is_none() {
            return KeyOutcome::Ignored;
        }

        match code {
            KeyCode::Escape => {
                self.close();
                KeyOutcome::Consumed
            }
            KeyCode::ArrowLeft => {
                if self.sub_focused {
                    self.hover_sub = None;
                    self.sub_focused = false;
                } else {
                    self.cycle_top(-1);
                }
                KeyOutcome::Consumed
            }
            KeyCode::ArrowRight => {
                if self.sub_focused {
                    // Already inside the submenu.
                } else if matches!(self.selected_entry(), Some(Entry::Sub { .. })) {
                    self.open_selected_sub();
                } else {
                    self.cycle_top(1);
                }
                KeyOutcome::Consumed
            }
            KeyCode::ArrowDown => {
                self.move_selection(1);
                KeyOutcome::Consumed
            }
            KeyCode::ArrowUp => {
                self.move_selection(-1);
                KeyOutcome::Consumed
            }
            KeyCode::Enter | KeyCode::NumpadEnter => match self.activate_selected() {
                Some(command) => KeyOutcome::Command(command),
                None => KeyOutcome::Consumed,
            },
            _ => KeyOutcome::Consumed,
        }
    }

    pub fn draw(&self, list: &mut DrawList) {
        if !self.bar_visible {
            return;
        }

        let geom = self.compute();
        let glyph = self.glyph_scale();
        let text_height = self.text_height();
        let pad = self.pad_x();
        let line = self.scale.max(1.0);

        list.rect(geom.bar.x, geom.bar.y, geom.bar.w, geom.bar.h, BAR);
        list.rect(0.0, geom.bar.h - line, geom.bar.w, line, BORDER);

        let divider_w = (line * 2.0).max(1.0);
        for pair in geom.tops.windows(2) {
            let x = ((pair[0].x + pair[0].w + pair[1].x) * 0.5) - divider_w * 0.5;
            list.rect(
                x.round(),
                geom.bar.h * 0.16,
                divider_w,
                geom.bar.h * 0.68,
                DIVIDER,
            );
        }

        for (index, top) in MENUS.iter().enumerate() {
            let rect = geom.tops[index];
            let hot = self.open == Some(index)
                || (self.open.is_none() && rect.contains(self.cursor.0, self.cursor.1));
            if hot {
                list.rect(rect.x, rect.y, rect.w, rect.h, HOVER);
            }

            let width = text_width(top.title, glyph);
            list.text(
                rect.x + (rect.w - width) * 0.5,
                rect.y + (rect.h - text_height) * 0.5,
                glyph,
                TEXT,
                top.title,
            );
        }

        for drop in &geom.drops {
            let shadow = self.scale.max(1.0) * 2.0;
            list.rect(
                drop.rect.x + shadow,
                drop.rect.y + shadow,
                drop.rect.w,
                drop.rect.h,
                SHADOW,
            );
            list.rect(drop.rect.x, drop.rect.y, drop.rect.w, drop.rect.h, PANEL);

            list.rect(drop.rect.x, drop.rect.y, drop.rect.w, line, BORDER);
            list.rect(
                drop.rect.x,
                drop.rect.y + drop.rect.h - line,
                drop.rect.w,
                line,
                BORDER,
            );
            list.rect(drop.rect.x, drop.rect.y, line, drop.rect.h, BORDER);
            list.rect(
                drop.rect.x + drop.rect.w - line,
                drop.rect.y,
                line,
                drop.rect.h,
                BORDER,
            );

            for row in &drop.rows {
                let entry = &drop.items[row.index];
                self.draw_row(list, drop, row, entry, glyph, text_height, pad);
            }
        }
    }

    fn draw_row(
        &self,
        list: &mut DrawList,
        drop: &DropGeom,
        row: &RowGeom,
        entry: &Entry,
        glyph: f32,
        text_height: f32,
        pad: f32,
    ) {
        let rect = row.rect;
        let text_y = rect.y + (rect.h - text_height) * 0.5;

        match entry {
            Entry::Sep => {
                let y = rect.y + rect.h * 0.5;
                list.rect(
                    rect.x + pad,
                    y,
                    rect.w - pad * 2.0,
                    self.scale.max(1.0),
                    SEPARATOR,
                );
            }
            Entry::Item(item) => {
                let enabled = self.item_enabled(item);
                if enabled && self.row_hovered(drop, row) {
                    list.rect(rect.x + 1.0, rect.y, rect.w - 2.0, rect.h, HOVER);
                }

                let left = rect.x + pad;
                if let Some(mark) = item.mark {
                    if self.mark_checked(mark) {
                        let size = glyph * 3.0;
                        list.rect(
                            left + (self.check_column() - size) * 0.5,
                            rect.y + (rect.h - size) * 0.5,
                            size,
                            size,
                            ACCENT,
                        );
                    }
                }

                let label = item.label.text(self.state);
                let color = if enabled { TEXT } else { DIM };
                list.text(left + self.check_column(), text_y, glyph, color, label);

                if !item.shortcut.is_empty() {
                    let width = text_width(item.shortcut, glyph);
                    list.text(
                        rect.x + rect.w - pad - width,
                        text_y,
                        glyph,
                        DIM,
                        item.shortcut,
                    );
                }
            }
            Entry::Sub { label, .. } => {
                if self.row_hovered(drop, row) {
                    list.rect(rect.x + 1.0, rect.y, rect.w - 2.0, rect.h, HOVER);
                }

                list.text(
                    rect.x + pad + self.check_column(),
                    text_y,
                    glyph,
                    TEXT,
                    *label,
                );

                let arrow = ">";
                let width = text_width(arrow, glyph);
                list.text(
                    rect.x + rect.w - pad - width,
                    text_y,
                    glyph,
                    DIM,
                    arrow,
                );
            }
        }
    }

    fn row_hovered(&self, drop: &DropGeom, row: &RowGeom) -> bool {
        if row.rect.contains(self.cursor.0, self.cursor.1) {
            return true;
        }

        let cursor_inside = drop.rect.contains(self.cursor.0, self.cursor.1);
        if cursor_inside {
            return false;
        }

        if drop.level == 0 {
            row.index == self.selected
        } else {
            row.index == self.selected_sub
        }
    }

    fn hit_drop_row<'a>(geom: &'a Geom, x: f32, y: f32) -> Option<(&'a DropGeom, &'a RowGeom)> {
        for drop in geom.drops.iter().rev() {
            if let Some(row) = drop.rows.iter().find(|row| row.rect.contains(x, y)) {
                return Some((drop, row));
            }
        }
        None
    }

    fn selected_entry(&self) -> Option<&'static Entry> {
        let items = MENUS.get(self.open?)?.items;
        let index = if self.sub_focused {
            self.selected_sub
        } else {
            self.selected
        };
        items.get(index)
    }

    fn open_menu(&mut self, index: usize) {
        if index >= MENUS.len() {
            return;
        }
        self.open = Some(index);
        self.hover_sub = None;
        self.sub_focused = false;
        self.selected = self.first_selectable(MENUS[index].items);
        self.selected_sub = 0;
    }

    fn open_selected_sub(&mut self) {
        self.hover_sub = Some(self.selected);
        self.sub_focused = true;
        self.selected_sub = self
            .sub_items()
            .map(|items| self.first_selectable(items))
            .unwrap_or(0);
    }

    fn cycle_top(&mut self, direction: i32) {
        let Some(open) = self.open else {
            return;
        };
        let count = MENUS.len() as i32;
        let next = (open as i32 + direction).rem_euclid(count) as usize;
        self.open_menu(next);
    }

    fn move_selection(&mut self, direction: i32) {
        let sub_focused = self.sub_focused;
        let (items, current) = if sub_focused {
            match self.sub_items() {
                Some(items) => (items, self.selected_sub),
                None => return,
            }
        } else {
            match self.open {
                Some(open) => (MENUS[open].items, self.selected),
                None => return,
            }
        };

        let count = items.len();
        if count == 0 {
            return;
        }

        let mut index = current as i32;
        for _ in 0..count {
            index = (index + direction).rem_euclid(count as i32);
            if self.selectable(items, index as usize) {
                if sub_focused {
                    self.selected_sub = index as usize;
                } else {
                    self.selected = index as usize;
                }
                return;
            }
        }
    }

    fn activate_selected(&mut self) -> Option<Command> {
        if self.sub_focused {
            let items = self.sub_items()?;
            match items.get(self.selected_sub) {
                Some(Entry::Item(item)) if self.item_enabled(item) => {
                    let command = item.command;
                    self.close();
                    command
                }
                _ => None,
            }
        } else {
            let items = MENUS.get(self.open?)?.items;
            match items.get(self.selected) {
                Some(Entry::Sub { .. }) => {
                    self.open_selected_sub();
                    None
                }
                Some(Entry::Item(item)) if self.item_enabled(item) => {
                    let command = item.command;
                    self.close();
                    command
                }
                _ => None,
            }
        }
    }

    fn close(&mut self) {
        self.open = None;
        self.hover_sub = None;
        self.sub_focused = false;
    }

    /// Picks up the window handle for the native file/message dialogs.
    pub fn attach(&mut self, window: &winit::window::Window) {
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};

            if let Ok(handle) = window.window_handle() {
                if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                    self.hwnd = win32.hwnd.get();
                }
            }
        }
        #[cfg(not(windows))]
        let _ = window;
    }

    pub fn show_controls(&self) {
        self.message("Controls", CONTROLS_HELP);
    }

    pub fn show_about(&self) {
        self.message("About ps1_emu", ABOUT_TEXT);
    }

    /// Shows a modal information box (also used for load errors).
    pub fn message(&self, title: &str, text: &str) {
        #[cfg(windows)]
        unsafe {
            const MB_OK: u32 = 0x0000;
            const MB_ICONINFORMATION: u32 = 0x0040;
            let title = wide(title);
            let text = wide(text);
            sys::MessageBoxW(
                self.hwnd,
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
        #[cfg(not(windows))]
        let _ = (title, text);
    }

    /// Native "open file" dialog for disc images. Blocking, like any modal
    /// dialog.
    pub fn open_disc_dialog(
        &self,
        initial_dir: Option<&std::path::Path>,
    ) -> Option<std::path::PathBuf> {
        #[cfg(windows)]
        {
            if self.hwnd == 0 {
                return None;
            }

            const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
            const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
            const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
            const OFN_EXPLORER: u32 = 0x0008_0000;

            let filter = wide(DISC_FILTER);
            let title = wide("Load disc image");
            let initial_dir = initial_dir.and_then(|dir| dir.to_str()).map(wide);

            let mut file = [0u16; 1024];
            let mut ofn: sys::OpenFileNameW = unsafe { std::mem::zeroed() };
            ofn.l_struct_size = std::mem::size_of::<sys::OpenFileNameW>() as u32;
            ofn.hwnd_owner = self.hwnd;
            ofn.lpstr_filter = filter.as_ptr();
            ofn.n_filter_index = 1;
            ofn.lpstr_file = file.as_mut_ptr();
            ofn.n_max_file = file.len() as u32;
            ofn.lpstr_initial_dir = initial_dir
                .as_ref()
                .map_or(std::ptr::null(), |dir| dir.as_ptr());
            ofn.lpstr_title = title.as_ptr();
            ofn.flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;

            let ok = unsafe { sys::GetOpenFileNameW(&mut ofn) } != 0;
            if !ok {
                return None;
            }

            let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
            return Some(std::path::PathBuf::from(String::from_utf16_lossy(
                &file[..len],
            )));
        }
        #[cfg(not(windows))]
        {
            let _ = initial_dir;
            None
        }
    }
}

#[cfg(windows)]
mod sys {
    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }

    #[repr(C)]
    pub struct OpenFileNameW {
        pub l_struct_size: u32,
        pub hwnd_owner: isize,
        pub h_instance: isize,
        pub lpstr_filter: *const u16,
        pub lpstr_custom_filter: *mut u16,
        pub n_max_cust_filter: u32,
        pub n_filter_index: u32,
        pub lpstr_file: *mut u16,
        pub n_max_file: u32,
        pub lpstr_file_title: *mut u16,
        pub n_max_file_title: u32,
        pub lpstr_initial_dir: *const u16,
        pub lpstr_title: *const u16,
        pub flags: u32,
        pub n_file_offset: u16,
        pub n_file_extension: u16,
        pub lpstr_def_ext: *const u16,
        pub l_cust_data: isize,
        pub lpfn_hook: *mut std::ffi::c_void,
        pub lp_template_name: *const u16,
        pub pv_reserved: *mut std::ffi::c_void,
        pub dw_reserved: u32,
        pub flags_ex: u32,
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        pub fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
