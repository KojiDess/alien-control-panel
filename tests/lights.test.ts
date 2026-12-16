import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import type { DeviceView, LightInfo, LightingSetting, Settings } from "../src/types.ts";
import { frameColors, lightOrder } from "../src/effects.ts";
import { firstAnswers, flashView, isBackLight, lightListText, roleOf, setupResult, steadyAnyway, suggestNames, zoneOrder, type Answers } from "../src/lights.ts";
import { editMeta, mappedDevice, resolveDevice, saveSetup, unmappedDevice } from "../src/mock-lights.ts";

const settings = () => ({ light_meta: {}, extra_lights: {}, light_setup_done: [] }) as unknown as Settings;
const light = (id: number, name: string, more: Partial<LightInfo> = {}): LightInfo => ({ id, name, keyboard: false, ...more });
const answers = (roles: Answers[number]["role"][]): Answers => Object.fromEntries(roles.map((role, i) => [i, { role, side: null }]));

for (const c of JSON.parse(readFileSync(new URL("./light-order.json", import.meta.url), "utf8")))
  test(`order, shared with the engine: ${c.name}`, () => assert.deepEqual(lightOrder(c.devices), c.order));

for (const c of JSON.parse(readFileSync(new URL("./light-power.json", import.meta.url), "utf8")))
  test(`power, shared with the engine: ${c.name}`, () => {
    const s = settings();
    s.light_setup_done.push("d");
    s.light_meta["d/0"] = { name: c.typed ?? null, keyboard: null, role: c.role ?? null };
    const d = resolveDevice({ ...mappedDevice(), key: "d", mapped: c.mapped, lights: [light(0, c.base)] }, s, null);
    assert.equal(d.lights[0].power, c.power);
    assert.equal(d.lights[0].steady, c.steady);
    assert.equal(lightOrder([d]).length, c.steady ? 0 : 1);
  });

test("the review says why a light stays steady whatever the answer", () => {
  const view = (typed: string | null) => {
    const s = settings();
    s.light_meta["187c:0550/2"] = { name: typed, keyboard: null };
    return resolveDevice(mappedDevice(), s, null).lights[2];
  };
  assert.equal(steadyAnyway(view(null), "other", "Light 3"), "map");
  assert.equal(steadyAnyway(view("Corner"), "keyboard", "Corner"), "map");
  assert.equal(steadyAnyway(view(null), "power", "Power button"), null);
  assert.equal(steadyAnyway(view(null), "none", "Light 3"), null, "hidden, so there is nothing to say");
  assert.equal(steadyAnyway(light(1, "Light 2"), "back", "Power strip"), "name");
  assert.equal(steadyAnyway(light(1, "Light 2"), "back", "Back left"), null);
});

test("back lighting goes by role, else by name", () => {
  assert.ok(isBackLight(light(0, "Light 1", { role: "back" })));
  assert.ok(isBackLight(light(0, "Light 1", { role: "head" })));
  assert.ok(!isBackLight(light(0, "Back left", { role: "other" })));
  assert.ok(isBackLight(light(0, "Rear strip")));
  assert.ok(!isBackLight(light(0, "Back row", { keyboard: true })));
});

test("the mapped model starts the setup with what its map says", () => {
  const d = resolveDevice(mappedDevice(), settings(), null);
  assert.deepEqual(d.lights.map(roleOf), ["back", "back", "power", "head", "keyboard", "keyboard", "keyboard", "keyboard"]);
  const a = firstAnswers(d.lights);
  const order = zoneOrder(d.lights, a, []);
  const names = suggestNames(d.lights, a, order);
  assert.deepEqual(Object.values(names), d.lights.map((l) => l.name), "skipping everything renames nothing");
  assert.ok(setupResult(d.lights, a, order, names).every((l) => l.name === null));
});

test("names follow the answers and the order of the zones", () => {
  const lights = Array.from({ length: 7 }, (_, i) => light(i, `Light ${i + 1}`));
  const a = answers(["head", "keyboard", "power", "none", "keyboard", "back", null]);
  a[5].side = "left";
  const order = [4, 1];
  const names = suggestNames(lights, a, order);
  assert.deepEqual(Object.values(names), ["Alien head", "Keyboard right", "Power button", "Light 4", "Keyboard left", "Back left", "Light 7"]);
  const r = setupResult(lights, a, order, names);
  assert.deepEqual(r[1], { id: 1, role: "keyboard", name: "Keyboard right", position: 1 });
  assert.deepEqual(r[3], { id: 3, role: "none", name: null, position: null });
  assert.deepEqual(r[6], { id: 6, role: null, name: null, position: null });
});

test("a typed name is kept, a name the app gave is replaced", () => {
  const lights = [light(0, "My glow"), light(1, "Keyboard left"), light(2, "Alien head")];
  assert.deepEqual(Object.values(suggestNames(lights, answers(["back", "power", "other"]), [])), ["My glow", "Power button", "Light 3"]);
});

test("names don't repeat", () => {
  const lights = [0, 1, 2].map((i) => light(i, `Light ${i + 1}`));
  assert.deepEqual(Object.values(suggestNames(lights, answers(["back", "back", "back"]), [])), ["Back light", "Back light 2", "Back light 3"]);
});

test("zones keep the chosen order when answers change", () => {
  const lights = [light(0, "a", { position: 1 }), light(1, "b", { position: 0 }), light(2, "c")];
  const a = answers(["keyboard", "keyboard", "keyboard"]);
  assert.deepEqual(zoneOrder(lights, a, []), [1, 0, 2], "saved places first");
  assert.deepEqual(zoneOrder(lights, a, [2, 0]), [2, 0, 1]);
  assert.deepEqual(zoneOrder(lights, answers(["back", "keyboard", "keyboard"]), [2, 0, 1]), [2, 1]);
});

test("the light list holds the model, the device and the lights, nothing more", () => {
  const d: DeviceView = {
    ...unmappedDevice(),
    lights: [light(1, "Keyboard left", { keyboard: true, role: "keyboard", position: 0 }), light(2, "Power button", { role: "power" })],
    hidden: [light(0, "Light 1", { role: "none" })],
  };
  assert.equal(lightListText("Alienware m17 R4", d), "Alienware m17 R4\n187c:0551, AlienFX v4\n0: none\n1: keyboard 1, Keyboard left\n2: power, Power button");
});

test("simulator: effects wait for the setup, then leave out unidentified lights and the power button", () => {
  const s = settings();
  const view = () => resolveDevice(unmappedDevice(), s, null);
  assert.ok(view().needs_setup);
  const wave: LightingSetting = { brightness: 100, colors: { "187c:0551/2": "#ff0000" }, effect: { kind: "wave", speed: "medium", color2: null } };
  assert.deepEqual(frameColors(wave, lightOrder([view()]), 700), wave.colors, "static colors only");
  const lights = view().lights;
  const a = answers(["head", "keyboard", "power", "none", "keyboard", "keyboard", "back", null]);
  saveSetup(s, "187c:0551", setupResult(lights, a, [4, 5, 1], suggestNames(lights, a, [4, 5, 1])));
  assert.ok(!view().needs_setup);
  assert.deepEqual(lightOrder([view()]), [4, 5, 1, 0, 6].map((id) => `187c:0551/${id}`));
  assert.deepEqual(view().hidden.map((l) => l.id), [3]);
});

test("simulator: renaming keeps the role, the keyboard switch changes it", () => {
  const old = { name: "A", keyboard: true, role: "keyboard", position: 2 } as const;
  assert.deepEqual(editMeta(old, { name: "B", keyboard: true }), { ...old, name: "B" });
  assert.equal(editMeta(old, { name: "A", keyboard: false }).role, "other");
  assert.equal(editMeta({ name: null, keyboard: false, role: "power" }, { name: null, keyboard: true }).role, "power");
});

test("a flash shows one white light where it really is", () => {
  const d = resolveDevice(unmappedDevice(), settings(), 2);
  const v = flashView([d])!;
  assert.deepEqual(v.colors, { "187c:0551/2": "#ffffff" });
  assert.equal(v.devices[0].lights.find((l) => l.id === 2)?.name, "Power button");
  assert.equal(flashView([{ ...d, flashing: null }]), null);
});
