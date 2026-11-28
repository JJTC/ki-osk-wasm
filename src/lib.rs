//! ki-osk in the browser: the keyboard session (ki-osk's `osk-engine`)
//! behind an on-screen keyboard a web page embeds, a ChromeOS input method
//! and a page to try it on. The JavaScript side (`web/ki-osk.js`) fetches
//! the packs, draws the keyboard as HTML and types into the page's fields;
//! this module checks the packs, runs the engine and says what a frame
//! shows.
//!
//! Two objects cross into JavaScript. [`Data`]: the packs of the release
//! the build pins (its index, ki-osk's `lang.lock`), each file fetched by
//! the page and checked here before it is kept. [`Keyboard`]: a session on
//! them, driven by the page's events, answering with what to do as JSON
//! (`session::WebAction`) and what to draw (`frame::Frame`). Times are the
//! page's clock in milliseconds (`performance.now()`).

#![warn(missing_docs, clippy::pedantic)]

pub mod frame;
pub mod host;
pub mod session;
pub mod tree;

use std::sync::Arc;

use wasm_bindgen::prelude::*;

use crate::session::{Field, Session, Settings};
use crate::tree::Tree;

/// The packs a page has fetched, in memory.
#[wasm_bindgen]
pub struct Data {
    tree: Arc<Tree>,
}

#[wasm_bindgen]
impl Data {
    /// No pack yet, of the release `index_json` (its `packs.json`) names.
    ///
    /// # Errors
    /// When the index does not read.
    #[wasm_bindgen(constructor)]
    pub fn new(index_json: &str) -> Result<Data, JsError> {
        console::init();
        let tree = Tree::new(index_json).map_err(|e| JsError::new(&e))?;
        Ok(Data {
            tree: Arc::new(tree),
        })
    }

    /// The release's version.
    #[must_use]
    pub fn version(&self) -> String {
        self.tree.version().to_string()
    }

    /// What fetching the packs `ids_json` (a JSON array of ids) takes: a
    /// JSON array of `{asset, size}`, each asset (a pack's archive, or the
    /// licence notices) named after the address the release is served
    /// from.
    ///
    /// # Errors
    /// When an id is not a pack of the release.
    pub fn fetches(&self, ids_json: &str) -> Result<String, JsError> {
        let ids: Vec<String> =
            serde_json::from_str(ids_json).map_err(|e| JsError::new(&e.to_string()))?;
        let fetches = self.tree.fetches(&ids).map_err(|e| JsError::new(&e))?;
        Ok(json(&fetches))
    }

    /// Keep the asset `asset`, fetched, once it is the one the index names:
    /// a pack's files, each checked against its manifest, or the notices.
    /// The pack's id, or the notices' path.
    ///
    /// # Errors
    /// When it is no asset of the release, or not that asset.
    pub fn add(&mut self, asset: &str, bytes: &[u8]) -> Result<String, JsError> {
        Arc::make_mut(&mut self.tree)
            .add(asset, bytes)
            .map_err(|e| JsError::new(&e))
    }

    /// Every pack of the release, as a JSON array: `{id, name, layouts,
    /// predicts, download, licences, installed}`.
    #[must_use]
    pub fn packs(&self) -> String {
        json(&self.tree.packs())
    }

    /// The release's licence notices, once fetched.
    #[must_use]
    pub fn notices(&self) -> Option<String> {
        self.tree.text(osk_data::pack::NOTICES_PATH)
    }
}

/// A keyboard session on the packs of a [`Data`].
#[wasm_bindgen]
pub struct Keyboard {
    session: Session,
}

/// A page's clock, in whole milliseconds.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn ms(now: f64) -> u64 {
    if now.is_finite() && now > 0.0 {
        now as u64
    } else {
        0
    }
}

/// The first character of `s`, if any.
fn first(s: Option<String>) -> Option<char> {
    s.and_then(|s| s.chars().next())
}

/// `value` as JSON.
fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

#[wasm_bindgen]
impl Keyboard {
    /// A session on `data`'s packs, as `settings_json` says (`{layouts,
    /// layout, languages, autocorrect, autoCapitalize, glide, caretSlide,
    /// deleteSlide, clipboardHistory, pinnedClips, editingPanel, emojiOnStrip, numberRow,
    /// splitKeys, doubleSpaceFullStop, longPressMs, rowHeight,
    /// filterOffensive}`, each optional).
    ///
    /// # Errors
    /// When the settings do not read, or the packs hold no layout.
    #[wasm_bindgen(constructor)]
    pub fn new(data: &Data, settings_json: &str, now: f64) -> Result<Keyboard, JsError> {
        let settings: Settings = if settings_json.trim().is_empty() {
            Settings::default()
        } else {
            serde_json::from_str(settings_json).map_err(|e| JsError::new(&e.to_string()))?
        };
        let session = Session::new(Arc::clone(&data.tree), &settings, ms(now))
            .map_err(|e| JsError::new(&e))?;
        Ok(Keyboard { session })
    }

    /// The keyboard's height on its layout, in CSS pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.session.height()
    }

    /// The keyboard is `width` by `height` CSS pixels. What to do, as JSON.
    pub fn resize(&mut self, width: u32, height: u32, now: f64) -> String {
        json(&self.session.resize(width, height, ms(now)))
    }

    /// A pointer on the keyboard, at its CSS pixels: `phase` is `down`,
    /// `move`, `up` or `cancel`.
    pub fn touch(&mut self, id: i32, phase: &str, x: f32, y: f32, now: f64) -> String {
        json(&self.session.touch(id, phase, x, y, ms(now)))
    }

    /// A field took the focus: `field_json` is `{kind, sensitive}`, its
    /// text before the caret `before`, after it `after`.
    pub fn focus(
        &mut self,
        field_json: &str,
        before: String,
        after: Option<String>,
        now: f64,
    ) -> String {
        let field: Field = serde_json::from_str(field_json).unwrap_or_default();
        json(&self.session.focus(&field, before, first(after), ms(now)))
    }

    /// The field's text around the caret changed, or the caret moved.
    pub fn text(&mut self, before: String, after: Option<String>, now: f64) -> String {
        json(&self.session.text(before, first(after), ms(now)))
    }

    /// The page copied (or cut) `text`: kept for the strip and the
    /// clipboard panel, when `clipboardHistory` is; `sensitive` for a
    /// password's.
    pub fn copied(&mut self, text: String, sensitive: bool, now: f64) -> String {
        json(&self.session.copied(text, sensitive, ms(now)))
    }

    /// The field lost the focus.
    pub fn blur(&mut self, now: f64) -> String {
        json(&self.session.blur(ms(now)))
    }

    /// Timer `id` went off.
    pub fn timer(&mut self, id: u32, now: f64) -> String {
        json(&self.session.timer(id, ms(now)))
    }

    /// A physical key, to the layout's composer: `text` what it types.
    pub fn key(&mut self, text: String, now: f64) -> String {
        json(&self.session.key(text, ms(now)))
    }

    /// A physical key, by its evdev code, with Shift or not, to the
    /// layout's composer, through the layout's keymap.
    pub fn physical(&mut self, code: u32, shift: bool, now: f64) -> String {
        json(&self.session.physical(code, shift, ms(now)))
    }

    /// The strip's `slot` (0 to 2), tapped.
    pub fn pick(&mut self, slot: u32, now: f64) -> String {
        json(&self.session.pick(slot, ms(now)))
    }

    /// Go to layout `id`.
    #[wasm_bindgen(js_name = setLayout)]
    pub fn set_layout(&mut self, id: String, now: f64) -> String {
        json(&self.session.set_layout(id, ms(now)))
    }

    /// The frame to draw, as JSON (`frame::Frame`).
    #[must_use]
    pub fn frame(&self) -> String {
        json(&self.session.frame())
    }

    /// Whether something to draw changed since the last call.
    #[wasm_bindgen(js_name = takeDirty)]
    pub fn take_dirty(&mut self) -> bool {
        self.session.take_dirty()
    }

    /// The layout on the keyboard, by id.
    #[must_use]
    pub fn layout(&self) -> String {
        self.session.layout().id.clone()
    }

    /// Whether the layout types through a composer.
    #[must_use]
    pub fn composes(&self) -> bool {
        self.session.composes()
    }

    /// Whether a composition is under way.
    #[must_use]
    pub fn composing(&self) -> bool {
        self.session.composing()
    }

    /// The strip's words, or the composer's candidates, as a JSON array.
    #[must_use]
    pub fn suggestions(&self) -> String {
        json(&self.session.suggestions())
    }
}

/// The log, to the browser's console.
mod console {
    #[cfg(target_arch = "wasm32")]
    mod imp {
        use wasm_bindgen::prelude::*;

        #[wasm_bindgen]
        extern "C" {
            #[wasm_bindgen(js_namespace = console, js_name = log)]
            fn info(s: &str);
            #[wasm_bindgen(js_namespace = console, js_name = warn)]
            fn warn(s: &str);
            #[wasm_bindgen(js_namespace = console, js_name = error)]
            fn error(s: &str);
        }

        struct Console;

        impl log::Log for Console {
            fn enabled(&self, m: &log::Metadata<'_>) -> bool {
                m.level() <= log::Level::Info
            }
            fn log(&self, r: &log::Record<'_>) {
                if self.enabled(r.metadata()) {
                    let s = format!("ki-osk: {}", r.args());
                    if r.level() <= log::Level::Warn {
                        warn(&s);
                    } else {
                        info(&s);
                    }
                }
            }
            fn flush(&self) {}
        }

        static CONSOLE: Console = Console;

        pub fn init() {
            if log::set_logger(&CONSOLE).is_ok() {
                log::set_max_level(log::LevelFilter::Info);
                std::panic::set_hook(Box::new(|info| error(&format!("ki-osk: {info}"))));
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub use imp::init;

    /// Nothing to set up off the web.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn init() {}
}
