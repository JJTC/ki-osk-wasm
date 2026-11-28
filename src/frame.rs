//! What one frame of the keyboard shows: the strip's cells, the keys and a
//! long-press popup, at the engine's own rects, so that what is drawn and
//! what the engine hit-tests cannot drift apart. The Android keyboard's
//! scene, without its colours: a page draws the frame as HTML, styled by
//! its CSS.
//!
//! Everything is in the keyboard's units, which a page takes as CSS
//! pixels: density-independent already.

// Geometry: x/y/w/h, and counts and indices turned into coordinates.
#![allow(clippy::cast_precision_loss, clippy::many_single_char_names)]

use osk_core::layout::{Key, KeyAction, KeyOutput, LayoutDef};
use osk_engine::Engine;
use osk_engine::geometry::{
    EMOJI_STRIP_SLOTS, KeyboardLayoutCache, SUGGEST_HEIGHT, popup_geometry,
};
use serde::Serialize;

/// Suggestion slots across the strip, as the engine hit-tests them.
pub const STRIP_SLOTS: usize = 3;

/// A row of keys' height, in units, unless the page says otherwise.
pub const ROW: u32 = 54;

/// One frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Frame {
    /// Units across.
    pub width: f32,
    /// Units down.
    pub height: f32,
    /// The strip's height: the keys are below it.
    pub strip: f32,
    /// What the strip holds: `suggestions`, `popup` (a menu with no key
    /// under it, the layout picker's), `emoji` (the picker's recents) or
    /// `none`.
    pub strip_kind: &'static str,
    /// The strip's cells, left to right.
    pub cells: Vec<Cell>,
    /// The keys, row by row.
    pub keys: Vec<KeyBox>,
    /// A long-press popup over the keys.
    pub popup: Option<Popup>,
    /// A glide's trail, oldest point first.
    pub trail: Vec<(f32, f32)>,
}

/// A cell of the strip.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cell {
    /// Its left edge.
    pub x: f32,
    /// Its width.
    pub w: f32,
    /// What it shows.
    pub label: String,
}

/// A key, or an entry of a popup.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KeyBox {
    /// Its left edge.
    pub x: f32,
    /// Its top edge, below the strip.
    pub y: f32,
    /// Its width.
    pub w: f32,
    /// Its height.
    pub h: f32,
    /// What it shows.
    pub label: String,
    /// `pressed`, lit after a hit; `armed`, a latched Shift or dead key.
    pub state: Option<&'static str>,
    /// A key that acts (Shift, Backspace, Enter, the view switches) rather
    /// than types.
    pub special: bool,
}

/// A long-press popup.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Popup {
    /// Its left edge.
    pub x: f32,
    /// Its top edge.
    pub y: f32,
    /// Its width.
    pub w: f32,
    /// Its height.
    pub h: f32,
    /// Its entries.
    pub cells: Vec<KeyBox>,
}

/// The keys' rects at `units`: the engine's own, the strip above them.
#[must_use]
pub fn key_rects(engine: &Engine, units: (u32, u32)) -> KeyboardLayoutCache {
    let mut cache = KeyboardLayoutCache::empty();
    cache.rebuild_with_width(
        engine.layout(),
        engine.view(),
        units.0,
        units.1.saturating_sub(SUGGEST_HEIGHT),
    );
    cache
}

/// The label a key shows: its own, but the globe key (⌨) shows the code of
/// the layout it is on, or on the emoji picker of the one it goes back to.
#[must_use]
pub fn key_label(key: &Key, layout_id: &str, prev_layout_id: Option<&str>) -> String {
    let globe =
        key.label == "⌨" && matches!(key.action, Some(KeyAction::Globe | KeyAction::SwitchLayout));
    if globe {
        let id = if layout_id == "emoji" {
            prev_layout_id.unwrap_or("ABC")
        } else {
            layout_id
        };
        osk_engine::layout_code(id)
    } else {
        key.label.clone()
    }
}

/// What an entry of a popup shows.
fn output_label(o: &KeyOutput) -> String {
    match o {
        KeyOutput::Text { text } => text.clone(),
        KeyOutput::DeadKey { mark } => mark.to_string(),
        KeyOutput::Editing { action } => action.icon().to_string(),
        KeyOutput::Keycode { .. } | KeyOutput::None => String::new(),
    }
}

/// The frame the engine's state shows, `units` big, the key at `pressed`
/// lit, a glide's `trail` over the keys.
#[must_use]
pub fn build(
    engine: &Engine,
    units: (u32, u32),
    pressed: Option<(usize, usize)>,
    trail: &[(f32, f32)],
) -> Frame {
    let cache = key_rects(engine, units);
    let (strip_kind, cells) = strip(engine, units.0 as f32);
    Frame {
        width: units.0 as f32,
        height: units.1 as f32,
        strip: SUGGEST_HEIGHT as f32,
        strip_kind,
        cells,
        keys: keys(engine, &cache, pressed),
        popup: popup(engine, &cache, units),
        trail: trail.to_vec(),
    }
}

/// The strip: the layout picker's menu, the suggestions (or a composer's
/// candidates) or the emoji picker's recents.
fn strip(engine: &Engine, width: f32) -> (&'static str, Vec<Cell>) {
    let layout = engine.layout();
    let cells = |labels: &[String], columns: usize| -> Vec<Cell> {
        let w = width / columns.max(1) as f32;
        labels
            .iter()
            .take(columns)
            .enumerate()
            .map(|(i, label)| Cell {
                x: i as f32 * w,
                w,
                label: label.clone(),
            })
            .collect()
    };
    if let Some(entries) = engine.popup().filter(|_| engine.popup_anchor().is_none()) {
        let labels: Vec<String> = entries.iter().map(output_label).collect();
        ("popup", cells(&labels, labels.len()))
    } else if layout.prediction_enabled || engine.composer_strip() {
        ("suggestions", cells(engine.suggestions(), STRIP_SLOTS))
    } else if layout.id == "emoji" {
        let emoji = engine.emoji_strip_items();
        let n = emoji.len().min(EMOJI_STRIP_SLOTS);
        ("emoji", cells(&emoji[..n], n))
    } else {
        ("none", Vec::new())
    }
}

/// The keys at the engine's own rects, lit while pressed or armed.
fn keys(
    engine: &Engine,
    cache: &KeyboardLayoutCache,
    pressed: Option<(usize, usize)>,
) -> Vec<KeyBox> {
    let layout = engine.layout();
    let view = layout.view(engine.view());
    let armed = engine.armed_cells();
    let prev = engine.prev_layout_id();
    let mut out = Vec::new();
    for (row, col, r) in cache.rects() {
        let Some(key) = view
            .and_then(|v| v.rows.get(row))
            .and_then(|v| v.keys.get(col))
        else {
            continue;
        };
        // A spacer (the half keys either side of `a`) is a gap.
        if key.label.is_empty() && key.action.is_none() && matches!(key.output, KeyOutput::None) {
            continue;
        }
        let state = if pressed == Some((row, col)) {
            Some("pressed")
        } else if armed.contains(&(row, col)) {
            Some("armed")
        } else {
            None
        };
        out.push(KeyBox {
            x: r.x(),
            y: r.y() + SUGGEST_HEIGHT as f32,
            w: r.width(),
            h: r.height(),
            label: key_label(key, &layout.id, prev),
            state,
            special: key.action.is_some_and(|a| !matches!(a, KeyAction::Space)),
        });
    }
    out
}

/// A long-press popup over its key, at the engine's geometry.
fn popup(engine: &Engine, cache: &KeyboardLayoutCache, units: (u32, u32)) -> Option<Popup> {
    let (entries, (arow, acol)) = (engine.popup()?, engine.popup_anchor()?);
    let (_, _, ar) = cache.rects().find(|&(r, c, _)| r == arow && c == acol)?;
    let g = popup_geometry(
        (
            ar.x(),
            ar.y() + SUGGEST_HEIGHT as f32,
            ar.width(),
            ar.height(),
        ),
        entries.len(),
        units.0 as f32,
        units.1 as f32,
    )?;
    let cells = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let (x, y, w, h) = g.cell_rect(i);
            KeyBox {
                x,
                y,
                w,
                h,
                label: output_label(entry),
                state: None,
                special: false,
            }
        })
        .collect();
    Some(Popup {
        x: g.x,
        y: g.y,
        w: g.width(),
        h: g.height(),
        cells,
    })
}

/// How tall the keyboard is: the strip, and a row of keys `row` units tall
/// for each of the layout's rows (its tallest view's).
#[must_use]
pub fn height_units(layout: &LayoutDef, row: u32) -> u32 {
    let row = if row == 0 { ROW } else { row.clamp(32, 96) } as f32;
    let rows = layout
        .views
        .iter()
        .map(|v| v.rows.iter().map(|r| r.height_units).sum::<f32>())
        .fold(0.0_f32, f32::max)
        .max(1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let keys = (rows * row).round() as u32;
    SUGGEST_HEIGHT + keys
}
