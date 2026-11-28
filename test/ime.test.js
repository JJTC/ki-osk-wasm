// The ChromeOS input method (chromeos/ime.js) against a stand-in for
// chrome.input.ime: what the app's field would hold after the calls it
// makes. Run after ./build.sh: bun test test/ime.test.js

import { expect, test } from "bun:test";

const dir = new URL("../dist/chromeos/", import.meta.url);
const { default: init } = await import(new URL("pkg/ki_osk_wasm.js", dir).href);
const { Ime, load } = await import(new URL("ime.js", dir).href);
await init({ module_or_path: await Bun.file(new URL("pkg/ki_osk_wasm_bg.wasm", dir)).arrayBuffer() });
const data = load(dir);

/** chrome.input.ime, recording its calls, and the field they make. */
function app(text = "") {
  const field = { text, composition: "" };
  const calls = [];
  const api = new Proxy(
    {},
    {
      get: (_, name) => (arg) => {
        calls.push([name, arg]);
        if (name === "commitText") {
          field.text += arg.text;
          field.composition = "";
        } else if (name === "setComposition") field.composition = arg.text;
        else if (name === "clearComposition") field.composition = "";
        else if (name === "deleteSurroundingText") field.text = field.text.slice(0, field.text.length + arg.offset);
      },
    },
  );
  const candidates = () => calls.filter(([n]) => n === "setCandidates").at(-1)?.[1].candidates.map((c) => c.candidate) ?? [];
  return { api, calls, field, candidates };
}

const down = (code, shiftKey = false) => ({ type: "keydown", code, key: "", shiftKey });

test("Pinyin: a Chromebook's keys compose, and a candidate is committed", async () => {
  const { api, field, candidates } = app();
  const ime = new Ime(api, data);
  await ime.activate("ki-osk-cn-pinyin");
  ime.focus({ contextID: 7, type: "text" });
  for (const c of "nihao") expect(ime.keyEvent(down(`Key${c.toUpperCase()}`))).toBe(true);
  expect(field.composition.replace(/[\s']/g, "")).toBe("nihao");
  expect(candidates()).toContain("你好");
  ime.candidateClicked(candidates().indexOf("你好"));
  expect(field).toEqual({ text: "你好", composition: "" });
  // Nothing composed: space, Enter, Backspace and digits are the app's.
  for (const code of ["Space", "Enter", "Backspace", "Digit1"]) expect(ime.keyEvent(down(code))).toBe(false);
});

test("Pinyin: space commits the first candidate, as the composer's own key", async () => {
  const { api, field } = app();
  const ime = new Ime(api, data);
  await ime.activate("ki-osk-cn-pinyin");
  ime.focus({ contextID: 1, type: "text" });
  for (const c of "zhongguo") ime.keyEvent(down(`Key${c.toUpperCase()}`));
  expect(ime.keyEvent(down("Space"))).toBe(true);
  expect(field.text).toBe("中国");
});

test("Hindi from Latin letters: the keys compose, space commits the word", async () => {
  const { api, field, candidates } = app();
  const ime = new Ime(api, data);
  await ime.activate("ki-osk-hi-abc");
  ime.focus({ contextID: 5, type: "text" });
  for (const c of "namaste") expect(ime.keyEvent(down(`Key${c.toUpperCase()}`))).toBe(true);
  expect(field.composition).toBe("नमस्ते");
  // The readings, then the letters as typed, for a word to stay in Latin.
  expect(candidates()).toContain("namaste");
  expect(ime.keyEvent(down("Space"))).toBe(true);
  expect(field).toEqual({ text: "नमस्ते ", composition: "" });
});

test("Hindi from Latin letters: an English word as Hindi writes it", async () => {
  const { api, field } = app();
  const ime = new Ime(api, data);
  await ime.activate("ki-osk-hi-abc");
  ime.focus({ contextID: 9, type: "text" });
  // Typed as English spells it, which Hindi's table alone does not read so.
  for (const c of "college") expect(ime.keyEvent(down(`Key${c.toUpperCase()}`))).toBe(true);
  expect(field.composition).toBe("कॉलेज");
});

test("Hangul: keys read as the layout's jamo, composed into a syllable", async () => {
  const { api, field } = app();
  const ime = new Ime(api, data);
  await ime.activate("ki-osk-kr-2set");
  ime.focus({ contextID: 2, type: "text" });
  // ㅎ ㅏ ㄴ on the 2-set layout's G, K, S keys.
  for (const code of ["KeyG", "KeyK", "KeyS"]) expect(ime.keyEvent(down(code))).toBe(true);
  expect(field.composition + field.text).toBe("한");
});

test("English: the app's text gets suggestions, and one completes its word", async () => {
  const { api, field, candidates } = app("Th");
  const ime = new Ime(api, data);
  await ime.activate("ki-osk-us");
  ime.focus({ contextID: 3, type: "text" });
  // Every key is the app's: no composer.
  expect(ime.keyEvent(down("KeyE"))).toBe(false);
  ime.surrounding({ text: "Th", focus: 2, anchor: 2 });
  expect(candidates()).toContain("The");
  ime.candidateClicked(candidates().indexOf("The"));
  expect(field.text).toBe("The ");
});
