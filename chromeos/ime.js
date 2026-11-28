// ki-osk as a ChromeOS input method: the composers (Pinyin, Jyutping,
// kana-kanji, Hangul) for a Chromebook's own keyboard, and word
// suggestions for what is typed in English, through chrome.input.ime. The
// one browser platform where an extension is the system's input method.
//
// Each input component of the manifest is a ki-osk layout: its id after
// `ki-osk-`. A key types what that layout's key in its place types (the
// Hangul layout's jamo, the others' Latin letters), fed to its composer; the
// composition and its candidates are ChromeOS's own. A layout that does not
// compose leaves every key to the app, and offers its words for the app's
// text as candidates.
//
// The API is passed in (chrome.input.ime in background.js), so that tests
// can stand in for it.

import init, { Data, Keyboard } from "./pkg/ki_osk_wasm.js";

/** The ki-osk layout of an input component: its id after `ki-osk-`. */
export const layoutOf = (engineID) => engineID.replace(/^ki-osk-/, "");

/** `KeyboardEvent.code` to the evdev key code the layouts name. */
const CODES = {
  Escape: 1, Backspace: 14, Tab: 15, Enter: 28, Space: 57,
  Minus: 12, Equal: 13, BracketLeft: 26, BracketRight: 27, Semicolon: 39,
  Quote: 40, Backquote: 41, Backslash: 43, Comma: 51, Period: 52, Slash: 53,
};
"1234567890".split("").forEach((d, i) => (CODES[`Digit${d}`] = 2 + i));
"QWERTYUIOP".split("").forEach((l, i) => (CODES[`Key${l}`] = 16 + i));
"ASDFGHJKL".split("").forEach((l, i) => (CODES[`Key${l}`] = 30 + i));
"ZXCVBNM".split("").forEach((l, i) => (CODES[`Key${l}`] = 44 + i));

const now = () => performance.now();

/** The packs the extension carries, fetched from inside it and checked. */
export async function load(base) {
  await init({ module_or_path: new URL("pkg/ki_osk_wasm_bg.wasm", base) });
  const data = new Data(await (await fetch(new URL("release.json", base))).text());
  const served = await (await fetch(new URL("packs/served.json", base))).json();
  for (const f of JSON.parse(data.fetches(JSON.stringify(served)))) {
    const r = await fetch(new URL(`packs/${f.asset}`, base));
    data.add(f.asset, new Uint8Array(await r.arrayBuffer()));
  }
  return data;
}

export class Ime {
  /** `api`: chrome.input.ime; `data`: the packs, once loaded (a promise). */
  constructor(api, data) {
    this.api = api;
    this.data = data;
    this.keyboards = new Map();
    this.engineID = null;
    this.contextID = null;
    this.kb = null;
    /** Keys whose keydown was taken: their keyup is too. */
    this.taken = new Set();
  }

  async activate(engineID) {
    this.engineID = engineID;
    if (!this.keyboards.has(engineID)) {
      const layout = layoutOf(engineID);
      // A physical keyboard's: two spaces are two there.
      const settings = { layouts: [layout], layout, autoCapitalize: false, glide: false, doubleSpaceFullStop: false };
      const kb = new Keyboard(await this.data, JSON.stringify(settings), now());
      // No keyboard on screen, but a strip to pick from: a surface for it.
      kb.resize(600, kb.height(), now());
      this.keyboards.set(engineID, kb);
    }
    this.kb = this.keyboards.get(engineID);
  }

  deactivate() {
    this.engineID = null;
    this.kb = null;
  }

  focus(context) {
    this.contextID = context.contextID;
    if (!this.kb) return;
    const kind = context.type ?? "text";
    this.run(this.kb.focus(JSON.stringify({ kind, sensitive: kind === "password" }), "", undefined, now()));
  }

  blur(contextID) {
    if (contextID !== this.contextID) return;
    if (this.kb) this.run(this.kb.blur(now()));
    this.contextID = null;
  }

  /** The app's text around the caret: `{text, focus, anchor}`. */
  surrounding(info) {
    if (!this.kb || this.contextID === null) return;
    const at = Math.min(info.focus, info.anchor ?? info.focus);
    const after = info.text.slice(Math.max(info.focus, info.anchor ?? info.focus));
    this.run(this.kb.text(info.text.slice(0, at), after ? String.fromCodePoint(after.codePointAt(0)) : undefined, now()));
  }

  /** A key of the Chromebook's keyboard: whether the input method takes
   * it, or leaves it to the app. */
  keyEvent(e) {
    if (e.type === "keyup") return this.taken.delete(e.code);
    if (!this.kb || this.contextID === null || e.ctrlKey || e.altKey || e.metaKey) return false;
    if (!this.kb.composes()) return false;
    const code = CODES[e.code];
    if (code === undefined) return false;
    const composing = this.kb.composing();
    // Backspace, Enter, space and the digits are the app's when nothing
    // is being composed.
    const editing = code === 14 || code === 28 || code === 57 || (code >= 2 && code <= 11);
    if (!composing && (editing || code === 1 || code === 15)) return false;
    this.run(this.kb.physical(code, Boolean(e.shiftKey), now()));
    this.taken.add(e.code);
    return true;
  }

  /** A candidate clicked: a composer picks it by its number, as its own
   * digit keys do; a suggestion replaces the word it completes. */
  candidateClicked(id) {
    if (!this.kb) return;
    if (this.kb.composing()) this.run(this.kb.key(String(id + 1), now()));
    else this.run(this.kb.pick(id, now()));
  }

  /** Carry out what the engine says, through the input method's API. */
  run(json) {
    const actions = JSON.parse(json);
    const contextID = this.contextID;
    for (const a of actions) {
      if (contextID === null) break;
      switch (a.do) {
        case "commit":
          this.api.commitText({ contextID, text: a.text });
          break;
        case "preedit":
          if (a.text) this.api.setComposition({ contextID, text: a.text, cursor: a.text.length });
          else this.api.clearComposition({ contextID });
          break;
        case "delete":
          this.api.deleteSurroundingText({ engineID: this.engineID, contextID, offset: -a.units, length: a.units });
          break;
        case "setTimer":
          setTimeout(() => this.kb && this.run(this.kb.timer(a.id, now())), a.ms);
          break;
        default:
          break;
      }
    }
    this.candidates();
    return actions;
  }

  /** The candidate window: a composer's candidates, or the words for the
   * app's text. */
  candidates() {
    if (!this.kb || this.contextID === null) return;
    const all = JSON.parse(this.kb.suggestions());
    const shown = all.slice(0, this.kb.composing() ? 9 : 3);
    this.api.setCandidates({
      contextID: this.contextID,
      candidates: shown.map((candidate, id) => ({ candidate, id, label: String(id + 1) })),
    });
    this.api.setCandidateWindowProperties({
      engineID: this.engineID,
      properties: { visible: shown.length > 0, vertical: false, cursorVisible: false, pageSize: Math.max(1, shown.length) },
    });
  }
}
