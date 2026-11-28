// ki-osk for the web: an on-screen keyboard a page embeds, ki-osk's
// keyboard engine (built to WebAssembly) behind it. It types into the
// page's own text fields: <input>, <textarea> and contenteditable
// elements. For a web kiosk, whose browser has no on-screen keyboard of
// its own, or whose system one should stay away.
//
//   <link rel="stylesheet" href="ki-osk/ki-osk.css">
//   <script type="module">
//     import { createKeyboard } from "./ki-osk/ki-osk.js";
//     const osk = await createKeyboard({ layouts: ["us", "de"] });
//   </script>
//
// It fetches the language packs from beside itself (packs/, as build.sh
// stages them from the release), and keeps a file only once it is the one
// the release's index (release.json) names. Nothing typed leaves the page,
// and nothing is learned or kept.

import init, { Data, Keyboard } from "./pkg/ki_osk_wasm.js";

/** The fields the keyboard types into, unless told others. */
export const FIELDS = [
  "input:not([type])",
  ...["text", "search", "email", "url", "tel", "password", "number"].map((t) => `input[type="${t}"]`),
  "textarea",
  '[contenteditable=""]',
  '[contenteditable="true"]',
].join(", ");

/**
 * A keyboard, loaded and bound to the page's fields.
 *
 * Options, each optional:
 * - `base`: where ki-osk.js's files are (pkg/, packs/, release.json): beside it.
 * - `layouts`: the layouts the globe key goes through, by id (`["us"]`).
 * - `layout`: the one to start on.
 * - `packs`: the packs to fetch, by id: by default, those of `layouts`
 *   and `languages`, and the text rules and the emoji picker.
 * - `languages`: languages typed besides each layout's own.
 * - `autocorrect`, `autoCapitalize`, `glide`, `caretSlide` (a finger slid
 *   along the space bar moves the caret), `deleteSlide` (a finger slid left
 *   from Backspace deletes words), `doubleSpaceFullStop` (two quick spaces
 *   after a word: a full stop and a space), `emojiOnStrip` (the emoji an
 *   English word typed names, on the strip): true unless false.
 * - `longPressMs`: how long a key is held for its long press, 100 to 2000
 *   milliseconds (400).
 * - `numberRow` (the digits atop the letters), `splitKeys` (each row split
 *   in two for two thumbs): false unless true.
 * - `editingPanel`: a long press on the emoji key opens keys that edit the
 *   field (select all, copy, cut, paste, undo, redo, the arrows, Home and
 *   End): true unless false.
 * - `clipboardHistory`: what the page copies is kept, the strip offering a
 *   text just copied and a long press on the emoji key the clipboard
 *   panel: true unless false. `pinnedClips`: the texts pinned, by default
 *   those this page kept (localStorage).
 * - `rowHeight`: a row of keys' height in CSS pixels (54).
 * - `root`: the element to draw in; by default one docked at the bottom.
 * - `fields`: a CSS selector of the fields to type into ({@link FIELDS}).
 * - `suppressSystemKeyboard`: true unless false: those fields get
 *   `inputmode="none"`, which keeps a device's own keyboard away.
 * - `hideOnBlur`: hide the keyboard when no field has the focus.
 */
/** A pause that starts a new undo step in a text field, in milliseconds. */
const STEP_MS = 1000;

/** How many undo steps a text field keeps. */
const UNDO_STEPS = 100;

/** Where the clipboard texts pinned are kept. */
const PINNED = "ki-osk-pinned-clips";

/** The clipboard texts pinned, as this page kept them. */
function pinnedClips() {
  try {
    const kept = JSON.parse(localStorage.getItem(PINNED) ?? "[]");
    return Array.isArray(kept) ? kept.filter((t) => typeof t === "string") : [];
  } catch {
    return [];
  }
}

export async function createKeyboard(options = {}) {
  const osk = new KiOsk(options);
  await osk.load();
  return osk;
}

export class KiOsk {
  constructor(o = {}) {
    this.base = new URL(o.base ?? ".", import.meta.url);
    this.packIds = o.packs ?? null;
    this.settings = {
      layouts: o.layouts ?? ["us"],
      layout: o.layout ?? null,
      languages: o.languages ?? [],
      autocorrect: o.autocorrect ?? true,
      autoCapitalize: o.autoCapitalize ?? true,
      glide: o.glide ?? true,
      caretSlide: o.caretSlide ?? true,
      deleteSlide: o.deleteSlide ?? true,
      clipboardHistory: o.clipboardHistory ?? true,
      editingPanel: o.editingPanel ?? true,
      emojiOnStrip: o.emojiOnStrip ?? true,
      numberRow: o.numberRow ?? false,
      splitKeys: o.splitKeys ?? false,
      pinnedClips: o.pinnedClips ?? pinnedClips(),
      doubleSpaceFullStop: o.doubleSpaceFullStop ?? true,
      longPressMs: o.longPressMs ?? null,
      rowHeight: o.rowHeight ?? 0,
    };
    this.selector = o.fields ?? FIELDS;
    this.suppress = o.suppressSystemKeyboard ?? true;
    this.hideOnBlur = o.hideOnBlur ?? false;
    this.root = o.root ?? null;
    this.timers = new Map();
    this.pointers = new Set();
    this.field = null;
    this.size = null;
    this.drawing = false;
    this.applying = 0;
    /** Pointer presses on the keyboard, for a page that counts them. */
    this.taps = 0;
  }

  /** Fetch the module and the packs, and start. */
  async load() {
    await init({ module_or_path: new URL("pkg/ki_osk_wasm_bg.wasm", this.base) });
    const index = await text(new URL("release.json", this.base));
    this.data = new Data(index);
    const all = JSON.parse(this.data.packs());
    await this.fetchPacks(this.packIds ?? defaultPacks(all, this.settings));
    this.keyboard = new Keyboard(this.data, JSON.stringify(this.settings), performance.now());
    this.mount();
    this.bind();
  }

  /** Fetch the packs `ids`, each archive and each file in it checked before it is kept. */
  async fetchPacks(ids) {
    const wanted = JSON.parse(this.data.fetches(JSON.stringify(ids)));
    const files = await Promise.all(
      wanted.map(async (f) => {
        const r = await fetch(new URL(`packs/${f.asset}`, this.base));
        if (!r.ok) throw new Error(`ki-osk: packs/${f.asset}: HTTP ${r.status}`);
        return [f.asset, new Uint8Array(await r.arrayBuffer())];
      }),
    );
    for (const [asset, bytes] of files) this.data.add(asset, bytes);
  }

  /** The release's packs, as `{id, name, layouts, predicts, installed, …}`. */
  packs() {
    return JSON.parse(this.data.packs());
  }

  /** The layouts of the packs fetched, by id. */
  layouts() {
    return this.packs()
      .filter((p) => p.installed)
      .flatMap((p) => p.layouts)
      .filter((id) => id !== "emoji");
  }

  /** The release's licence notices: the packs' terms travel with them. */
  notices() {
    return this.data.notices() ?? "";
  }

  /** Go to layout `id`. */
  setLayout(id) {
    this.apply(this.keyboard.setLayout(id, performance.now()));
  }

  /** The frame on screen, as the engine says it. */
  frame() {
    return JSON.parse(this.keyboard.frame());
  }

  mount() {
    let root = this.root;
    if (!root) {
      root = document.body.appendChild(document.createElement("div"));
      root.classList.add("ki-osk-docked");
    }
    root.classList.add("ki-osk");
    root.setAttribute("role", "application");
    root.setAttribute("aria-label", "On-screen keyboard");
    root.innerHTML =
      '<div class="ki-osk-strip"></div><div class="ki-osk-keys"></div>' +
      '<svg class="ki-osk-trail"><polyline points=""/></svg><div class="ki-osk-popup" hidden></div>';
    this.root = root;
    [this.stripEl, this.keysEl, this.trailEl, this.popupEl] = root.children;
    for (const [type, phase] of [
      ["pointerdown", "down"],
      ["pointermove", "move"],
      ["pointerup", "up"],
      ["pointercancel", "cancel"],
    ]) {
      root.addEventListener(type, (e) => this.pointer(e, phase));
    }
    // A press on the keyboard leaves the focus in the field.
    root.addEventListener("mousedown", (e) => e.preventDefault());
    new ResizeObserver(() => this.resize()).observe(root);
    this.resize();
  }

  pointer(e, phase) {
    if (phase === "down") {
      e.preventDefault();
      this.pointers.add(e.pointerId);
      this.taps += 1;
      try {
        this.root.setPointerCapture(e.pointerId);
      } catch {
        // A pointer the browser does not track (a synthetic one).
      }
    } else if (!this.pointers.has(e.pointerId)) {
      return;
    } else if (phase !== "move") {
      this.pointers.delete(e.pointerId);
    }
    const r = this.root.getBoundingClientRect();
    this.apply(this.keyboard.touch(e.pointerId, phase, e.clientX - r.left, e.clientY - r.top, performance.now()));
  }

  resize() {
    const w = Math.round(this.root.clientWidth);
    const h = this.keyboard.height();
    if (this.size && this.size[0] === w && this.size[1] === h) return;
    this.size = [w, h];
    this.root.style.height = `${h}px`;
    this.apply(this.keyboard.resize(w, h, performance.now()));
    this.draw();
  }

  /** Carry out what the engine says, then tell it the field's text. */
  apply(json) {
    let edited = false;
    this.applying += 1;
    try {
      for (const a of JSON.parse(json)) {
        switch (a.do) {
          case "commit":
            this.field?.insert(a.text);
            edited = true;
            break;
          case "delete":
            this.field?.deleteBefore(a.units);
            edited = true;
            break;
          case "preedit":
            this.field?.preedit(a.text);
            edited = true;
            break;
          case "key":
            this.field?.key(a.key, a.shift === true);
            edited = true;
            break;
          case "edit":
            this.field?.edit(a.command);
            edited = true;
            break;
          case "setTimer":
            this.setTimer(a.id, a.ms);
            break;
          case "cancelTimer":
            clearTimeout(this.timers.get(a.id));
            this.timers.delete(a.id);
            break;
          case "show":
            this.root.hidden = false;
            break;
          case "hide":
            this.root.hidden = true;
            break;
          case "relayout":
            this.size = null;
            this.resize();
            break;
          case "redraw":
            this.scheduleDraw();
            break;
          case "feedback":
            navigator.vibrate?.(8);
            break;
          case "savePinnedClips":
            try {
              localStorage.setItem(PINNED, JSON.stringify(a.clips));
            } catch {
              // No storage (a private window): the pins last the page.
            }
            break;
          default:
            break;
        }
      }
    } finally {
      this.applying -= 1;
    }
    if (edited && this.applying === 0) this.report();
  }

  /** The field's text around the caret, as it is now, to the engine. */
  report() {
    if (!this.field) return;
    this.apply(this.keyboard.text(this.field.before(), this.field.after(), performance.now()));
  }

  setTimer(id, ms) {
    clearTimeout(this.timers.get(id));
    this.timers.set(
      id,
      setTimeout(() => {
        this.timers.delete(id);
        this.apply(this.keyboard.timer(id, performance.now()));
      }, ms),
    );
  }

  scheduleDraw() {
    if (this.drawing) return;
    this.drawing = true;
    requestAnimationFrame(() => {
      this.drawing = false;
      this.draw();
    });
  }

  draw() {
    const f = this.frame();
    this.stripEl.style.height = `${f.strip}px`;
    this.stripEl.dataset.kind = f.strip_kind;
    this.stripEl.replaceChildren(...f.cells.map((c) => box("ki-osk-cell", c.label, c.x, 0, c.w, f.strip, 0)));
    this.keysEl.replaceChildren(
      ...f.keys.map((k) =>
        box(`ki-osk-key${k.special ? " special" : ""}${k.state ? ` ${k.state}` : ""}`, k.label, k.x, k.y, k.w, k.h, 2),
      ),
    );
    const p = f.popup;
    this.popupEl.hidden = !p;
    if (p) {
      place(this.popupEl, p.x, p.y, p.w, p.h);
      this.popupEl.replaceChildren(...p.cells.map((c) => box("ki-osk-key", c.label, c.x - p.x, c.y - p.y, c.w, c.h, 2)));
    }
    this.trailEl.firstChild.setAttribute("points", f.trail.map(([x, y]) => `${x},${y}`).join(" "));
  }

  bind() {
    const mark = (el) => {
      if (this.suppress && !el.hasAttribute("inputmode")) el.setAttribute("inputmode", "none");
    };
    const markAll = (node) => {
      if (node.nodeType !== 1) return;
      if (node.matches(this.selector)) mark(node);
      node.querySelectorAll(this.selector).forEach(mark);
    };
    markAll(document.documentElement);
    new MutationObserver((records) => records.forEach((r) => r.addedNodes.forEach(markAll))).observe(
      document.documentElement,
      { childList: true, subtree: true },
    );
    document.addEventListener("focusin", (e) => {
      if (e.target.matches?.(this.selector)) this.attach(e.target);
    });
    document.addEventListener("focusout", (e) => {
      if (this.field && e.target === this.field.el) this.detach();
    });
    // The caret moved, or a physical keyboard typed.
    const changed = (e) => {
      if (this.field && this.applying === 0 && (!e.target || e.target === this.field.el || e.type === "selectionchange")) {
        if (document.activeElement === this.field.el || this.field.el.contains?.(document.activeElement)) this.report();
      }
    };
    document.addEventListener("selectionchange", changed);
    document.addEventListener("input", changed, true);
    // What the page copies or cuts, from a field's selection or the
    // page's: the clipboard's history (clipboardHistory).
    const copied = (e) => {
      const el = e.target;
      const text =
        el && typeof el.value === "string" && typeof el.selectionStart === "number"
          ? el.value.slice(el.selectionStart, el.selectionEnd)
          : (document.getSelection()?.toString() ?? "");
      if (text) this.apply(this.keyboard.copied(text, el?.type === "password", performance.now()));
    };
    document.addEventListener("copy", copied, true);
    document.addEventListener("cut", copied, true);
    if (document.activeElement?.matches?.(this.selector)) this.attach(document.activeElement);
    else if (this.hideOnBlur) this.root.hidden = true;
  }

  attach(el) {
    if (this.field?.el === el) return;
    this.field = el.isContentEditable ? new EditableField(el) : new TextField(el);
    const kind = el.isContentEditable ? "text" : el.type || "text";
    const field = JSON.stringify({ kind, sensitive: kind === "password" });
    this.root.hidden = false;
    this.apply(this.keyboard.focus(field, this.field.before(), this.field.after(), performance.now()));
  }

  detach() {
    this.field = null;
    this.apply(this.keyboard.blur(performance.now()));
    if (this.hideOnBlur) this.root.hidden = true;
  }
}

/** The packs `settings` want: those with its layouts and languages, the
 * text rules and the emoji picker. */
function defaultPacks(all, settings) {
  const want = new Set(settings.layouts);
  const ids = all
    .filter(
      (p) =>
        p.layouts.some((l) => want.has(l)) ||
        settings.languages.includes(p.id) ||
        p.id === "rules" ||
        p.id === "emoji",
    )
    .map((p) => p.id);
  return [...new Set(ids)];
}

async function text(url) {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`ki-osk: ${url}: HTTP ${r.status}`);
  return r.text();
}

function place(el, x, y, w, h) {
  Object.assign(el.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px` });
}

/** A key, a cell or an entry: `label` in a box, `inset` in from its rect,
 * its size the daemon's, shrunk for a label of several characters. */
function box(cls, label, x, y, w, h, inset) {
  const el = document.createElement("div");
  el.className = cls;
  const bw = Math.max(1, w - 2 * inset);
  const bh = Math.max(1, h - 2 * inset);
  place(el, x + inset, y + inset, bw, bh);
  const n = [...label].length;
  el.style.fontSize = `${Math.max(10, Math.min(bh * 0.42, (bw / (n + 0.5)) * 0.9))}px`;
  el.textContent = label;
  return el;
}

/** The length, in UTF-16 units, of the last grapheme of `s`. */
function lastGrapheme(s) {
  if (!s) return 0;
  if (typeof Intl.Segmenter === "function") {
    let last = "";
    for (const g of new Intl.Segmenter().segment(s)) last = g.segment;
    return last.length;
  }
  return String.fromCodePoint(s.codePointAt(s.length - 1) ?? 0).length;
}

/** The length, in UTF-16 units, of the first grapheme of `s`. */
function firstGrapheme(s) {
  if (!s) return 0;
  if (typeof Intl.Segmenter === "function") {
    for (const g of new Intl.Segmenter().segment(s)) return g.segment.length;
  }
  return String.fromCodePoint(s.codePointAt(0)).length;
}

/** The next field in the page's order after `el`, focused. */
function focusNext(el) {
  const all = [...document.querySelectorAll(FIELDS)].filter((f) => !f.disabled && f.offsetParent !== null);
  const next = all[all.indexOf(el) + 1];
  next?.focus();
}

/** An <input> or a <textarea>: its value, its selection. */
class TextField {
  constructor(el) {
    this.el = el;
    /** The text being composed: where it starts, how long it is. */
    this.composing = null;
    /** The keyboard's edits to undo and redo: the field's text and
     * selection before each step. A field's own undo does not see text set
     * by script, which this is. */
    this.undone = [];
    this.redone = [];
    /** When the keyboard last edited, and what that left. */
    this.lastEdit = 0;
    this.lastValue = el.value;
  }

  /** Before an edit: a new undo step after a pause, after a space, or
   * where the field's text changed by another hand since the last edit. */
  remember(text) {
    const el = this.el;
    const now = performance.now();
    if (now - this.lastEdit > STEP_MS || el.value !== this.lastValue || this.undone.length === 0) {
      const [s, e] = this.range();
      this.undone.push({ value: el.value, start: s, end: e });
      if (this.undone.length > UNDO_STEPS) this.undone.shift();
    }
    this.redone = [];
    this.lastEdit = /\s/.test(text) ? 0 : now;
  }

  /** Back to the text before the last step, or on to the one after. */
  history(from, to, inputType) {
    const el = this.el;
    if (el.value !== this.lastValue) {
      // Typed by another hand since: the steps are not this text's.
      this.undone = [];
      this.redone = [];
      return;
    }
    const step = from.pop();
    if (!step) return;
    const [s, e] = this.range();
    to.push({ value: el.value, start: s, end: e });
    el.value = step.value;
    try {
      el.setSelectionRange(step.start, step.end);
    } catch {
      // A field whose type has no selection.
    }
    this.lastValue = el.value;
    this.lastEdit = 0;
    this.composing = null;
    this.fire(inputType, null);
  }

  /** The selection; the value's end where the field has none (email, number). */
  range() {
    const el = this.el;
    try {
      if (el.selectionStart !== null && el.selectionEnd !== null) return [el.selectionStart, el.selectionEnd];
    } catch {
      // A field whose type has no selection.
    }
    return [el.value.length, el.value.length];
  }

  replace(s, e, text) {
    const el = this.el;
    this.remember(text);
    try {
      el.setRangeText(text, s, e, "end");
    } catch {
      el.value = el.value.slice(0, s) + text + el.value.slice(e);
    }
    this.lastValue = el.value;
  }

  before() {
    return this.el.value.slice(0, this.range()[0]);
  }

  after() {
    const c = this.el.value.codePointAt(this.range()[1]);
    return c === undefined ? undefined : String.fromCodePoint(c);
  }

  /** The span the composing text holds, or the selection. */
  target() {
    if (!this.composing) return this.range();
    return [this.composing.start, this.composing.start + this.composing.length];
  }

  insert(text) {
    const [s, e] = this.target();
    this.composing = null;
    this.replace(s, e, text);
    this.fire("insertText", text);
  }

  preedit(text) {
    const [s, e] = this.target();
    this.replace(s, e, text);
    this.composing = text ? { start: s, length: text.length } : null;
    this.fire("insertCompositionText", text);
  }

  deleteBefore(units) {
    const [s, e] = this.range();
    this.replace(Math.max(0, s - units), e, "");
    this.fire("deleteContentBackward", null);
  }

  /** A key the field has, as a physical keyboard would press it: the page
   * sees the key first, and may take it. With Shift, an arrow, Home or End
   * stretches the selection from its anchor. */
  key(name, shift = false) {
    const el = this.el;
    if (!el.dispatchEvent(new KeyboardEvent("keydown", { key: name, shiftKey: shift, bubbles: true, cancelable: true }))) return;
    const [s, e] = this.range();
    const v = el.value;
    // Where the selection's moving end is, and its fixed one.
    const backward = el.selectionDirection === "backward";
    const focus = backward ? s : e;
    const anchor = backward ? e : s;
    const caret = (p) => {
      try {
        if (shift) el.setSelectionRange(Math.min(anchor, p), Math.max(anchor, p), p < anchor ? "backward" : "forward");
        else el.setSelectionRange(p, p);
      } catch {
        // A field whose type has no selection.
      }
    };
    // The same column a line up or down, in a field of lines.
    const line = (p, by) => {
      const start = v.lastIndexOf("\n", p - 1) + 1;
      const column = p - start;
      if (by < 0) {
        if (start === 0) return 0;
        const prev = v.lastIndexOf("\n", start - 2) + 1;
        return Math.min(prev + column, start - 1);
      }
      const end = v.indexOf("\n", p);
      if (end < 0) return v.length;
      const next = v.indexOf("\n", end + 1);
      return Math.min(end + 1 + column, next < 0 ? v.length : next);
    };
    switch (name) {
      case "Backspace":
        this.replace(s === e ? s - lastGrapheme(v.slice(0, s)) : s, e, "");
        this.fire("deleteContentBackward", null);
        break;
      case "Delete":
        this.replace(s, s === e ? e + firstGrapheme(v.slice(e)) : e, "");
        this.fire("deleteContentForward", null);
        break;
      case "Enter":
        if (el.tagName === "TEXTAREA") {
          this.replace(s, e, "\n");
          this.fire("insertLineBreak", null);
        } else {
          el.form?.requestSubmit?.();
        }
        break;
      case "ArrowLeft":
        if (shift) caret(Math.max(0, focus - lastGrapheme(v.slice(0, focus))));
        else caret(s === e ? Math.max(0, s - lastGrapheme(v.slice(0, s))) : s);
        break;
      case "ArrowRight":
        if (shift) caret(focus + firstGrapheme(v.slice(focus)));
        else caret(s === e ? e + firstGrapheme(v.slice(e)) : e);
        break;
      case "ArrowUp":
        caret(line(shift ? focus : s, -1));
        break;
      case "ArrowDown":
        caret(line(shift ? focus : e, 1));
        break;
      case "Home":
        caret(0);
        break;
      case "End":
        caret(v.length);
        break;
      case "Tab":
        focusNext(el);
        break;
      case "Escape":
        el.blur();
        break;
      default:
        break;
    }
    el.dispatchEvent(new KeyboardEvent("keyup", { key: name, bubbles: true }));
  }

  edit(command) {
    const [s, e] = this.range();
    const chosen = this.el.value.slice(s, e);
    if (command === "selectAll") {
      this.el.select();
    } else if (command === "copy" || command === "cut") {
      navigator.clipboard?.writeText(chosen).catch(() => {});
      if (command === "cut") {
        this.replace(s, e, "");
        this.fire("deleteByCut", null);
      }
    } else if (command === "paste") {
      navigator.clipboard
        ?.readText()
        .then((t) => this.insert(t))
        .catch(() => {});
    } else if (command === "undo") {
      this.history(this.undone, this.redone, "historyUndo");
    } else if (command === "redo") {
      this.history(this.redone, this.undone, "historyRedo");
    }
  }

  fire(inputType, data) {
    this.el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType, data }));
  }
}

/** A contenteditable element: the document's selection, and the editing
 * commands browsers still run in one. */
class EditableField {
  constructor(el) {
    this.el = el;
    /** Characters of composing text before the caret. */
    this.composing = 0;
  }

  caretRange() {
    const sel = document.getSelection();
    return sel && sel.rangeCount ? sel.getRangeAt(0) : null;
  }

  before() {
    const c = this.caretRange();
    if (!c) return "";
    const r = document.createRange();
    r.setStart(this.el, 0);
    r.setEnd(c.startContainer, c.startOffset);
    return r.toString();
  }

  after() {
    const c = this.caretRange();
    if (!c) return undefined;
    const r = document.createRange();
    r.setStart(c.endContainer, c.endOffset);
    r.setEnd(this.el, this.el.childNodes.length);
    const t = r.toString();
    return t ? String.fromCodePoint(t.codePointAt(0)) : undefined;
  }

  /** Select `n` characters back from the caret. */
  extendBack(n) {
    const sel = document.getSelection();
    for (let i = 0; i < n; i += 1) sel.modify("extend", "backward", "character");
  }

  insert(text) {
    if (this.composing) this.extendBack(this.composing);
    this.composing = 0;
    document.execCommand("insertText", false, text);
  }

  preedit(text) {
    if (this.composing) this.extendBack(this.composing);
    if (text) document.execCommand("insertText", false, text);
    else if (this.composing) document.execCommand("delete");
    this.composing = [...text].length;
  }

  deleteBefore(units) {
    const before = this.before();
    this.extendBack([...before.slice(before.length - units)].length);
    document.execCommand("delete");
  }

  key(name, shift = false) {
    const el = this.el;
    if (!el.dispatchEvent(new KeyboardEvent("keydown", { key: name, shiftKey: shift, bubbles: true, cancelable: true }))) return;
    const sel = document.getSelection();
    const how = shift ? "extend" : "move";
    switch (name) {
      case "Backspace":
        document.execCommand("delete");
        break;
      case "Delete":
        document.execCommand("forwardDelete");
        break;
      case "Enter":
        document.execCommand("insertLineBreak");
        break;
      case "ArrowLeft":
        sel.modify(how, "backward", "character");
        break;
      case "ArrowRight":
        sel.modify(how, "forward", "character");
        break;
      case "ArrowUp":
        sel.modify(how, "backward", "line");
        break;
      case "ArrowDown":
        sel.modify(how, "forward", "line");
        break;
      case "Home":
        sel.modify(how, "backward", "lineboundary");
        break;
      case "End":
        sel.modify(how, "forward", "lineboundary");
        break;
      case "Tab":
        focusNext(el);
        break;
      case "Escape":
        el.blur();
        break;
      default:
        break;
    }
    el.dispatchEvent(new KeyboardEvent("keyup", { key: name, bubbles: true }));
  }

  edit(command) {
    // The page's own undo: what the keyboard typed here went through
    // execCommand, which keeps it.
    if (command === "undo" || command === "redo") document.execCommand(command);
    else if (command === "selectAll") document.execCommand("selectAll");
    else if (command === "copy" || command === "cut") {
      const t = document.getSelection()?.toString() ?? "";
      navigator.clipboard?.writeText(t).catch(() => {});
      if (command === "cut") document.execCommand("delete");
    } else if (command === "paste") {
      navigator.clipboard
        ?.readText()
        .then((t) => this.insert(t))
        .catch(() => {});
    }
  }
}
