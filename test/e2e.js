// The keyboard in a browser, end to end: the page's component, its module
// and its packs, typing into a <textarea> by pointer events on the keys
// where the engine's frame says they are. The results go to the runner
// (test/run-e2e.py) that serves this page.

import { createKeyboard } from "../ki-osk.js";

const results = [];
const check = (name, got, want) => results.push({ name, ok: got === want, got, want });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const frames = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));

async function run() {
  const osk = await createKeyboard({
    layouts: ["us", "th", "cn-pinyin", "hi-abc", "hi-latn"],
    layout: "us",
    packs: ["en", "th", "zh-Hans", "hi", "hi-Latn", "rules", "emoji"],
    numberRow: true,
  });
  const ta = document.getElementById("text");
  ta.focus();
  await frames();

  let next = 1;
  const pointer = (type, x, y, id) => {
    const r = osk.root.getBoundingClientRect();
    osk.root.dispatchEvent(
      new PointerEvent(type, { clientX: r.left + x, clientY: r.top + y, pointerId: id, bubbles: true, cancelable: true, isPrimary: true }),
    );
  };
  const key = (label) => {
    const keys = osk.frame().keys;
    const k = keys.find((k) => k.label === label) ?? keys.find((k) => k.label.toLowerCase() === label.toLowerCase());
    if (!k) throw new Error(`no key ${label} in: ${keys.map((k) => k.label).join(" ")}`);
    return k;
  };
  const press = async (x, y) => {
    const id = next++;
    pointer("pointerdown", x, y, id);
    await sleep(30);
    pointer("pointerup", x, y, id);
    await frames();
  };
  const tap = async (label) => {
    const k = key(label);
    await press(k.x + k.w / 2, k.y + k.h / 2);
  };
  const type = async (s) => {
    for (const c of s) await tap(c === " " ? "space" : c);
  };
  const strip = async (word) => {
    const f = osk.frame();
    const c = f.cells.find((c) => c.label === word);
    if (!c) throw new Error(`no ${word} on the strip: ${f.cells.map((c) => c.label).join(" | ")}`);
    await press(c.x + c.w / 2, f.strip / 2);
  };

  await type("hello ");
  check("a word and a space, the field's first letter a capital", ta.value, "Hello ");
  await type("wor");
  check("the strip offers world", osk.frame().cells.some((c) => c.label === "world"), true);
  await strip("world");
  check("a word from the strip, and its space", ta.value, "Hello world ");
  await tap(".");
  check("the strip word's space gives way to the full stop (text rules)", ta.value, "Hello world. ");
  await tap("⌫");
  check("backspace", ta.value, "Hello world.");

  // A finger slid along the space bar moves the caret, a character for its
  // first 30 px and one for every 12 after, and types no space.
  const slide = async (dx, label = "space") => {
    const k = key(label);
    const id = next++;
    const y = k.y + k.h / 2;
    let x = k.x + k.w / 2;
    pointer("pointerdown", x, y, id);
    for (let i = 0; i < Math.abs(dx) / 6; i++) {
      x += 6 * Math.sign(dx);
      pointer("pointermove", x, y, id);
      await sleep(5);
    }
    pointer("pointerup", x, y, id);
    await frames();
  };
  await slide(-54);
  check("a slide along the space bar moves the caret, no space typed", `${ta.value}|${ta.selectionStart}`, "Hello world.|9");
  await slide(54);
  check("a slide back puts it at the end", `${ta.value}|${ta.selectionStart}`, "Hello world.|12");

  // Two quick spaces after a word end its sentence: a full stop, a space,
  // and the next word's capital.
  await type(" ok  ");
  check("two quick spaces after a word: a full stop and a space", ta.value, "Hello world. Ok. ");
  for (let i = 0; i < 5; i++) await tap("⌫");
  check("backspace takes them back", ta.value, "Hello world.");

  // A finger slid left from Backspace deletes the word before the caret;
  // lifted, the strip offers it back, and a tap on it types it back.
  await slide(-36, "⌫");
  check("a slide from backspace deletes a word", ta.value, "Hello ");
  await strip("\u21a9 world.");
  check("the strip's undo chip types it back", ta.value, "Hello world.");

  // A text the page copies: offered on the strip where a word starts, a
  // tap pastes it; a long press on the emoji key opens the clipboard
  // panel, where a tap pastes it again and the letters come back.
  {
    await type(" ");
    const p = document.createElement("p");
    p.textContent = "copied";
    document.body.append(p);
    document.getSelection().selectAllChildren(p);
    p.dispatchEvent(new ClipboardEvent("copy", { bubbles: true }));
    document.getSelection().removeAllRanges();
    p.remove();
    ta.focus();
    await frames();
    check("a text copied is offered on the strip", osk.frame().cells.some((c) => c.label === "\u{1F4CB} copied"), true);
    await strip("\u{1F4CB} copied");
    check("a tap on the chip pastes it", ta.value, "Hello world. copied");
    const k = key("\u263A");
    const id = next++;
    pointer("pointerdown", k.x + k.w / 2, k.y + k.h / 2, id);
    await sleep(800);
    pointer("pointerup", k.x + k.w / 2, k.y + k.h / 2, id);
    await frames();
    check("a long press on the emoji key opens the clipboard panel", osk.frame().keys.some((c) => c.label === "copied"), true);
    await tap("copied");
    check("a tap on a clip pastes it", ta.value, "Hello world. copiedcopied");
    check("and the letters come back", osk.frame().keys.some((c) => c.label === "q"), true);
    await slide(-36, "\u232B");
    await tap("\u232B");
    check("taken back", ta.value, "Hello world.");
  }

  // A word that names an emoji: the emoji on the strip, a tap typing it in
  // place of the word.
  await type(" pizza");
  check("pizza's emoji on the strip", osk.frame().cells.some((c) => c.label === "\u{1F355}"), true);
  await strip("\u{1F355}");
  check("a tap types it in place of the word", ta.value, "Hello world. \u{1F355} ");
  await slide(-36, "\u232B");
  await tap("\u232B");
  check("taken back again", ta.value, "Hello world.");

  // The number row (numberRow): the digits atop the letters.
  check("the number row's digits atop the letters", osk.frame().keys.filter((k) => /^[0-9]$/.test(k.label)).length, 10);
  await tap("7");
  check("a digit from the number row", ta.value, "Hello world.7");
  await tap("\u232B");

  // The editing panel (a long press on the emoji key opens the clipboard
  // panel, whose ✎ leads to it): undo takes back the word typed, redo
  // brings it again, and ◀ with Select on selects.
  {
    await type(" xyz");
    const typed = ta.value;
    const k = key("\u263A");
    const id = next++;
    pointer("pointerdown", k.x + k.w / 2, k.y + k.h / 2, id);
    await sleep(800);
    pointer("pointerup", k.x + k.w / 2, k.y + k.h / 2, id);
    await frames();
    await tap("\u270E Edit");
    check("the editing panel from the clipboard panel's ✎", osk.frame().keys.some((c) => c.label === "\u21B6 Undo"), true);
    await tap("\u21B6 Undo");
    check("undo takes back the word typed", ta.value, "Hello world. ");
    await tap("\u21B7 Redo");
    check("redo brings it again", ta.value, typed);
    await tap("Select");
    await tap("\u25C0");
    await tap("\u25C0");
    check("Select and ◀ twice select two characters", ta.value.slice(ta.selectionStart, ta.selectionEnd), typed.slice(-2));
    await tap("Select");
    await tap("ABC");
    check("ABC brings the letters back", osk.frame().keys.some((c) => c.label.toLowerCase() === "q"), true);
    ta.value = "Hello world.";
    ta.setSelectionRange(12, 12);
    ta.dispatchEvent(new Event("input", { bubbles: true }));
    await frames();
  }

  // A long press on e opens its popup, which stays; a tap on é takes it.
  {
    const k = key("e");
    const id = next++;
    pointer("pointerdown", k.x + k.w / 2, k.y + k.h / 2, id);
    await sleep(800);
    pointer("pointerup", k.x + k.w / 2, k.y + k.h / 2, id);
    await frames();
    const p = osk.frame().popup;
    const e = p?.cells.find((c) => c.label.toLowerCase() === "é");
    check("a long press opens a popup with é", Boolean(e), true);
    if (e) await press(e.x + e.w / 2, e.y + e.h / 2);
    check("a letter from the popup", ta.value.toLowerCase(), "hello world.é");
  }

  // Thai: no spaces between words, none after a strip word.
  osk.setLayout("th");
  await frames();
  await tap("space");
  await type("ต้อ");
  check("Thai's strip offers ต้อง", osk.frame().cells.some((c) => c.label === "ต้อง"), true);
  await strip("ต้อง");
  check("a Thai word from the strip, with no space after it", ta.value.slice(-5), " ต้อง");

  // Pinyin: the letters compose in the field, 你好 replaces them.
  osk.setLayout("cn-pinyin");
  await frames();
  await type("nihao");
  check("Pinyin composes in the field", ta.value.endsWith("nihao"), true);
  check("the strip offers 你好", osk.frame().cells.some((c) => c.label === "你好"), true);
  await strip("你好");
  check("a Pinyin candidate replaces what was composed", ta.value.endsWith("ต้อง你好"), true);

  // Transliteration: Latin letters typed, Hindi composed in the field.
  osk.setLayout("hi-abc");
  await frames();
  await tap("space");
  await type("namas");
  check("the strip offers नमस्ते before it is typed out", osk.frame().cells.some((c) => c.label === "नमस्ते"), true);
  await type("te");
  check("Hindi composes from Latin letters in the field", ta.value.endsWith(" नमस्ते"), true);
  check("the strip offers the letters as typed too", osk.frame().cells.some((c) => c.label === "namaste"), true);
  await tap("space");
  check("Space takes the reading and a space", ta.value.endsWith("你好 नमस्ते "), true);
  // An English word typed as English spells it, read as Hindi writes it
  // (the pack's translit/hi.english.txt).
  await type("college");
  check("an English word composes as Hindi writes it", ta.value.endsWith(" कॉलेज"), true);
  await tap("space");

  // Hinglish: Hindi typed in Latin letters, and suggested so.
  osk.setLayout("hi-latn");
  await frames();
  await type("ky");
  check("Hinglish's strip offers kya", osk.frame().cells.some((c) => c.label === "kya"), true);
  await strip("kya");
  check("a Hinglish word from the strip, and its space", ta.value.endsWith("नमस्ते कॉलेज kya "), true);
}

let error = null;
try {
  await run();
} catch (e) {
  error = `${e.message ?? e}`;
}
await fetch("/result", { method: "POST", body: JSON.stringify({ results, error }) });
document.getElementById("done").textContent = error ?? "done";
