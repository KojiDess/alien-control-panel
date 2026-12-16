import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import type { Chord, Settings } from "../src/types.ts";
import { brightnessProblem, chordProblem } from "../src/shortcuts.ts";

const settings = (shortcuts: Record<string, Chord> = {}) => ({ brightness_key: 0x81, shortcuts }) as unknown as Settings;
const chord = (c: Partial<Chord>): Chord => ({ vk: 0, ctrl: false, alt: false, shift: false, win: false, ...c });
const label = (id: string) => id;

for (const c of JSON.parse(readFileSync(new URL("./chords.json", import.meta.url), "utf8")))
  test(`keys, shared with the engine: ${c.name}`, () => {
    const s = settings();
    assert.equal(chordProblem(s, "gmode", chord(c.chord), c.name, label) === null, c.shortcut, "shortcut");
    assert.equal(brightnessProblem(s, chord(c.chord), c.name, label) === null, c.brightness, "brightness key");
  });

test("a key has one job", () => {
  const s = settings({ gmode: chord({ vk: 0x78 }), fans_bios: chord({ vk: 0x79, ctrl: true }) });
  assert.match(chordProblem(s, "theme_next", chord({ vk: 0x78 }), "F9", label)!, /already used by gmode/);
  assert.match(brightnessProblem(s, chord({ vk: 0x78 }), "F9", label)!, /already used by gmode/);
  assert.equal(brightnessProblem(s, chord({ vk: 0x79 }), "F10", label), null);
});
