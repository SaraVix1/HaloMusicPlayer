//! Shared page building blocks: virtualised list / grid (the
//! `@tanstack/react-virtual` + `VirtualGrid` replacements), per-route scroll
//! memory, and the common page header / empty-state widgets.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use iced::widget::{column, container, responsive, row, scrollable, space, text, Column};
use iced::{Element, Length, Padding, Task};

use crate::app::Message;
use crate::theme::{self, t};
use crate::ui;

/// Scroll offsets per scroll key (survives page switches for the session).
///
/// The scrollables record their exact offset here themselves, on every
/// scroll event, without a message (a message rebuilds the whole UI): see
/// [`on_scroll`] and [`crate::widgets::scroll_gate`]. Lists only send
/// `Msg::Scrolled` when the rows they draw change.
#[derive(Default)]
pub struct ScrollMemory {
    /// Shared with the `on_scroll` closures.
    live: Arc<Live>,
}

/// key → (offset, viewport height).
type Live = Mutex<HashMap<String, (f32, Option<f32>)>>;

impl ScrollMemory {
    pub fn offset(&self, key: &str) -> f32 {
        self.live.lock().ok().and_then(|m| m.get(key).map(|e| e.0)).unwrap_or(0.0)
    }

    pub fn set(&mut self, key: String, offset: f32, viewport: f32) {
        record(&self.live, key, offset, viewport);
    }

    pub fn viewport(&self, key: &str) -> Option<f32> {
        self.live.lock().ok().and_then(|m| m.get(key).and_then(|e| e.1))
    }

    /// Restore the remembered offset of `key` (or reset to the top).
    pub fn restore<T>(&self, key: &str) -> Task<T> {
        iced::widget::operation::scroll_to(
            iced::widget::Id::from(key.to_string()),
            scrollable::AbsoluteOffset {
                x: None,
                y: Some(self.offset(key)),
            },
        )
    }
}

fn record(live: &Live, key: String, offset: f32, viewport: f32) {
    if let Ok(mut m) = live.lock() {
        m.insert(key, (offset, Some(viewport)));
    }
}

/// `on_scroll` for the scrollable `key`: records the offset in `memory`
/// and returns `Msg::Scrolled`, which a [`crate::widgets::scroll_gate`]
/// lets through only when it matters.
pub fn on_scroll(key: String, memory: &ScrollMemory) -> impl Fn(scrollable::Viewport) -> Message {
    let live = memory.live.clone();
    move |vp| {
        let (offset, viewport) = (vp.absolute_offset().y, vp.bounds().height);
        record(&live, key.clone(), offset, viewport);
        Message::Page(super::Msg::Scrolled(key.clone(), offset, viewport))
    }
}

/// Should the gate of scrollable `key` let `m` through? Every other
/// message does; this list's own `Scrolled` only when `changes(offset,
/// viewport)` says the drawn rows would change.
fn keep_scroll(m: &Message, key: &str, changes: impl Fn(f32, f32) -> bool) -> bool {
    match m {
        Message::Page(super::Msg::Scrolled(k, offset, viewport)) if k == key => changes(*offset, *viewport),
        _ => true,
    }
}

/// Index window to draw for a uniform-height list.
///
/// The first visible row is snapped down to a multiple of `block`, and the
/// window covers that block, the rows that fit in the viewport after it,
/// and `overscan` rows on each side. So it changes only when the first
/// visible row moves into another block (or the viewport resizes), and the
/// gate in [`vlist`] / [`vgrid`] rebuilds the view only then. (A wheel step
/// is about one row, so without blocks every step would rebuild.)
pub fn window(count: usize, row_h: f32, offset: f32, viewport: f32, overscan: usize, block: usize) -> (usize, usize) {
    if count == 0 || row_h <= 0.0 {
        return (0, 0);
    }
    let block = block.max(1);
    let top = (offset.max(0.0) / row_h).floor() as usize;
    let base = top / block * block;
    // Rows that fit, + 1 for the one cut at the bottom.
    let fit = (viewport.max(0.0) / row_h).ceil() as usize + 1;
    let first = base.saturating_sub(overscan).min(count);
    let last = (base + block + fit + overscan).min(count);
    (first, last.max(first))
}

/// Virtualised vertical list of `count` rows, each `row_h` tall. `row` builds
/// the element for an index. `key` identifies the scrollable for scroll
/// memory. The view is rebuilt only when the row window changes.
pub fn vlist<'a>(
    key: String,
    memory: &'a ScrollMemory,
    count: usize,
    row_h: f32,
    padding_bottom: f32,
    row: impl Fn(usize) -> Element<'a, Message> + 'a,
) -> Element<'a, Message> {
    const OVERSCAN: usize = 10;
    const BLOCK: usize = 8;
    responsive(move |size| {
        let viewport = memory.viewport(&key).unwrap_or(size.height);
        let drawn = window(count, row_h, memory.offset(&key), viewport, OVERSCAN, BLOCK);
        let (first, last) = drawn;
        let mut col = Column::new().width(Length::Fill);
        col = col.push(space().height(first as f32 * row_h));
        for i in first..last {
            col = col.push(container(row(i)).height(row_h).width(Length::Fill));
        }
        col = col.push(space().height((count - last) as f32 * row_h + padding_bottom));
        let list = scrollable(col)
            .id(iced::widget::Id::from(key.clone()))
            .on_scroll(on_scroll(key.clone(), memory))
            .direction(theme::vscroll())
            .style(theme::scroll)
            .width(Length::Fill)
            .height(Length::Fill);
        let gate_key = key.clone();
        crate::widgets::scroll_gate(list, move |m| {
            keep_scroll(m, &gate_key, |o, v| v != viewport || window(count, row_h, o, v, OVERSCAN, BLOCK) != drawn)
        })
        .into()
    })
    .into()
}

/// Grid layout parameters (`VirtualGrid` props).
#[derive(Clone, Copy)]
pub struct GridSpec {
    pub min_item_width: f32,
    pub row_height: f32,
    pub gap: f32,
    pub px: f32,
    pub padding_top: f32,
    pub padding_bottom: f32,
}

/// Virtualised responsive grid: `cols = floor((w + gap) / (min + gap))`,
/// equal-width columns, uniform row height, overscan 3 rows.
pub fn vgrid<'a>(
    key: String,
    memory: &'a ScrollMemory,
    count: usize,
    spec: GridSpec,
    item: impl Fn(usize, f32) -> Element<'a, Message> + 'a,
) -> Element<'a, Message> {
    const OVERSCAN: usize = 3;
    const BLOCK: usize = 4;
    responsive(move |size| {
        // 5px scrollbar lives outside the content area.
        let w = size.width - spec.px * 2.0;
        let cols = (((w + spec.gap) / (spec.min_item_width + spec.gap)).floor() as usize).max(1);
        let rows = count.div_ceil(cols);
        let cell_w = ((w - spec.gap * (cols as f32 - 1.0)) / cols as f32).max(0.0);
        let stride = spec.row_height + spec.gap;
        let rows_at = move |offset: f32, viewport: f32| {
            window(rows, stride, (offset - spec.padding_top).max(0.0), viewport, OVERSCAN, BLOCK)
        };
        let viewport = memory.viewport(&key).unwrap_or(size.height);
        let drawn = rows_at(memory.offset(&key), viewport);
        let (first, last) = drawn;

        let mut col = Column::new().width(Length::Fill);
        col = col.push(space().height(spec.padding_top + first as f32 * stride));
        for r in first..last {
            let mut line = row![].spacing(spec.gap).height(spec.row_height);
            for c in 0..cols {
                let idx = r * cols + c;
                if idx < count {
                    line = line.push(
                        container(item(idx, cell_w))
                            .width(Length::FillPortion(1))
                            .height(Length::Fill),
                    );
                } else {
                    line = line.push(space().width(Length::FillPortion(1)));
                }
            }
            col = col.push(container(line).padding(Padding::from([0.0, spec.px])));
            if r + 1 < rows {
                col = col.push(space().height(spec.gap));
            }
        }
        let rest = rows.saturating_sub(last) as f32 * stride;
        col = col.push(space().height(rest + spec.padding_bottom));

        let grid = scrollable(col)
            .id(iced::widget::Id::from(key.clone()))
            .on_scroll(on_scroll(key.clone(), memory))
            .direction(theme::vscroll())
            .style(theme::scroll)
            .width(Length::Fill)
            .height(Length::Fill);
        let gate_key = key.clone();
        crate::widgets::scroll_gate(grid, move |m| {
            keep_scroll(m, &gate_key, |o, v| v != viewport || rows_at(o, v) != drawn)
        })
        .into()
    })
    .into()
}

/// Plain (non-virtualised) scrollable page body with scroll memory. Its
/// content doesn't depend on the offset, so scrolling never rebuilds the
/// view: the offset is only recorded.
pub fn scroll_page<'a>(
    key: String,
    memory: &ScrollMemory,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let page = scrollable(content)
        .id(iced::widget::Id::from(key.clone()))
        .on_scroll(on_scroll(key.clone(), memory))
        .direction(theme::vscroll())
        .style(theme::scroll)
        .width(Length::Fill)
        .height(Length::Fill);
    crate::widgets::scroll_gate(page, move |m| keep_scroll(m, &key, |_, _| false)).into()
}

/// `text-sm text-muted-foreground` paragraph (loading / empty states).
pub fn note<'a>(s: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    ui::muted(s, theme::BODY).into()
}

pub fn error_text<'a>(e: &'a str) -> Element<'a, Message> {
    text(e).size(theme::BODY).color(t().destructive).into()
}

/// Page header row: h1 on the left, `right` content on the right
/// (`flex items-baseline justify-between`).
pub fn header<'a>(title: &'a str, right: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    row![ui::h1(title), ui::fill(), right.into()]
        .align_y(iced::Alignment::Center)
        .spacing(16)
        .into()
}

/// "N item(s)" count label (`text-sm text-muted-foreground tabular-nums`).
pub fn count<'a>(n: usize, one: &str, many: &str) -> Element<'a, Message> {
    ui::muted(crate::format::plural(n as i64, one, many), theme::BODY).into()
}

/// A vertical stack with standard page padding (`p-6`).
pub fn padded<'a>(content: Column<'a, Message>) -> Element<'a, Message> {
    container(content)
        .padding(24)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

#[allow(dead_code)]
pub fn spacer<'a>(h: f32) -> Element<'a, Message> {
    column![].height(h).into()
}


/// Shared empty state: icon, short title, one-line hint, optional button.
pub fn empty_state<'a>(
    icon: crate::icons::Icon,
    title: &'a str,
    hint: &'a str,
    action: Option<(&'a str, Message)>,
) -> Element<'a, Message> {
    let k = crate::theme::t();
    let mut col = column![
        crate::icons::icon(icon, 36.0).color(crate::theme::a(k.muted_fg, 0.7)),
        text(title).size(theme::TITLE).font(theme::SEMIBOLD),
        ui::muted(hint, theme::BODY),
    ]
    .spacing(10)
    .align_x(iced::Alignment::Center);
    if let Some((label, msg)) = action {
        col = col.push(
            iced::widget::button(text(label).size(theme::BODY))
                .padding(iced::Padding::from([8.0, 16.0]))
                .style(theme::btn_primary)
                .on_press(msg),
        );
    }
    container(col)
        .width(Length::Fill)
        .padding(iced::Padding::from([48.0, 16.0]))
        .align_x(iced::Alignment::Center)
        .into()
}

/// The library has no songs at all.
pub fn library_empty<'a>() -> Element<'a, Message> {
    empty_state(
        crate::icons::Icon::FolderOpen,
        "No songs yet",
        "Drop a music folder here, or add one.",
        Some((
            "Add music folder",
            Message::Navigate(crate::route::Route::Settings(Some(crate::route::SettingsTab::Library))),
        )),
    )
}

/// Empty library → `library_empty()`; otherwise `text` as a short note
/// (a tab with nothing in it, e.g. no composer tags).
pub fn empty_or_note<'a>(app: &crate::app::Halo, text: &'a str) -> Element<'a, Message> {
    if app.pages.library_count == Some(0) {
        library_empty()
    } else {
        note(text)
    }
}

#[cfg(test)]
mod tests {
    use super::{keep_scroll, window, ScrollMemory};
    use crate::app::Message;

    #[test]
    fn window_bounds() {
        assert_eq!(window(0, 44.0, 0.0, 500.0, 10, 8), (0, 0));
        // Block 1: one row window per first visible row.
        assert_eq!(window(100, 44.0, 0.0, 440.0, 10, 1), (0, 22));
        assert_eq!(window(100, 44.0, 4400.0, 440.0, 10, 1), (90, 100));
        assert_eq!(window(5, 44.0, 0.0, 1000.0, 10, 8), (0, 5));
        // Block 8: the same window until the first visible row reaches row 8.
        assert_eq!(window(1000, 44.0, 0.0, 440.0, 10, 8), (0, 29));
        assert_eq!(window(1000, 44.0, 44.0 * 7.9, 440.0, 10, 8), (0, 29));
        assert_eq!(window(1000, 44.0, 44.0 * 8.0, 440.0, 10, 8), (0, 37));
        assert_eq!(window(1000, 44.0, 44.0 * 20.0, 440.0, 10, 8), (6, 45));
    }

    /// The visible rows are always inside the window, whatever the offset.
    #[test]
    fn window_covers_the_visible_rows() {
        let (count, row_h, viewport) = (5000, 56.0, 490.0);
        for step in 0..20000 {
            let offset = step as f32 * 7.3;
            let (first, last) = window(count, row_h, offset, viewport, 10, 8);
            let top = (offset / row_h).floor() as usize;
            let bottom = (((offset + viewport) / row_h).ceil() as usize).min(count);
            assert!(first <= top.min(count) && last >= bottom, "offset {offset}: {first}..{last} vs {top}..{bottom}");
        }
    }

    fn scrolled(key: &str, offset: f32, viewport: f32) -> Message {
        Message::Page(crate::pages::Msg::Scrolled(key.into(), offset, viewport))
    }

    /// A list of 56-px rows drawn at offset 0 in a 490-px viewport: 60-px
    /// wheel steps inside the first block keep the drawn window (no
    /// rebuild); reaching the next block, resizing, or another list's / any
    /// other message goes through.
    #[test]
    fn gate_keeps_only_window_changes() {
        let drawn = window(1000, 56.0, 0.0, 490.0, 10, 8);
        let changes = |o: f32, v: f32| v != 490.0 || window(1000, 56.0, o, v, 10, 8) != drawn;
        for step in 0..8 {
            assert!(!keep_scroll(&scrolled("songs", step as f32 * 56.0, 490.0), "songs", changes));
        }
        assert!(keep_scroll(&scrolled("songs", 8.0 * 56.0, 490.0), "songs", changes));
        assert!(keep_scroll(&scrolled("songs", 0.0, 500.0), "songs", changes));
        assert!(keep_scroll(&scrolled("albums", 0.0, 490.0), "songs", changes));
        assert!(keep_scroll(&Message::Noop, "songs", changes));
    }

    /// The exact offset is remembered even when the message is dropped.
    #[test]
    fn scroll_memory_keeps_offsets() {
        let mut mem = ScrollMemory::default();
        assert_eq!(mem.offset("k"), 0.0);
        assert_eq!(mem.viewport("k"), None);
        mem.set("k".into(), 123.5, 400.0);
        assert_eq!(mem.offset("k"), 123.5);
        assert_eq!(mem.viewport("k"), Some(400.0));
    }
}
