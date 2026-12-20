import assert from "node:assert/strict";
import { test } from "node:test";

import { checkNote, rateLine, ratesOf, readContest, saveContest, scoreLine, setupFrom } from "./contest.ts";
import { previewBackend } from "./preview.ts";

function memory() {
  const map = new Map<string, string>();
  return {
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => void map.set(k, v),
    removeItem: (k: string) => void map.delete(k),
  };
}

test("the form refuses a setup the logbook could not use", () => {
  const form = { id: " test-sprint ", points: "2", multiplier: "state" as const, since: "2026-12-20" };
  assert.deepEqual(setupFrom(form), { id: "TEST-SPRINT", points: 2, multiplier: "state", since: "2026-12-20", offMinutes: null });
  assert.equal((setupFrom({ ...form, offMinutes: "30" }) as { offMinutes: number }).offMinutes, 30);
  assert.match(setupFrom({ ...form, offMinutes: "half" }) as string, /whole minutes/);
  assert.match(setupFrom({ ...form, id: "" }) as string, /Name the contest/);
  assert.match(setupFrom({ ...form, id: "ARRL SS" }) as string, /without spaces/);
  assert.match(setupFrom({ ...form, points: "1.5" }) as string, /whole number/);
  assert.match(setupFrom({ ...form, since: "Dec 20" }) as string, /not a date/);
  assert.equal((setupFrom({ ...form, since: "" }) as { since: string | null }).since, null);
});

test("the setup survives a restart and a stop forgets it", () => {
  const store = memory();
  assert.equal(readContest(store), null);
  saveContest(store, { id: "TEST-SPRINT", points: 2, multiplier: "grid", since: null });
  assert.equal(readContest(store)?.multiplier, "grid");
  store.setItem("fathomlogger.contest", "{broken");
  assert.equal(readContest(store), null);
  saveContest(store, null);
  assert.equal(readContest(store), null);
});

test("the readouts say what the score is made of", () => {
  const view = { qsos: 12, dupes: 1, points: 24, multipliers: 8, total: 192 };
  assert.equal(scoreLine("TEST", view, "state"), "TEST · 12 contacts (+1 dupe) · 24 pts × 8 = 192");
  assert.equal(scoreLine("TEST", { ...view, dupes: 0, total: 24 }, "none"), "TEST · 12 contacts · 24 pts");
  assert.equal(checkNote({ points: 1, newMultiplier: true }), "+1 pt, new multiplier");
  assert.equal(checkNote({ points: 0, newMultiplier: false }), "+0 pts");
});

test("the preview scores a contest and keeps its dupes for the whole session", async () => {
  const backend = previewBackend(() => new Date("2026-12-20T19:44:00Z"));
  const setup = { id: "TEST", points: 2, multiplier: "state" as const, since: null };
  const line = {
    call: "K1ABC", rstSent: "599", rstRcvd: "599", exchangeSent: "1", exchangeRcvd: "MA",
    comment: "", theirRef: "", myRef: "", freqHz: 14_025_000, mode: "CW",
  };
  const first = await backend.check(line, setup);
  assert.deepEqual(first.contest, { points: 2, newMultiplier: true });
  assert.equal((await backend.log(line, false, setup)).kind, "saved");
  assert.equal((await backend.log({ ...line, call: "W1AMXY" }, false, setup)).kind, "saved");
  // The same call, band and mode is a dupe for the rest of the contest.
  assert.equal((await backend.check(line, setup)).dupe?.call, "K1ABC");
  const { rates, ...score } = await backend.contestScore(setup);
  assert.deepEqual(score, { qsos: 2, dupes: 0, points: 4, multipliers: 1, total: 4 });
  assert.equal(rates.last10, 2);
  assert.equal(rates.onMinutes, null, "no off-time rule was set");
});

test("the preview's rates agree with a hand count", () => {
  const row = (time: string, band: string) => ({ date: "2026-12-17", time, band });
  const rows = [row("1902", "40M"), row("1800", "20M"), row("1805", "20M"), row("1810", "20M"), row("1900", "40M"), row("1904", "20M"), row("1955", "20M")];
  const r = ratesOf(rows, new Date("2026-12-17T19:59:00Z"), 30);
  assert.deepEqual(
    { ...r, byHour: r.byHour.map((h) => `${h.hour}:${h.qsos}`) },
    { last10: 1, last60: 4, byHour: ["2026-12-17 18:3", "2026-12-17 19:4"], onMinutes: 14, offPeriods: 2, bandChanges: 2 },
  );
  assert.equal(rateLine(r), "1 in 10 min · 4 in 60 min · on 0h14, 2 breaks · 2 band changes");
  assert.equal(ratesOf(rows, new Date("2026-12-17T19:59:00Z"), null).onMinutes, null);
});
