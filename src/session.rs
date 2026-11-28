//! The keyboard session a page drives: the engine, and what its actions
//! mean in a browser ([`WebAction`]), which the page's JavaScript carries
//! out on the field it types into. The Android keyboard's session, for a
//! page: no window, no view, no system keyboard.

use std::sync::Arc;

use osk_core::gesture::{TouchEvent, TouchPhase};
use osk_core::layout::{KeyOutput, LayoutCatalog, LayoutDef, ViewId};
use osk_engine::geometry::SUGGEST_HEIGHT;
use osk_engine::{Action, Config, Engine, Event, FieldKind, Keymap, Prediction, Timer};
use serde::{Deserialize, Serialize};

use crate::frame::{self, Frame, ROW, STRIP_SLOTS};
use crate::host::WebHost;
use crate::tree::Tree;

/// The timers the page sets for the session, by number: the engine's, and
/// the press flash's.
const AUTOCORRECT_UNDO: u32 = 0;
const SWIPE_ALTERNATES: u32 = 1;
const REPEAT: u32 = 2;
const LONG_PRESS: u32 = 3;
const DEACTIVATE_HIDE: u32 = 4;
/// The pressed key's flash ends.
const FLASH: u32 = 5;
const SLOTS: usize = 6;

/// How long a key stays lit after it is hit.
const FLASH_MS: u64 = 100;

/// xkb's Shift and Control bits, in the engine's `Action::Modifiers`.
const MOD_SHIFT: u32 = 1;
const MOD_CTRL: u32 = 4;

/// What the page chose, as its JavaScript passes it.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)]
pub struct Settings {
    /// The layouts the globe key goes through, by id; those not here are
    /// left out.
    pub layouts: Vec<String>,
    /// The one to start on.
    pub layout: Option<String>,
    /// Languages typed besides each layout's own.
    pub languages: Vec<String>,
    /// Autocorrect on space and punctuation.
    pub autocorrect: bool,
    /// A sentence's first letter in capitals.
    pub auto_capitalize: bool,
    /// Glide typing.
    pub glide: bool,
    /// The caret moved by a finger slid along the space bar.
    pub caret_slide: bool,
    /// Words deleted by a finger slid left from Backspace.
    pub delete_slide: bool,
    /// What the page copies is kept: the strip offers a text just copied,
    /// and a long press on the emoji key opens the clipboard panel.
    pub clipboard_history: bool,
    /// The clipboard texts pinned, as the page kept them.
    pub pinned_clips: Vec<String>,
    /// The emoji the word being typed names, on the strip.
    pub emoji_on_strip: bool,
    /// The editing panel, by a long press on the emoji key.
    pub editing_panel: bool,
    /// A row of the digits atop the letters.
    pub number_row: bool,
    /// Each row split in two, a gap in its middle.
    pub split_keys: bool,
    /// Two quick spaces after a word: its sentence's full stop and a space.
    pub double_space_full_stop: bool,
    /// How long a key is held for its long press, in milliseconds; `None`
    /// for the engine's 400.
    pub long_press_ms: Option<u64>,
    /// The rows' height in units; 0 is [`ROW`].
    pub row_height: u32,
    /// Keep offensive words off the strip.
    pub filter_offensive: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            layouts: vec!["us".to_string()],
            layout: None,
            languages: Vec::new(),
            autocorrect: true,
            auto_capitalize: true,
            glide: true,
            caret_slide: true,
            delete_slide: true,
            clipboard_history: true,
            pinned_clips: Vec::new(),
            emoji_on_strip: true,
            editing_panel: true,
            number_row: false,
            split_keys: false,
            double_space_full_stop: true,
            long_press_ms: None,
            row_height: ROW,
            filter_offensive: false,
        }
    }
}

/// The field taking the focus, as the page reads it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Field {
    /// `text`, `email`, `url`, `number`, `tel`, `password`, `search`.
    pub kind: String,
    /// Nothing typed there is predicted or learned.
    pub sensitive: bool,
}

/// What the page does for the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum WebAction {
    /// Type `text` at the caret, over the composing text if there is one.
    Commit {
        /// What.
        text: String,
    },
    /// Delete `units` UTF-16 code units before the caret.
    Delete {
        /// How many.
        units: u32,
    },
    /// Show `text` as the text being composed, in place of the last.
    Preedit {
        /// What; empty ends the composing text.
        text: String,
    },
    /// Press `key` (a `KeyboardEvent.key` name: `Backspace`, `Enter`,
    /// `ArrowLeft`…) in the field.
    Key {
        /// Which.
        key: String,
        /// With Shift held: an arrow, Home or End stretches the selection.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        shift: bool,
    },
    /// An editing command: `selectAll`, `cut`, `copy`, `paste`, `undo`,
    /// `redo`.
    Edit {
        /// Which.
        command: String,
    },
    /// Call `timer(id)` in `ms` milliseconds, in place of timer `id` set
    /// before.
    SetTimer {
        /// Which.
        id: u32,
        /// When.
        ms: u64,
    },
    /// Timer `id` is not wanted any more.
    CancelTimer {
        /// Which.
        id: u32,
    },
    /// Show the keyboard.
    Show,
    /// Hide it.
    Hide,
    /// Its layout changed: its height may have.
    Relayout,
    /// Draw a new frame.
    Redraw,
    /// A key was hit: a page that can, vibrates.
    Feedback,
    /// Keep `id` as the layout to start on next time.
    SaveLayout {
        /// Which.
        id: String,
    },
    /// Keep these as the recent emoji, most recent first.
    SaveRecents {
        /// Which.
        emoji: Vec<String>,
    },
    /// Keep these as the clipboard texts pinned.
    SavePinnedClips {
        /// Which, the latest pinned first.
        clips: Vec<String>,
    },
}

/// The session.
pub struct Session {
    engine: Engine,
    /// The keyboard's size, in units.
    units: (u32, u32),
    /// The key lit after a hit.
    pressed: Option<(usize, usize)>,
    /// The glide in progress.
    trail: Vec<(f32, f32)>,
    /// What each timer the page holds stands for.
    timers: [Option<Timer>; SLOTS],
    /// The modifiers the engine holds down on its key path.
    mods: u32,
    /// What the layout's keys type ([`keymap_for`]).
    keymap: Keymap,
    /// The rows' height.
    row_height: u32,
    /// Something to draw changed.
    dirty: bool,
}

impl Session {
    /// A session on `settings.layout` (or the first of `settings.layouts`
    /// the packs have), its data from `tree`.
    ///
    /// # Errors
    /// When the packs hold no layout to start on.
    pub fn new(tree: Arc<Tree>, settings: &Settings, now: u64) -> Result<Self, String> {
        let mut catalog = LayoutCatalog::builtin().map_err(|e| e.to_string())?;
        for (id, json) in tree.layouts() {
            if let Err(e) = catalog.merge(json) {
                log::warn!("layout {id}: {e}");
            }
        }
        let mut enabled: Vec<String> = settings
            .layouts
            .iter()
            .filter(|id| catalog.get(id).is_some())
            .cloned()
            .collect();
        if enabled.is_empty() {
            // The first layout that types a language, when none chosen is.
            let first = catalog
                .iter()
                .map(|(id, _)| id)
                .find(|id| !matches!(*id, "emoji" | "numeric"))
                .ok_or("the packs hold no layout")?;
            enabled.push(first.to_string());
        }
        let start = settings
            .layout
            .as_ref()
            .filter(|id| enabled.contains(id))
            .unwrap_or(&enabled[0])
            .clone();
        let layout = catalog
            .get(&start)
            .cloned()
            .ok_or_else(|| format!("no layout {start}"))?;
        let config = Config {
            no_swipe: !settings.glide,
            no_caret_slide: !settings.caret_slide,
            no_delete_slide: !settings.delete_slide,
            clipboard_history: settings.clipboard_history,
            emoji_on_strip: settings.emoji_on_strip,
            editing_panel: settings.editing_panel,
            number_row: settings.number_row,
            split_keys: settings.split_keys,
            double_space_full_stop: settings.double_space_full_stop,
            long_press_ms: settings.long_press_ms,
            auto_capitalize: settings.auto_capitalize,
            autocorrect: settings.autocorrect,
            long_press_alternates: true,
            languages: settings.languages.clone(),
            filter_offensive: settings.filter_offensive,
            prediction: Prediction::Inline,
            ..Config::default()
        };
        let keymap = keymap_for(&layout);
        let mut engine = Engine::new(
            config,
            Box::new(WebHost::new(tree)),
            catalog,
            enabled,
            layout,
            Vec::new(),
            Some(keymap.clone()),
            true,
            now,
        );
        if !settings.pinned_clips.is_empty() {
            engine.handle(now, Event::PinnedClips(settings.pinned_clips.clone()));
            engine.take_actions();
        }
        let mut session = Self {
            engine,
            units: (0, 0),
            pressed: None,
            trail: Vec::new(),
            timers: [None; SLOTS],
            mods: 0,
            keymap,
            row_height: if settings.row_height == 0 {
                ROW
            } else {
                settings.row_height
            },
            dirty: true,
        };
        // Touches come in units, as the gesture thresholds are written.
        session.engine.handle(now, Event::InputScale(1.0));
        let _ = session.engine.take_actions();
        Ok(session)
    }

    /// The keyboard's height, in units, on its layout.
    #[must_use]
    pub fn height(&self) -> u32 {
        frame::height_units(self.engine.layout(), self.row_height)
    }

    /// The keyboard is `width` by `height` units.
    pub fn resize(&mut self, width: u32, height: u32, now: u64) -> Vec<WebAction> {
        self.units = (width, height);
        self.dirty = true;
        self.event(now, Event::Surface { width, height })
    }

    /// A pointer at `x`, `y` on the keyboard: `phase` is `down`, `move`,
    /// `up` or `cancel`.
    pub fn touch(&mut self, id: i32, phase: &str, x: f32, y: f32, now: u64) -> Vec<WebAction> {
        let phase = match phase {
            "down" => TouchPhase::Down,
            "move" => TouchPhase::Motion,
            "up" => TouchPhase::Up,
            _ => TouchPhase::Cancel,
        };
        self.event(
            now,
            Event::Touch(TouchEvent {
                id,
                phase,
                x,
                y,
                time_ms: now,
            }),
        )
    }

    /// A field took the focus, its text before the caret `before`, the
    /// character after it `after`.
    pub fn focus(
        &mut self,
        field: &Field,
        before: String,
        after: Option<char>,
        now: u64,
    ) -> Vec<WebAction> {
        let kind = match field.kind.as_str() {
            "email" => FieldKind::Email,
            "url" => FieldKind::Url,
            _ => FieldKind::Text,
        };
        let numeric = matches!(field.kind.as_str(), "number" | "tel");
        let sensitive = field.sensitive || field.kind == "password";
        let mut out = self.event(now, Event::SetVisible(true));
        out.extend(self.event(now, Event::FieldFocused));
        out.extend(self.event(
            now,
            Event::ContentType {
                sensitive,
                numeric,
                kind,
            },
        ));
        out.extend(self.text(before, after, now));
        dedupe(out)
    }

    /// The field's text around the caret changed, or the caret moved.
    pub fn text(&mut self, before: String, after: Option<char>, now: u64) -> Vec<WebAction> {
        let mut out = self.event(now, Event::SurroundingText { before, after });
        out.extend(self.event(now, Event::Done));
        dedupe(out)
    }

    /// The page copied (or cut) `text`, a password's or not.
    pub fn copied(&mut self, text: String, sensitive: bool, now: u64) -> Vec<WebAction> {
        self.event(now, Event::Copied { text, sensitive })
    }

    /// The field lost the focus.
    pub fn blur(&mut self, now: u64) -> Vec<WebAction> {
        self.event(now, Event::FieldBlurred)
    }

    /// Timer `id` went off.
    pub fn timer(&mut self, id: u32, now: u64) -> Vec<WebAction> {
        if id == FLASH {
            self.pressed = None;
            self.dirty = true;
            return vec![WebAction::Redraw];
        }
        let Some(timer) = self.timers.get_mut(id as usize).and_then(Option::take) else {
            return Vec::new();
        };
        self.event(now, Event::Timer(timer))
    }

    /// A key of a physical keyboard, `text` what it types (`a`, `\u{8}`
    /// for Backspace, `\r` for Enter), to the layout's composer: a ChromeOS
    /// input method's. Nothing when the layout does not compose.
    pub fn key(&mut self, text: String, now: u64) -> Vec<WebAction> {
        self.event(now, Event::GrabbedKey { text, time_ms: now })
    }

    /// A physical key, by its evdev code, to the layout's composer: what it
    /// types on the layout's keymap (a Hangul layout's jamo, a Zhuyin
    /// layout's bopomofo), Backspace, Enter and space as the composers take
    /// them. What a ChromeOS input method feeds it.
    pub fn physical(&mut self, code: u32, shift: bool, now: u64) -> Vec<WebAction> {
        let text = match code {
            14 => "\u{8}".to_string(),
            28 => "\n".to_string(),
            57 => " ".to_string(),
            _ => match self
                .typed_at(code, shift)
                .or_else(|| self.keymap.char_of(code, shift).map(String::from))
            {
                Some(text) => text,
                None => return Vec::new(),
            },
        };
        self.key(text, now)
    }

    /// What the layout's key at the place of the physical key `code` types,
    /// where its keys type text rather than key codes (a Hangul layout's
    /// jamo): its three letter rows, the keys that type in each, in order.
    fn typed_at(&self, code: u32, shift: bool) -> Option<String> {
        let (row, i) = match code {
            16..=25 => (0, code - 16),
            30..=38 => (1, code - 30),
            44..=50 => (2, code - 44),
            _ => return None,
        };
        let layout = self.engine.layout();
        let view = layout
            .view(if shift { ViewId::Shift } else { ViewId::Base })
            .or_else(|| layout.view(ViewId::Base))?;
        let key = view
            .rows
            .get(row)?
            .keys
            .iter()
            .filter(|k| k.action.is_none() && !matches!(k.output, KeyOutput::None))
            .nth(i as usize)?;
        match &key.output {
            KeyOutput::Text { text } => Some(text.clone()),
            _ => None,
        }
    }

    /// The strip's `slot`, tapped: a suggestion, or a composer's candidate.
    #[allow(clippy::cast_precision_loss)]
    pub fn pick(&mut self, slot: u32, now: u64) -> Vec<WebAction> {
        let w = self.units.0 as f32 / STRIP_SLOTS as f32;
        self.event(
            now,
            Event::Tap {
                x: (slot as f32 + 0.5) * w,
                y: SUGGEST_HEIGHT as f32 / 2.0,
                time_ms: now,
            },
        )
    }

    /// Go to layout `id`.
    pub fn set_layout(&mut self, id: String, now: u64) -> Vec<WebAction> {
        self.event(now, Event::SetLayout(id))
    }

    /// The frame to draw.
    #[must_use]
    pub fn frame(&self) -> Frame {
        frame::build(&self.engine, self.units, self.pressed, &self.trail)
    }

    /// Whether something to draw changed since the last call.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// The layout on the keyboard.
    #[must_use]
    pub fn layout(&self) -> &LayoutDef {
        self.engine.layout()
    }

    /// The view of it on screen.
    #[must_use]
    pub fn view(&self) -> ViewId {
        self.engine.view()
    }

    /// Whether the layout types through a composer, which takes a physical
    /// keyboard's keys ([`Self::key`]).
    #[must_use]
    pub fn composes(&self) -> bool {
        self.engine.composes()
    }

    /// Whether a composition is under way.
    #[must_use]
    pub fn composing(&self) -> bool {
        self.engine.composing()
    }

    /// The strip's words, or the composer's candidates.
    #[must_use]
    pub fn suggestions(&self) -> &[String] {
        self.engine.suggestions()
    }

    fn event(&mut self, now: u64, event: Event) -> Vec<WebAction> {
        self.engine.handle(now, event);
        let actions = self.engine.take_actions();
        let mut out = Vec::with_capacity(actions.len());
        for action in actions {
            self.carry_out(action, &mut out);
        }
        if self.dirty {
            out.push(WebAction::Redraw);
        }
        out
    }

    /// What `action` means for a page, appended to `out`.
    fn carry_out(&mut self, action: Action, out: &mut Vec<WebAction>) {
        match action {
            Action::DeleteBefore(text) => out.push(WebAction::Delete {
                units: u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX),
            }),
            Action::CommitString(text) => out.push(WebAction::Commit { text }),
            Action::SetPreedit { text, .. } => out.push(WebAction::Preedit { text }),
            Action::Modifiers(mask) => self.mods = mask,
            Action::Key { code, .. } => self.key_code(code, out),
            Action::Keymap => {
                self.keymap = keymap_for(self.engine.layout());
                self.engine.set_keymap(Some(self.keymap.clone()));
            }
            Action::LayoutChanged => {
                self.dirty = true;
                out.push(WebAction::Relayout);
            }
            Action::SaveLayout(id) => out.push(WebAction::SaveLayout { id }),
            Action::SaveRecents(emoji) => out.push(WebAction::SaveRecents { emoji }),
            Action::SavePinnedClips(clips) => out.push(WebAction::SavePinnedClips { clips }),
            Action::Damage(_) | Action::Redraw | Action::StripCleared => self.dirty = true,
            Action::KeyPressed { row, col } => {
                self.pressed = Some((row, col));
                self.dirty = true;
                out.push(WebAction::Feedback);
                out.push(WebAction::SetTimer {
                    id: FLASH,
                    ms: FLASH_MS,
                });
            }
            Action::SwipeTrail(points) => {
                self.trail = points;
                self.dirty = true;
            }
            Action::SwipeEnded => {
                self.trail.clear();
                self.dirty = true;
            }
            Action::Visible(true) => out.push(WebAction::Show),
            Action::Visible(false) => out.push(WebAction::Hide),
            Action::SetTimer { timer, after_ms } => {
                let id = slot(timer);
                self.timers[id as usize] = Some(timer);
                out.push(WebAction::SetTimer { id, ms: after_ms });
            }
            Action::CancelTimer(timer) => {
                let id = slot(timer);
                self.timers[id as usize] = None;
                out.push(WebAction::CancelTimer { id });
            }
            // The engine computes the strip itself (`Prediction::Inline`);
            // a page holds no physical keyboard, and the browser reads the
            // field for assistive technologies.
            Action::Commit
            | Action::Predict(_)
            | Action::CancelPrediction
            | Action::ModelsChanged
            | Action::GrabKeyboard(_)
            | Action::Sensitive(_)
            | Action::KeyTapped(_)
            | Action::DropAccessibleTap
            | Action::Exit => {}
        }
    }

    /// A key the engine pressed: an editing command with Control, a key a
    /// field has (Enter, the arrows), or the character it types on the
    /// layout's keymap.
    fn key_code(&mut self, code: u32, out: &mut Vec<WebAction>) {
        if self.mods & MOD_CTRL != 0 {
            let command = match code {
                30 => "selectAll",
                45 => "cut",
                46 => "copy",
                47 => "paste",
                // Ctrl+Z, and with Shift Ctrl+Shift+Z: the editing panel's.
                44 if self.mods & MOD_SHIFT != 0 => "redo",
                44 => "undo",
                _ => return,
            };
            out.push(WebAction::Edit {
                command: command.to_string(),
            });
            return;
        }
        if let Some(key) = dom_key(code) {
            out.push(WebAction::Key {
                key: key.to_string(),
                shift: self.mods & MOD_SHIFT != 0,
            });
            return;
        }
        let shift = self.mods & MOD_SHIFT != 0;
        if let Some(c) = self.keymap.char_of(code, shift) {
            out.push(WebAction::Commit {
                text: c.to_string(),
            });
        } else {
            log::debug!("key {code} types nothing here");
        }
    }
}

/// One redraw for a batch, at its end.
fn dedupe(actions: Vec<WebAction>) -> Vec<WebAction> {
    let redraw = actions.contains(&WebAction::Redraw);
    let mut out: Vec<WebAction> = actions
        .into_iter()
        .filter(|a| *a != WebAction::Redraw)
        .collect();
    if redraw {
        out.push(WebAction::Redraw);
    }
    out
}

/// A timer's number.
fn slot(timer: Timer) -> u32 {
    match timer {
        Timer::AutocorrectUndo => AUTOCORRECT_UNDO,
        Timer::SwipeAlternates => SWIPE_ALTERNATES,
        Timer::Repeat => REPEAT,
        Timer::LongPress { .. } => LONG_PRESS,
        Timer::DeactivateHide => DEACTIVATE_HIDE,
    }
}

/// The `KeyboardEvent.key` of an evdev key that is not a character.
fn dom_key(code: u32) -> Option<&'static str> {
    Some(match code {
        1 => "Escape",
        14 => "Backspace",
        15 => "Tab",
        28 => "Enter",
        102 => "Home",
        103 => "ArrowUp",
        104 => "PageUp",
        105 => "ArrowLeft",
        106 => "ArrowRight",
        107 => "End",
        108 => "ArrowDown",
        109 => "PageDown",
        111 => "Delete",
        _ => return None,
    })
}

/// What `layout`'s keys type, by key code and Shift: the characters on its
/// letter keys, as xkb's keymap for it would say on Linux, then US QWERTY
/// for the rest. The Android keyboard's.
#[must_use]
pub fn keymap_for(layout: &LayoutDef) -> Keymap {
    let mut entries: Vec<((u32, bool), char)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (view, shift) in [(ViewId::Base, false), (ViewId::Shift, true)] {
        let Some(view) = layout.view(view) else {
            continue;
        };
        for key in view.rows.iter().flat_map(|r| &r.keys) {
            let KeyOutput::Keycode { code } = key.output else {
                continue;
            };
            let mut chars = key.label.chars();
            if let (Some(c), None) = (chars.next(), chars.next())
                && seen.insert((code, shift))
            {
                entries.push(((code, shift), c));
            }
        }
    }
    for code in 1..128 {
        for shift in [false, true] {
            if !seen.contains(&(code, shift))
                && let Some(c) = osk_engine::keymap::evdev_to_ascii(code, shift)
            {
                entries.push(((code, shift), c));
            }
        }
    }
    Keymap::from_entries(entries)
}

#[cfg(test)]
#[allow(clippy::many_single_char_names)]
mod tests {
    use super::*;
    use crate::tree::tests::tree;

    fn session(ids: &[&str], layouts: &[&str]) -> Session {
        let settings = Settings {
            layouts: layouts.iter().map(ToString::to_string).collect(),
            ..Settings::default()
        };
        let mut s = Session::new(Arc::new(tree(ids)), &settings, 0).unwrap();
        let h = s.height();
        s.resize(400, h, 0);
        s
    }

    /// Tap the key labelled `label` on the frame.
    fn tap(s: &mut Session, label: &str, now: u64) -> Vec<WebAction> {
        let f = s.frame();
        let k = f.keys.iter().find(|k| k.label == label).unwrap_or_else(|| {
            panic!(
                "no key {label:?} in {:?}",
                f.keys.iter().map(|k| &k.label).collect::<Vec<_>>()
            )
        });
        let (x, y) = (k.x + k.w / 2.0, k.y + k.h / 2.0);
        let mut out = s.touch(0, "down", x, y, now);
        out.extend(s.touch(0, "up", x, y, now + 40));
        out
    }

    fn commits(out: &[WebAction]) -> String {
        out.iter()
            .filter_map(|a| match a {
                WebAction::Commit { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn keys_type_and_the_strip_offers_the_packs_words() {
        let mut s = session(&["en"], &["us"]);
        // The keyboard starts shown: a focus asks for no Show.
        s.focus(&Field::default(), String::new(), None, 0);
        // The field's first letter is a capital.
        let typed: String = ["T", "h"]
            .iter()
            .enumerate()
            .map(|(i, k)| commits(&tap(&mut s, k, 100 * (i as u64 + 1))))
            .collect();
        assert_eq!(typed, "Th");
        s.text("Th".into(), None, 300);
        assert!(
            s.suggestions().iter().any(|w| w == "The"),
            "{:?}",
            s.suggestions()
        );
        let frame = s.frame();
        assert_eq!(frame.strip_kind, "suggestions");
        assert!(
            frame.cells.iter().any(|c| c.label == "The"),
            "{:?}",
            frame.cells
        );
        // A tap on the strip's slot with The: the rest of it, and a space.
        let slot = frame.cells.iter().position(|c| c.label == "The").unwrap();
        let out = s.pick(u32::try_from(slot).unwrap(), 400);
        assert_eq!(commits(&out), "e ");
    }

    #[test]
    fn backspace_and_enter_are_keys_the_field_has() {
        let mut s = session(&["en"], &["us"]);
        s.focus(&Field::default(), "ab".into(), None, 0);
        let out = tap(&mut s, "⌫", 100);
        assert!(
            out.contains(&WebAction::Key {
                key: "Backspace".into(),
                shift: false,
            }),
            "{out:?}"
        );
        let out = tap(&mut s, "⏎", 200);
        assert!(
            out.contains(&WebAction::Key {
                key: "Enter".into(),
                shift: false,
            }),
            "{out:?}"
        );
    }

    #[test]
    fn a_composer_takes_a_physical_keyboard_s_keys() {
        let mut s = session(&["zh-Hans"], &["cn-pinyin"]);
        s.focus(&Field::default(), String::new(), None, 0);
        assert!(s.composes());
        let mut out = Vec::new();
        for (i, c) in "nihao".chars().enumerate() {
            out.extend(s.key(c.to_string(), 10 * i as u64));
        }
        assert!(
            out.iter()
                .any(|a| matches!(a, WebAction::Preedit { text } if !text.is_empty())),
            "{out:?}"
        );
        assert!(
            s.suggestions().iter().any(|w| w == "你好"),
            "{:?}",
            s.suggestions()
        );
        let slot = s.suggestions().iter().position(|w| w == "你好").unwrap();
        assert!(slot < STRIP_SLOTS, "{:?}", s.suggestions());
        let out = s.pick(u32::try_from(slot).unwrap(), 100);
        assert_eq!(commits(&out), "你好");
    }

    #[test]
    fn a_long_press_opens_a_popup_over_its_key() {
        let mut s = session(&["en"], &["us"]);
        s.focus(&Field::default(), "x".into(), None, 0);
        let f = s.frame();
        let e = f.keys.iter().find(|k| k.label == "e").unwrap();
        let (x, y) = (e.x + e.w / 2.0, e.y + e.h / 2.0);
        let out = s.touch(0, "down", x, y, 100);
        let id = out
            .iter()
            .find_map(|a| match a {
                WebAction::SetTimer { id, .. } if *id == LONG_PRESS => Some(*id),
                _ => None,
            })
            .expect("a long-press timer");
        s.timer(id, 700);
        let popup = s.frame().popup.expect("a popup");
        assert!(popup.cells.iter().any(|c| c.label == "é"), "{popup:?}");
    }
}
