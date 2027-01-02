import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync } from "node:fs";

import { claimedBonus, exchangeToSend, planLine, serialOn, nextRunning, NO_CLAIMS, wholeDefinition, bandLimitNote, checkNote, definitionNote, multiplied, rateLine, ratesOf, readContest, saveContest, scoreLine, setupFrom } from "./contest.ts";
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
  assert.deepEqual(setupFrom(form), { id: "TEST-SPRINT", points: 2, multiplier: "state", since: "2026-12-20", offMinutes: null, definition: null, until: null, claims: NO_CLAIMS, sentExchange: "", goal: null });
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

test("a loaded definition survives a restart and says how it scores", () => {
  const store = memory();
  const definition = JSON.parse(readFileSync(new URL("../docs/contests/example-qso-party.json", import.meta.url), "utf8"));
  // The window fills the defaults the file leaves out.
  const full = wholeDefinition(definition);
  saveContest(store, { id: full.id, points: 1, multiplier: "none", since: null, definition: full });
  const back = readContest(store)!;
  assert.equal(back.definition?.id, "EXAMPLE-QP");
  assert.ok(multiplied(back));
  assert.equal(definitionNote(full), "Example QSO party · CW 2, DG 2, else 1 pt · county per band · dupe per band · rover");
  const sprint = { ...full, name: null, id: "EXAMPLE-SPRINT", points: {}, multipliers: [], dupe: "contest" as const, rover: false };
  assert.equal(definitionNote(sprint), "EXAMPLE-SPRINT · 1 pt · no multiplier · one contact per station");
  assert.ok(!multiplied({ ...back, definition: sprint }));
  const limited = JSON.parse(readFileSync(new URL("../docs/contests/example-sprint.json", import.meta.url), "utf8")).bandChanges;
  const ruled = { ...sprint, bandChanges: limited.map((l: object) => ({ perHour: null, minutesOnBand: null, ...l })) };
  assert.equal(bandLimitNote(ruled, "single-op"), "10 min on a band before changing");
  assert.equal(bandLimitNote(ruled, "MULTI-OP"), "8 band changes an hour");
  assert.equal(bandLimitNote(ruled, null), null);
  // A definition saved before band limits existed reads with none.
  store.setItem("fathomlogger.contest", JSON.stringify({ ...back, category: "SINGLE-OP", definition: { ...full, bandChanges: undefined } }));
  assert.deepEqual(readContest(store)?.definition?.bandChanges, []);
  assert.equal(readContest(store)?.category, "SINGLE-OP");
  store.setItem("fathomlogger.contest", JSON.stringify({ ...back, definition: { id: "X" } }));
  assert.equal(readContest(store)?.definition, null);
});

test("the readouts say what the score is made of", () => {
  const view = { qsos: 12, dupes: 1, points: 24, multipliers: 8, total: 192 };
  assert.equal(scoreLine("TEST", view, true), "TEST · 12 contacts (+1 dupe) · 24 pts × 8 = 192");
  assert.equal(scoreLine("TEST", { ...view, dupes: 0, total: 24 }, false), "TEST · 12 contacts · 24 pts");
  assert.equal(checkNote({ points: 1, newMultiplier: true }), "+1 pt, new multiplier");
  assert.equal(checkNote({ points: 0, newMultiplier: false }), "+0 pts");
  assert.equal(checkNote({ points: 1, newMultiplier: false, bandChange: "band change 9 in the 1900 hour; the limit is 8" }), "+1 pt · band change 9 in the 1900 hour; the limit is 8");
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
  assert.deepEqual(score, { qsos: 2, dupes: 0, points: 4, multipliers: 1, total: 4, byBand: [{ band: "20M", qsos: 2, points: 4, multipliers: 1 }] });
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

const builtin = (name: string) => wholeDefinition(JSON.parse(readFileSync(new URL(`../crates/fathomlogger-core/contests/${name}.json`, import.meta.url), "utf8")));

test("each contest finds its published dates", () => {
  const next = (name: string, day: string) => nextRunning(builtin(name).dates, Date.parse(`${day}T00:00:00Z`));
  // The dates printed in the sponsors' rules for 2026 and 2027.
  assert.deepEqual(next("arrl-field-day", "2026-06-01"), { since: "2026-06-27T18:00", until: "2026-06-28T21:00" });
  assert.deepEqual(next("winter-field-day", "2026-12-25"), { since: "2027-01-23T16:00", until: "2027-01-24T22:00" });
  assert.deepEqual(next("naqp-cw", "2026-12-25"), { since: "2027-01-09T18:00", until: "2027-01-10T06:00" });
  assert.equal(next("naqp-cw", "2027-02-01")?.since, "2027-08-07T18:00");
  assert.equal(next("naqp-ssb", "2026-12-25")?.since, "2027-01-16T18:00");
  assert.equal(next("naqp-ssb", "2027-02-01")?.since, "2027-08-21T18:00");
  assert.equal(next("naqp-rtty", "2026-12-25")?.since, "2027-02-27T18:00");
  assert.equal(next("naqp-rtty", "2027-04-01")?.since, "2027-07-17T18:00");
  // 31 October 2026 is a Saturday, but its Sunday is in November.
  assert.deepEqual(next("cq-ww-ssb", "2026-10-01"), { since: "2026-10-24T00:00", until: "2026-10-26T00:00" });
  assert.equal(next("cq-ww-cw", "2026-10-01")?.since, "2026-11-28T00:00");
  assert.deepEqual(next("cq-wpx-ssb", "2026-03-01"), { since: "2026-03-28T00:00", until: "2026-03-30T00:00" });
  assert.equal(next("cq-wpx-cw", "2026-05-01")?.since, "2026-05-30T00:00");
  assert.equal(next("cq-wpx-ssb", "2026-12-25")?.since, "2027-03-27T00:00");
  // The log of a contest that has just ended still needs work.
  assert.equal(next("cq-ww-cw", "2026-12-05")?.since, "2026-11-28T00:00");
  assert.equal(next("cq-ww-cw", "2026-12-20")?.since, "2027-11-27T00:00");
  assert.equal(nextRunning([], 0), null);
  // The Friday before the first Saturday of December, and announced days.
  assert.deepEqual(next("arrl-160", "2027-11-01"), { since: "2027-12-03T22:00", until: "2027-12-05T16:00" });
  assert.deepEqual(next("arrl-rr-cw", "2027-11-01"), { since: "2027-12-19T18:00", until: "2027-12-20T00:00" });
  assert.deepEqual(next("na-sprint-ssb", "2027-04-10"), { since: "2027-11-14T00:00", until: "2027-11-14T04:00" });
  assert.equal(next("cq-160-cw", "2026-03-01"), null);
  assert.deepEqual(nextRunning([{ month: 7, day: 1, start: "0000", hours: 24 }], Date.parse("2027-01-01")), { since: "2027-07-01T00:00", until: "2027-07-02T00:00" });
  // Held each week or month: the one going on, or else the next.
  const at = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(at("cwops-cwt", "2027-01-06T13:30"), { since: "2027-01-06T13:00", until: "2027-01-06T14:00" });
  assert.equal(at("cwops-cwt", "2027-01-06T14:00")?.since, "2027-01-06T19:00");
  assert.equal(at("cwops-cwt", "2027-01-07T12:00")?.since, "2027-01-13T13:00");
  assert.deepEqual(at("nccc-sprint-cw", "2027-01-06T00:00"), { since: "2027-01-08T02:30", until: "2027-01-08T03:00" });
  assert.deepEqual(at("skcc-wes", "2027-01-02T00:00"), { since: "2027-01-09T12:00", until: "2027-01-11T00:00" });
  assert.equal(at("skcc-skse", "2027-03-10T00:00")?.since, "2027-04-01T19:00");
  assert.equal(at("darc-ft4", "2027-01-01T00:00")?.until, "2027-02-09T20:30");
  // The days the sponsors name for 2026 and 2027.
  assert.deepEqual(at("darc-10", "2026-12-25T00:00"), { since: "2027-01-10T09:00", until: "2027-01-10T11:00" });
  assert.deepEqual(at("darc-wag", "2026-10-01T00:00"), { since: "2026-10-17T15:00", until: "2026-10-18T15:00" });
  assert.equal(at("jidx-cw", "2027-03-01T00:00")?.since, "2027-04-10T07:00");
  assert.deepEqual(at("bartg-rtty", "2027-01-01T00:00"), { since: "2027-03-20T02:00", until: "2027-03-22T02:00" });
  assert.equal(at("bartg-sprint75", "2027-01-01T00:00")?.since, "2027-04-25T17:00");
  assert.equal(at("bartg-sprint-psk63", "2027-01-01T00:00")?.since, "2027-09-19T17:00");
  assert.equal(at("ha-dx", "2027-01-01T00:00")?.since, "2027-01-16T12:00");
  assert.equal(at("ok-om-dx-cw", "2026-11-01T00:00")?.since, "2026-11-14T12:00");
  assert.equal(at("9a-dx", "2026-12-01T00:00")?.since, "2026-12-19T14:00");
  assert.equal(at("sartg-rtty", "2026-08-01T00:00")?.since, "2026-08-15T00:00");
  assert.equal(at("ea-majestad-ssb", "2026-06-01T00:00")?.since, "2026-06-27T12:00");
  assert.deepEqual(at("nrau-baltic-cw", "2027-01-01T00:00"), { since: "2027-01-10T08:30", until: "2027-01-10T10:30" });
  assert.equal(at("k1usn-sso", "2026-09-01T00:00")?.since, "2026-09-11T20:00");
  assert.deepEqual(at("raem", "2026-12-26T00:00"), { since: "2026-12-27T00:00", until: "2026-12-27T12:00" });
  assert.deepEqual(at("mwc", "2026-12-26T00:00"), { since: "2026-12-28T16:30", until: "2026-12-28T17:30" });
  assert.equal(at("yb-dx-ssb", "2027-01-01T00:00")?.since, "2027-01-09T00:00");
  assert.equal(at("yb-dx-ssb", "2029-01-01T00:00")?.since, "2029-01-13T00:00");
  assert.equal(at("yb-dx-rtty", "2027-03-01T00:00")?.since, "2027-03-13T00:00");
  assert.equal(at("rep-portugal-day-hf", "2027-06-01T00:00")?.since, "2027-06-12T12:00");
  assert.deepEqual(at("labre-dx", "2026-07-01T00:00"), { since: "2026-07-18T00:00", until: "2026-07-20T00:00" });
  assert.deepEqual(at("sangster-shield", "2027-05-01T00:00"), { since: "2027-05-15T08:00", until: "2027-05-15T11:00" });
  assert.equal(at("nzart-memorial", "2027-06-20T00:00")?.since, "2027-07-03T08:00");
  assert.deepEqual(at("wia-harry-angel", "2027-04-20T00:00"), { since: "2027-05-01T10:00", until: "2027-05-01T11:46" });
  assert.deepEqual(at("usi-qso-party", "2026-08-01T00:00"), { since: "2026-08-29T12:00", until: "2026-08-30T03:00" });
  assert.deepEqual(at("yota", "2026-12-26T00:00"), { since: "2026-12-28T10:00", until: "2026-12-28T22:00" });
  assert.deepEqual(at("eucw-160m", "2026-12-26T00:00"), { since: "2027-01-02T20:00", until: "2027-01-03T07:00" });
  assert.equal(at("eudx", "2027-01-01T00:00")?.since, "2027-02-06T12:00");
  assert.deepEqual(at("pacc", "2027-02-01T00:00"), { since: "2027-02-13T12:00", until: "2027-02-14T12:00" });
  assert.deepEqual(at("rdxc", "2027-03-01T00:00"), { since: "2027-03-20T12:00", until: "2027-03-21T12:00" });
  assert.deepEqual(at("uft-qrp", "2026-06-01T00:00"), { since: "2026-06-27T06:00", until: "2026-06-27T17:00" });
  assert.equal(at("ap-sprint-cw", "2027-02-01T00:00")?.since, "2027-02-13T11:00");
  assert.equal(at("ap-sprint-ssb", "2027-06-01T00:00")?.since, "2027-06-12T11:00");
  assert.equal(at("trc-dx", "2026-10-01T00:00")?.since, "2026-10-03T06:00");
  assert.equal(at("trc-digi", "2026-12-01T00:00")?.since, "2026-12-12T06:00");
  assert.equal(at("africa-dx", "2027-03-01T00:00")?.since, "2027-03-27T12:00");
  assert.equal(at("eu-hf", "2026-07-26T00:00")?.since, "2026-08-01T12:00");
  assert.equal(at("sa10m", "2026-03-01T00:00")?.since, "2026-03-14T12:00");
  assert.equal(at("baltic-contest", "2026-05-01T00:00")?.since, "2026-05-16T21:00");
  assert.deepEqual(at("awt", "2026-12-26T00:00"), { since: "2026-12-30T11:45", until: "2026-12-30T13:00" });
  assert.equal(at("uba-psk63", "2027-01-01T00:00")?.since, "2027-01-09T12:00");
  // The days on the calendar of the RSGB for 2027.
  assert.deepEqual(at("rsgb-afs-cw", "2026-12-26T00:00"), { since: "2027-01-02T13:00", until: "2027-01-02T17:00" });
  assert.equal(at("rsgb-afs-ssb", "2026-12-26T00:00")?.since, "2027-01-16T13:00");
  assert.equal(at("rsgb-ft4", "2026-12-26T00:00")?.since, "2027-01-25T20:00");
  assert.deepEqual(at("rsgb-80m-cc-ssb", "2027-01-20T00:00"), { since: "2027-02-01T20:00", until: "2027-02-01T21:30" });
  assert.equal(at("rsgb-160-1st", "2027-02-01T00:00")?.since, "2027-02-13T20:00");
  assert.deepEqual(at("rsgb-commonwealth", "2027-03-01T00:00"), { since: "2027-03-13T10:00", until: "2027-03-14T10:00" });
  assert.deepEqual(at("rsgb-iota", "2027-07-01T00:00"), { since: "2027-07-24T12:00", until: "2027-07-25T12:00" });
  assert.deepEqual(at("rsgb-nfd", "2027-06-01T00:00"), { since: "2027-06-05T15:00", until: "2027-06-06T15:00" });
  assert.deepEqual(at("boanc", "2026-12-26T00:00"), { since: "2026-12-31T09:00", until: "2027-01-01T00:00" });
  assert.deepEqual(at("old-new-year", "2026-12-26T00:00"), { since: "2027-01-09T05:00", until: "2027-01-09T09:00" });
  assert.deepEqual(at("pdc", "2026-12-26T00:00"), { since: "2027-01-16T12:00", until: "2027-01-17T12:00" });
  assert.equal(at("pcc", "2027-01-01T00:00")?.since, "2027-12-04T12:00");
  assert.equal(at("psc", "2027-01-01T00:00")?.since, "2027-11-06T12:00");
  assert.deepEqual(at("ntc-qp", "2027-01-01T00:00"), { since: "2027-01-21T19:00", until: "2027-01-21T20:00" });
  assert.equal(at("ntc-qp", "2027-05-01T00:00")?.since, "2027-05-20T19:00");
  assert.deepEqual(at("ntc-ap", "2027-01-01T00:00"), { since: "2027-01-31T19:00", until: "2027-01-31T21:00" });
  assert.deepEqual(at("rf-cup-ssb", "2027-01-01T00:00"), { since: "2027-01-02T13:00", until: "2027-01-03T08:00" });
  assert.deepEqual(at("mcd", "2027-01-01T00:00"), { since: "2027-01-02T07:00", until: "2027-01-02T21:00" });
  assert.equal(at("ft8-activity-70cm", "2027-01-01T00:00")?.since, "2027-01-13T17:00");
  assert.equal(at("popov-memorial", "2026-01-01T00:00")?.since, "2026-03-21T05:00");
  assert.equal(at("rcc-cup", "2026-01-01T00:00")?.since, "2026-05-02T03:00");
  assert.deepEqual(at("tisza-cup", "2026-01-01T00:00"), { since: "2026-06-06T00:00", until: "2026-06-06T15:00" });
  assert.equal(at("marconi-memorial", "2026-01-01T00:00")?.since, "2026-07-04T14:00");
  assert.deepEqual(at("tmc-rtty", "2027-01-01T00:00"), { since: "2027-10-09T00:00", until: "2027-10-10T16:00" });
  assert.equal(at("iaru-fd-r1-darc-cw", "2027-01-01T00:00")?.since, "2027-06-05T15:00");
  assert.equal(at("iaru-fd-r1-darc-ssb", "2027-01-01T00:00")?.since, "2027-09-04T13:00");
  assert.equal(at("qrp-afield", "2024-01-01T00:00")?.since, "2024-09-21T15:00");
  assert.equal(at("1010-winter-phone", "2027-01-01T00:00")?.since, "2027-02-06T00:01");
  assert.deepEqual(at("sral-christmas-rtty", "2027-06-01T00:00"), { since: "2027-12-26T11:30", until: "2027-12-26T12:00" });
  assert.equal(at("ssa-mt-cw", "2027-01-28T00:00")?.since, "2027-02-14T15:15");
  assert.deepEqual(at("nac-144", "2027-01-08T00:00"), { since: "2027-02-02T18:00", until: "2027-02-02T22:00" });
  assert.equal(at("nac-144", "2027-06-02T00:00")?.since, "2027-07-06T17:00");
  assert.equal(at("telefonitest", "2027-01-01T00:00")?.since, "2027-11-20T13:00");
  assert.equal(at("nrrl-winter-ssb", "2027-01-01T00:00")?.until, "2027-03-14T16:30");
  assert.equal(at("cnf", "2026-12-26T00:00")?.since, "2027-01-09T13:00");
  assert.deepEqual(at("cnus-cw", "2027-01-01T00:00"), { since: "2027-03-01T16:00", until: "2027-03-08T18:00" });
  assert.deepEqual(at("gacw-wwsa-cw", "2027-01-01T00:00"), { since: "2027-06-12T15:00", until: "2027-06-13T15:00" });
  assert.deepEqual(at("sp-dx-rtty", "2026-01-01T00:00"), { since: "2026-04-25T12:00", until: "2026-04-26T12:00" });
  assert.deepEqual(at("ig-ww-ry", "2027-01-01T00:00"), { since: "2027-04-10T12:00", until: "2027-04-11T18:00" });
  assert.deepEqual(at("scry", "2027-01-01T00:00"), { since: "2027-08-27T22:00", until: "2027-08-30T00:00" });
  assert.deepEqual(at("rencontres-uft", "2026-01-01T00:00"), { since: "2026-12-05T05:00", until: "2026-12-06T10:00" });
  assert.deepEqual(at("wrt", "2027-01-05T00:00"), { since: "2027-01-08T01:45", until: "2027-01-08T02:15" });
  assert.deepEqual(at("darc-thr-2m", "2026-01-01T00:00"), { since: "2026-09-19T12:30", until: "2026-09-19T14:00" });
  assert.equal(at("darc-thr-ft4", "2026-01-01T00:00")?.since, "2026-09-20T09:00");
  assert.equal(at("darc-hessen", "2026-01-01T00:00")?.since, "2026-05-17T06:00");
  assert.equal(at("darc-bb-hf", "2026-01-01T00:00")?.since, "2026-12-06T07:00");
  assert.equal(at("darc-mvp-vhf", "2027-01-01T00:00")?.since, "2027-03-20T16:30");
  assert.equal(at("darc-rga", "2027-06-01T00:00")?.since, "2027-06-16T17:00");
  assert.deepEqual(at("co-qso-party", "2027-01-01T00:00"), { since: "2027-09-11T14:00", until: "2027-09-12T04:00" });
  assert.deepEqual(at("wv-qso-party", "2026-01-01T00:00"), { since: "2026-06-20T16:00", until: "2026-06-21T04:00" });
  assert.deepEqual(at("il-qso-party", "2026-01-01T00:00"), { since: "2026-10-18T17:00", until: "2026-10-19T01:00" });
  assert.deepEqual(at("nh-qso-party", "2026-01-01T00:00"), { since: "2026-09-19T16:00", until: "2026-09-20T22:00" });
  assert.deepEqual(at("nj-qso-party", "2026-01-01T00:00"), { since: "2026-09-12T14:00", until: "2026-09-13T02:00" });
  assert.deepEqual(at("vt-qso-party", "2027-01-01T00:00"), { since: "2027-02-06T00:00", until: "2027-02-08T00:00" });
  assert.deepEqual(at("ms-qso-party", "2026-01-01T00:00"), { since: "2026-04-04T14:00", until: "2026-04-05T02:00" });
  assert.deepEqual(at("hi-qso-party", "2026-01-01T00:00"), { since: "2026-08-22T16:00", until: "2026-08-24T04:00" });
  assert.deepEqual(at("sd-qso-party", "2027-01-01T00:00"), { since: "2027-10-09T18:00", until: "2027-10-10T18:00" });
  assert.deepEqual(at("de-qso-party", "2027-01-01T00:00"), { since: "2027-05-01T17:00", until: "2027-05-03T00:00" });
  assert.deepEqual(at("id-qso-party", "2027-01-01T00:00"), { since: "2027-03-13T16:00", until: "2027-03-15T02:00" });
  assert.deepEqual(at("epc-qso-party", "2027-01-01T00:00"), { since: "2027-11-20T12:00", until: "2027-11-21T12:00" });
  assert.deepEqual(at("wia-jmmfd", "2027-01-01T00:00"), { since: "2027-03-20T01:00", until: "2027-03-21T01:00" });
  assert.deepEqual(at("wia-rd-west", "2027-01-01T00:00"), { since: "2027-08-14T03:00", until: "2027-08-15T03:00" });
  assert.deepEqual(at("wia-vk-shires", "2027-01-01T00:00"), { since: "2027-06-12T00:00", until: "2027-06-13T00:00" });
  assert.deepEqual(at("alara", "2027-01-01T00:00"), { since: "2027-08-28T06:00", until: "2027-08-29T06:00" });
  assert.deepEqual(at("cq-we", "2026-01-01T00:00"), { since: "2026-11-14T19:00", until: "2026-11-16T05:00" });
  assert.deepEqual(at("mlota", "2028-01-01T00:00"), { since: "2028-09-23T14:00", until: "2028-09-23T22:00" });
  assert.deepEqual(at("wtzc", "2026-01-01T00:00"), { since: "2026-04-18T12:00", until: "2026-04-19T12:00" });
  assert.deepEqual(at("uksmg-summer-es", "2027-01-01T00:00"), { since: "2027-06-19T13:00", until: "2027-06-20T13:00" });
  assert.deepEqual(at("agcw-yl", "2027-01-01T00:00"), { since: "2027-03-02T19:00", until: "2027-03-02T21:00" });
  assert.deepEqual(at("asia-rus-champ", "2027-01-01T00:00"), { since: "2027-01-16T13:00", until: "2027-01-16T17:00" });
  assert.deepEqual(at("ff", "2027-01-01T00:00"), { since: "2027-03-07T04:00", until: "2027-03-07T07:00" });
  assert.deepEqual(at("rus-champ-ssb", "2027-01-01T00:00"), { since: "2027-03-13T17:00", until: "2027-03-14T09:00" });
  assert.deepEqual(at("rus-champ-cw", "2027-01-01T00:00"), { since: "2027-04-17T17:00", until: "2027-04-18T09:00" });
  assert.deepEqual(at("srr-jr", "2027-01-01T00:00"), { since: "2027-04-03T07:00", until: "2027-04-03T11:00" });
  assert.deepEqual(at("popov-cup-youth", "2027-01-01T00:00"), { since: "2027-10-02T07:00", until: "2027-10-02T11:00" });
  assert.deepEqual(at("druzhba", "2027-01-01T00:00"), { since: "2027-11-06T07:00", until: "2027-11-06T11:00" });
  assert.deepEqual(at("cq-m", "2027-01-01T00:00"), { since: "2027-05-08T12:00", until: "2027-05-09T12:00" });
  assert.deepEqual(at("4sqrp-sss", "2027-01-02T00:00"), { since: "2027-01-11T01:00", until: "2027-01-11T03:00" });
  assert.deepEqual(at("4sqrp-sss", "2027-03-12T00:00"), { since: "2027-03-15T00:00", until: "2027-03-15T02:00" });
  assert.deepEqual(at("minitest-cw", "2027-01-01T00:00"), { since: "2027-01-06T17:00", until: "2027-01-06T19:00" });
  assert.deepEqual(at("ural-cup", "2027-01-01T00:00"), { since: "2027-08-07T14:00", until: "2027-08-08T12:00" });
  assert.deepEqual(at("ta-vhf-uhf", "2027-01-01T00:00"), { since: "2027-07-03T12:00", until: "2027-07-04T12:00" });
  assert.deepEqual(at("uksmg-winter-legacy", "2027-01-01T00:00"), { since: "2026-12-01T00:00", until: "2027-02-01T00:00" });
  assert.deepEqual(at("hg-urh-ob", "2027-01-01T00:00"), { since: "2027-07-03T08:00", until: "2027-07-03T11:00" });
  assert.deepEqual(at("nzart-vhf-dx", "2027-01-01T00:00"), { since: "2027-02-13T04:00", until: "2027-02-14T00:00" });
  assert.deepEqual(at("nzart-vhf-low", "2027-01-01T00:00"), { since: "2027-04-03T04:00", until: "2027-04-04T01:00" });
  assert.deepEqual(at("nzart-vhf-microwave", "2027-01-01T00:00"), { since: "2027-10-02T04:00", until: "2027-10-03T00:00" });
  assert.deepEqual(at("nzart-vhf-field-day", "2027-01-01T00:00"), { since: "2027-12-04T04:00", until: "2027-12-05T00:00" });
  assert.deepEqual(at("darc-waedc-cw", "2027-01-01T00:00"), { since: "2027-08-14T00:00", until: "2027-08-16T00:00" });
  assert.deepEqual(at("darc-waedc-ssb", "2027-01-01T00:00"), { since: "2027-09-11T00:00", until: "2027-09-13T00:00" });
  assert.deepEqual(at("darc-waedc-rtty", "2027-01-01T00:00"), { since: "2027-11-13T00:00", until: "2027-11-15T00:00" });
  assert.deepEqual(at("yl-om-cw", "2027-01-01T00:00"), { since: "2027-02-13T00:00", until: "2027-02-15T00:00" });
});

test("the sent exchange comes from the setup, counts serials and yields to typing", () => {
  const setup = setupFrom({ id: "X", points: "1", multiplier: "none", since: "", sentExchange: " # ma " });
  assert.ok(typeof setup !== "string");
  assert.equal(exchangeToSend("", setup, 7), "007 MA");
  assert.equal(exchangeToSend("", setup, null), "001 MA");
  assert.equal(exchangeToSend("9 CT", setup, 7), "9 CT");
  const timed = setupFrom({ id: "X", points: "1", multiplier: "none", since: "", sentExchange: "# @" });
  assert.ok(typeof timed !== "string");
  assert.equal(exchangeToSend("", timed, 156, Date.parse("2027-03-20T17:49:31Z")), "156 1749");
  assert.equal(exchangeToSend("", null, 7), "");
  // Your own locator once, and then whatever the last station sent.
  const passed = setupFrom({ id: "X", points: "1", multiplier: "none", since: "", sentExchange: "IO91WM>" });
  assert.ok(typeof passed !== "string");
  assert.equal(exchangeToSend("", passed, null), "IO91WM");
  assert.equal(exchangeToSend("", passed, null, 0, "IO83AA"), "IO83AA");
  // A code of three figures behind the number, passed on from the last station.
  const relay = setupFrom({ id: "X", points: "1", multiplier: "none", since: "", sentExchange: "#542>3" });
  assert.ok(typeof relay !== "string");
  assert.equal(exchangeToSend("", relay, 1), "001542");
  assert.equal(exchangeToSend("", relay, 2, 0, "001934"), "002934");
  // Letters that change with the number, and stay the same for one number.
  const letters = setupFrom({ id: "X", points: "1", multiplier: "none", since: "", sentExchange: "# ?????" });
  assert.ok(typeof letters !== "string");
  const sent = Array.from({ length: 200 }, (_, i) => exchangeToSend("", letters, i + 1));
  assert.match(sent[16], /^017 [A-Z]{5}$/);
  assert.equal(exchangeToSend("", letters, 17), sent[16]);
  assert.equal(new Set(sent.map((x) => x.slice(4))).size, 200);
});

test("serial numbers count through the log or on each band", () => {
  assert.equal(serialOn({ nextSerial: 12 }, "20M"), 12);
  const banded = { nextSerial: 12, nextSerials: { "20M": 9, "40M": 12 } };
  assert.deepEqual([serialOn(banded, "20m"), serialOn(banded, "15M"), serialOn(banded, null), serialOn(null, "20M")], [9, 1, null, null]);
});

test("a goal and a new multiplier say what they ask for", () => {
  const form = { id: "X", points: "1", multiplier: "state" as const, since: "2027-05-29", until: "2027-05-31", goal: "500" };
  const setup = setupFrom(form);
  assert.ok(typeof setup !== "string");
  const at = (t: string) => Date.parse(`${t}Z`);
  assert.equal(planLine(setup, { qsos: 100, multipliers: 40 }, at("2027-05-30T14:00")), "needs 40 an hour for 500 · a new multiplier is worth 2.5 contacts");
  // Before the start, the hours of the contest count.
  assert.equal(planLine(setup, { qsos: 0, multipliers: 0 }, at("2027-05-01T00:00")), "needs 11 an hour for 500");
  assert.equal(planLine(setup, { qsos: 500, multipliers: 0 }, at("2027-05-30T14:00")), "goal of 500 reached");
  assert.equal(planLine(setup, { qsos: 499, multipliers: 0 }, at("2027-06-01T00:00")), "1 short of 500");
  assert.equal(planLine({ ...setup, goal: null, multiplier: "none" }, { qsos: 5, multipliers: 0 }, 0), null);
  assert.match(setupFrom({ ...form, goal: "many" }) as string, /whole number of contacts/);
  const store = memory();
  saveContest(store, { ...setup, transmitters: "TWO", transmitter: 1 });
  const back = readContest(store);
  assert.deepEqual([back?.goal, back?.transmitters, back?.transmitter], [500, "TWO", 1]);
});

test("limits follow the number of transmitters", () => {
  const wpx = builtin("cq-wpx-cw");
  assert.equal(bandLimitNote(wpx, "MULTI-OP", "ONE"), "10 band changes an hour");
  assert.equal(bandLimitNote(wpx, "MULTI-OP", "TWO"), "8 band changes an hour");
  assert.equal(bandLimitNote(wpx, "MULTI-OP"), null);
  assert.equal(bandLimitNote(wpx, "SINGLE-OP", "ONE"), null);
});

test("a setup keeps its times and claims, and refuses an end before the start", () => {
  const form = { id: "WFD", points: "1", multiplier: "none" as const, since: "2027-01-23 1600", until: "2027-01-24T22:00", claims: { power: null, objectives: ["Away from home"], bonuses: { "Web submission": 1 }, stretch: true } };
  const setup = setupFrom(form);
  assert.ok(typeof setup !== "string");
  assert.deepEqual([setup.since, setup.until], ["2027-01-23T16:00", "2027-01-24T22:00"]);
  const store = memory();
  saveContest(store, setup);
  assert.deepEqual(readContest(store)?.claims, form.claims);
  assert.equal(readContest(store)?.until, "2027-01-24T22:00");
  assert.match(setupFrom({ ...form, until: "2027-01-22" }) as string, /end after/);
  assert.match(setupFrom({ ...form, until: "Sunday" }) as string, /Sunday is not a date/);
});

test("the score line shows power, bonus and what does not count", () => {
  assert.equal(scoreLine("X", { qsos: 3, dupes: 0, points: 18, multipliers: 0, total: 27, factor: 3, factorOver: 2, bonus: 0, notCounted: 0, unplaced: 0 } as unknown as Parameters<typeof scoreLine>[1], false), "X · 3 contacts · 18 pts × 1.5 = 27");
  const view = { qsos: 3, dupes: 0, points: 5, multipliers: 0, total: 375, factor: 5, bonus: 350, notCounted: 1, unplaced: 2 };
  assert.equal(scoreLine("ARRL-FIELD-DAY", view, false), "ARRL-FIELD-DAY · 3 contacts · 5 pts × 5 + 350 = 375 · 1 not counted · 2 with no points yet");
  assert.equal(definitionNote(builtin("arrl-160")), "ARRL 160-Meter Contest · from 18 countries with 18 countries 2, else 5 pts · section + DXCC · one contact per station");
  assert.equal(definitionNote(builtin("cq-ww-rtty")), "CQ World Wide DX Contest, RTTY · own country 1, own continent 2, else 3 pts · CQ zone per band + country per band + state or province per band · dupe per band");
  assert.equal(definitionNote(builtin("ww-digi")), "World Wide Digi DX Contest · 1 + 1 per 3000 km pts · grid field per band · dupe per band");
  assert.equal(definitionNote(builtin("cq-ww-cw")), "CQ World Wide DX Contest, CW · own country 0, own continent 1, within North America 2, else 3 pts · CQ zone per band + country per band · dupe per band");
  assert.equal(definitionNote(builtin("tn-qso-party")), "Tennessee QSO Party · 3 pt · county per band + state or province per band + DXCC per band · dupe per band and mode · rover · 100 bonus points for K4TCG per band and mode");
  assert.match(definitionNote(builtin("rac-canada-winter")), /with 15 stations 20, for provinces 10, with VE\/CY9\/CY0 10, else 2 pts/);
  const place = { sameCountry: 1, sameContinent: 2, northAmerica: null, otherContinent: 4 };
  const banded = wholeDefinition({ id: "X", placePoints: place, bandPoints: [{ bands: ["80M", "40M"], points: { ...place, northAmerica: 3 } }], multipliers: [{ kind: "prefix", per: "contest" }], dupe: "band" });
  assert.equal(definitionNote(banded), "X · own country 1, own continent 2, else 4 pts; on 80m, 40m: own country 1, own continent 2, within North America 3, else 4 pts · prefix · dupe per band");
  assert.equal(checkNote({ points: 0, newMultiplier: false, notCounted: "FT8 does not count in this contest" }), "+0 pts · FT8 does not count in this contest");
});

test("activity contests keep to local time in summer and winter", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("rsgb-ukac-144", "2027-01-01T00:00"), { since: "2027-01-05T20:00", until: "2027-01-05T22:30" });
  assert.deepEqual(next("rsgb-ukac-144", "2027-03-03T00:00"), { since: "2027-04-06T19:00", until: "2027-04-06T21:30" });
  assert.deepEqual(next("rsgb-ukac-shf", "2027-10-01T00:00"), { since: "2027-10-26T18:30", until: "2027-10-26T21:30" });
  // There is none in December.
  assert.deepEqual(next("rsgb-ukac-shf", "2027-12-01T00:00")?.since, "2028-01-25T19:30");
  assert.deepEqual(next("rsgb-fmac-432", "2027-02-01T00:00"), { since: "2027-02-09T19:00", until: "2027-02-09T19:55" });
  assert.deepEqual(next("agcw-vhf-uhf", "2026-12-27T00:00"), { since: "2027-01-01T14:00", until: "2027-01-01T18:00" });
  assert.deepEqual(next("agcw-vhf-uhf", "2027-01-20T00:00")?.since, "2027-03-20T14:00");
  assert.deepEqual(next("iaru-r1-145", "2027-08-01T00:00"), { since: "2027-09-04T14:00", until: "2027-09-05T14:00" });
  assert.deepEqual(next("marconi-memorial-vhf", "2027-08-01T00:00"), { since: "2027-11-06T14:00", until: "2027-11-07T13:59" });
  assert.deepEqual(next("vrza-locator", "2027-05-01T00:00"), { since: "2027-05-11T18:00", until: "2027-05-11T21:00" });
  assert.deepEqual(next("ward-vhf", "2027-04-01T00:00"), { since: "2027-04-18T17:30", until: "2027-04-18T18:30" });
});

test("a VHF contest's note tells its bonus and its repeats", () => {
  assert.equal(definitionNote(builtin("rsgb-ukac-144")), "RSGB UK Activity Contest, 144 MHz · 1 per km pts · 500 points for each new grid per band · dupe per band");
  assert.match(definitionNote(builtin("spring-sprint-144")), /once per band on digital and once on the other modes/);
  assert.match(definitionNote(builtin("wia-vhf-uhf-fd")), /again after 120 minutes/);
});

test("QTCs are beside the points in the score line", () => {
  const view = { qsos: 2, dupes: 0, points: 2, qtcs: 7, multipliers: 3, total: 27 }
  assert.equal(scoreLine("WAE", view, true), "WAE · 2 contacts · (2 + 7 QTCs) × 3 = 27")
})

test("the South African and Dutch contests run on the days of their rules", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("pabekercw", "2027-01-01T00:00"), { since: "2027-11-13T09:00", until: "2027-11-13T11:30" });
  assert.deepEqual(next("pabekerssb", "2027-01-01T00:00"), { since: "2027-11-14T09:00", until: "2027-11-14T11:30" });
  assert.deepEqual(next("pabekercw", "2028-01-01T00:00")?.since, "2028-11-11T09:00");
  assert.deepEqual(next("sarl-hf-phone", "2027-01-01T00:00"), { since: "2027-08-01T14:00", until: "2027-08-01T17:00" });
  assert.deepEqual(next("sarl-top-band", "2027-01-01T00:00"), { since: "2027-06-23T22:01", until: "2027-06-27T21:59" });
  assert.deepEqual(next("sarl-field-day", "2027-04-01T00:00"), { since: "2027-09-04T08:00", until: "2027-09-05T10:00" });
  assert.deepEqual(next("sarl-80m-club", "2027-06-01T00:00")?.since, "2027-08-18T17:00");
});

test("the QRP clubs' sprints find their day from the rule", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("qrp-arci-fall-qso", "2027-01-01T00:00"), { since: "2027-10-09T00:00", until: "2027-10-09T23:59" });
  assert.deepEqual(next("qrp-arci-spring-qso", "2027-01-01T00:00"), { since: "2027-04-10T00:00", until: "2027-04-10T06:00" });
  assert.deepEqual(next("qrp-arci-hoot-owl", "2027-01-01T00:00"), { since: "2027-05-24T00:00", until: "2027-05-24T01:00" });
  assert.deepEqual(next("qrp-arci-summer-homebrew", "2027-01-01T00:00")?.since, "2027-07-11T20:00");
  assert.deepEqual(next("qrp-arci-holiday-homebrew", "2027-01-01T00:00")?.since, "2027-12-12T20:00");
  assert.deepEqual(next("qrp-arci-topband", "2027-01-01T00:00")?.since, "2027-12-02T00:00");
  assert.deepEqual(next("mi-qrp-labor-day", "2027-01-01T00:00"), { since: "2027-09-06T23:00", until: "2027-09-07T03:00" });
  assert.deepEqual(next("wwa", "2026-12-27T00:00"), { since: "2027-01-01T00:00", until: "2027-02-01T00:00" });
});

test("the WAB, MOON and Feld Hell contests find their hours", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("wab-1.8-phone", "2027-01-01T00:00"), { since: "2027-02-13T19:00", until: "2027-02-13T23:59" });
  assert.deepEqual(next("wab-dx", "2027-01-01T00:00"), { since: "2027-10-30T12:00", until: "2027-10-31T12:00" });
  assert.deepEqual(next("moon-145-mhz", "2027-01-01T00:00"), { since: "2027-01-06T19:00", until: "2027-01-06T21:00" });
  assert.deepEqual(next("moon-435-mhz", "2027-07-01T00:00"), { since: "2027-07-14T18:00", until: "2027-07-14T20:00" });
  assert.deepEqual(next("scwc", "2027-01-01T00:00"), { since: "2027-03-19T17:00", until: "2027-03-19T19:00" });
  assert.deepEqual(next("feld-hell", "2027-01-01T00:00")?.since, "2027-01-16T00:00");
  assert.deepEqual(next("arrl-kids-day", "2027-01-01T00:00"), { since: "2027-01-02T18:00", until: "2027-01-02T23:59" });
});

test("the contests of Italy and other national ones run on their sponsors' dates", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("ari-40-80", "2026-07-01T00:00"), { since: "2026-12-12T13:00", until: "2026-12-13T13:00" });
  assert.deepEqual(next("ari-sezioni", "2026-01-01T00:00"), { since: "2026-06-13T12:00", until: "2026-06-14T12:00" });
  assert.deepEqual(next("cqbbi", "2027-01-01T00:00"), { since: "2027-01-09T13:00", until: "2027-01-10T13:00" });
  assert.deepEqual(next("es-open-hf", "2026-01-01T00:00"), { since: "2026-04-18T05:00", until: "2026-04-18T09:00" });
  assert.deepEqual(next("es-ll-kv", "2026-04-01T00:00"), { since: "2026-04-04T07:00", until: "2026-04-04T08:00" });
  assert.deepEqual(next("rh-ob", "2027-01-01T00:00"), { since: "2027-04-03T07:00", until: "2027-04-03T10:00" });
  assert.deepEqual(next("r4w-champ", "2027-01-01T00:00"), { since: "2027-04-09T16:00", until: "2027-04-09T20:00" });
  assert.deepEqual(next("belarus-champ", "2026-01-01T00:00"), { since: "2026-08-01T12:00", until: "2026-08-02T00:00" });
  assert.deepEqual(next("ww-pmc", "2026-12-27T00:00"), { since: "2027-01-02T12:00", until: "2027-01-03T12:00" });
  assert.deepEqual(next("farroupilha", "2025-01-01T00:00"), { since: "2025-09-20T18:00", until: "2025-09-21T23:59" });
  assert.deepEqual(next("aram-50", "2026-01-01T00:00"), { since: "2026-07-04T12:00", until: "2026-07-04T23:00" });
});

test("the Italian moonbounce, Polish and Nordrhein contests run on their sponsors' dates", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("ari-eme", "2026-01-01T00:00"), { since: "2026-04-25T00:00", until: "2026-04-27T00:00" });
  assert.deepEqual(next("rrtc", "2026-01-01T00:00"), { since: "2026-07-18T07:00", until: "2026-07-18T15:00" });
  assert.deepEqual(next("pga-test", "2026-03-15T00:00"), { since: "2026-04-11T06:00", until: "2026-04-11T07:00" });
  assert.deepEqual(next("pga-test", "2026-11-01T00:00"), { since: "2026-11-14T07:00", until: "2026-11-14T08:00" });
  assert.deepEqual(next("arki-ukf", "2026-12-26T00:00"), { since: "2027-01-06T18:00", until: "2027-01-06T20:00" });
  assert.deepEqual(next("darc-r-hf", "2026-12-26T00:00"), { since: "2027-01-09T08:00", until: "2027-01-09T13:00" });
  assert.deepEqual(next("darc-r-vhf", "2027-01-01T00:00"), { since: "2027-05-29T13:00", until: "2027-05-29T17:00" });
});

test("the fall sprints last until the evening in the west", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("fall-sprint-50", "2026-01-01T00:00"), { since: "2026-10-03T18:00", until: "2026-10-03T22:00" });
  assert.deepEqual(next("fall-sprint-144", "2026-01-01T00:00"), { since: "2026-09-21T23:00", until: "2026-09-22T06:00" });
  assert.deepEqual(next("fall-sprint-222", "2026-01-01T00:00"), { since: "2026-09-29T23:00", until: "2026-09-30T06:00" });
  assert.deepEqual(next("fall-sprint-432", "2026-01-01T00:00"), { since: "2026-10-07T23:00", until: "2026-10-08T06:00" });
  assert.deepEqual(next("mrai", "2024-01-01T00:00"), { since: "2024-05-18T17:00", until: "2024-05-18T20:00" });
});

test("the parks contests and the QO-100 sprint run on their sponsors' dates", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("tspota", "2027-01-01T00:00"), { since: "2027-04-17T00:00", until: "2027-04-19T00:00" });
  assert.deepEqual(next("wipota", "2026-01-01T00:00"), { since: "2026-09-19T16:00", until: "2026-09-19T23:00" });
  assert.deepEqual(next("qo100-sprint", "2027-01-01T00:00"), { since: "2027-01-09T15:00", until: "2027-01-09T16:00" });
});

test("claimed multipliers are told apart from bonus points", () => {
  const { bonuses } = builtin("tspota");
  const claims = { power: null, objectives: [], bonuses: { [bonuses[0].name]: 2, [bonuses[1].name]: 1 } };
  assert.equal(claimedBonus(bonuses, claims), "Bonus points claimed: 50, multipliers claimed: 2");
  assert.equal(claimedBonus([bonuses[1]], claims), "Bonus points claimed: 50");
});

test("the Croatian, Japanese, Swedish and Quebec contests run on their sponsors' dates", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("sl-testen-ssb", "2026-06-01T00:00"), { since: "2026-11-14T13:15", until: "2026-11-14T14:15" });
  assert.deepEqual(next("all-kanagawa", "2026-01-01T00:00"), { since: "2026-06-06T06:00", until: "2026-06-06T15:00" });
  assert.deepEqual(next("kanham", "2026-01-01T00:00"), { since: "2026-04-29T00:00", until: "2026-04-29T11:00" });
  assert.deepEqual(next("zimski-kup", "2026-01-01T00:00"), { since: "2026-01-10T13:00", until: "2026-01-10T15:00" });
  assert.deepEqual(next("hrk", "2026-01-01T00:00"), { since: "2026-04-25T15:00", until: "2026-04-25T17:00" });
  assert.deepEqual(next("kup-jadrana", "2026-01-01T00:00"), { since: "2026-09-20T15:00", until: "2026-09-20T17:00" });
  assert.deepEqual(next("holicky-pohar", "2027-01-01T00:00"), { since: "2027-04-24T05:00", until: "2027-04-24T06:00" });
  assert.deepEqual(next("qc-qso-party", "2026-01-01T00:00"), { since: "2026-04-19T13:00", until: "2026-04-20T00:00" });
});

test("the Danish, Czech, Turkish, Mexican, Spanish and Latvian contests run on their sponsors' dates", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("edr-jul-cw", "2026-12-26T16:00"), { since: "2026-12-26T09:30", until: "2026-12-26T16:45" });
  assert.deepEqual(next("edr-nyt-ssb", "2026-12-27T10:15"), { since: "2026-12-27T10:00", until: "2026-12-27T11:00" });
  assert.deepEqual(next("zavod-cav", "2026-01-01T00:00"), { since: "2026-09-28T18:00", until: "2026-09-28T19:00" });
  assert.deepEqual(next("tawwdx-ssb", "2026-01-01T00:00"), { since: "2026-10-10T00:00", until: "2026-10-12T00:00" });
  assert.deepEqual(next("xe-rtty", "2026-01-01T00:00"), { since: "2026-02-07T12:00", until: "2026-02-09T00:00" });
  assert.deepEqual(next("parla-cw", "2026-11-15T08:00"), { since: "2026-11-14T20:00", until: "2026-11-15T11:00" });
  assert.deepEqual(next("ea-qrp", "2026-04-19T08:00"), { since: "2026-04-18T17:00", until: "2026-04-19T12:00" });
  assert.deepEqual(next("ylac-432", "2027-01-01T00:00"), { since: "2027-01-12T18:00", until: "2027-01-12T22:00" });
});

test("a session going on comes before one of the same day that ended", () => {
  const next = (time: string) => nextRunning(builtin("cwops-cw-open").dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("2026-09-05T13:00"), { since: "2026-09-05T12:00", until: "2026-09-05T16:00" });
  assert.deepEqual(next("2026-09-05T05:00"), { since: "2026-09-05T00:00", until: "2026-09-05T04:00" });
});

test("the 10 GHz contest is one running over both weekends", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("arrl-10-ghz", "2027-08-25T00:00"), { since: "2027-08-21T09:00", until: "2027-09-20T08:00" });
  assert.deepEqual(next("amsat-field-day", "2027-01-01T00:00"), { since: "2027-06-26T18:00", until: "2027-06-27T21:00" });
});

test("the Saratov championship runs on its evening, and an ended contest has no next date", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("r4c-champ", "2026-01-01T00:00"), { since: "2026-11-20T14:00", until: "2026-11-20T18:00" });
  assert.equal(nextRunning([{ date: "2015-10-04", start: "0700", hours: 12 }], Date.parse("2026-01-01T00:00:00Z")), null);
});

test("the Serbian and Italian naval contests run on their weekends", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}:00Z`));
  assert.deepEqual(next("yudx", "2026-01-01T00:00"), { since: "2026-09-26T12:00", until: "2026-09-27T12:00" });
  assert.deepEqual(next("inorc", "2026-01-01T00:00"), { since: "2026-12-05T14:00", until: "2026-12-06T14:00" });
});

test("FOC and OMISS party dates in UTC", () => {
  const next = (name: string, time: string) => nextRunning(builtin(name).dates, Date.parse(`${time}T00:00:00Z`));
  assert.deepEqual(next("bwqp", "2026-01-01"), { since: "2026-03-28T00:00", until: "2026-03-29T00:00" });
  assert.deepEqual(next("bwqp", "2026-05-01"), { since: "2026-09-26T00:00", until: "2026-09-27T00:00" });
  assert.deepEqual(next("foc-mdqp", "2026-01-01"), { since: "2026-11-01T09:00", until: "2026-11-02T09:00" });
  assert.deepEqual(next("omiss", "2027-01-01"), { since: "2027-02-13T15:00", until: "2027-02-14T15:00" });
});

test("QSO parties, sprints and VHF events use the sponsor's UTC windows", () => {
  const dates = [
    ["volta-rtty", "2026-05-09T12:00", "2026-05-10T12:00"],
    ["rus-160", "2026-12-18T18:00", "2026-12-18T21:00"],
    ["wrtc", "2026-07-11T12:00", "2026-07-12T12:00"],
    ["rcwc-rpx", "2026-09-12T12:00", "2026-09-12T16:00"],
    ["firac-cw", "2026-03-08T07:00", "2026-03-08T17:00"],
    ["firac-ssb", "2026-11-08T07:00", "2026-11-08T17:00"],
    ["firac-vhf", "2026-06-20T12:00", "2026-06-20T17:00"],
    ["bccparty", "2026-03-19T19:00", "2026-03-19T21:00"],
    ["bccparty", "2026-09-17T18:00", "2026-09-17T20:00"],
    ["bcc-ms", "2026-12-11T20:00", "2026-12-15T02:00"],
    ["am-rally", "2026-02-07T00:00", "2026-02-09T07:00"],
    ["skcc-k3y", "2027-01-02T00:00", "2027-02-01T00:00"],
    ["fists-g3zqs", "2026-09-05T00:00", "2026-09-07T00:00"],
    ["ok-dx-rtty", "2026-12-19T00:00", "2026-12-20T00:00"],
    ["pw-144", "2026-06-14T09:00", "2026-06-14T15:00"],
    ["pw-70", "2026-09-13T13:00", "2026-09-13T16:00"],
    ["agb-nysb", "2026-01-01T00:00", "2026-01-01T01:00"],
    ["agb-nemiga", "2026-09-18T16:00", "2026-09-18T17:00"],
    ["agb-party", "2026-12-18T16:00", "2026-12-18T17:00"],
    ["minitest-rcwc", "2026-12-03T16:00", "2026-12-03T17:00"],
    ["jlrs-hina", "2026-03-02T15:00", "2026-03-03T15:00"],
    ["jlrs-party", "2026-10-04T03:00", "2026-10-04T12:00"],
    ["ar-qso-party", "2026-05-16T14:00", "2026-05-17T02:00"],
    ["ks-qso-party", "2026-08-29T14:00", "2026-08-30T20:00"],
    ["ks-qso-party-ft", "2026-08-29T14:00", "2026-08-30T20:00"],
    ["fspota", "2027-04-16T12:00", "2027-04-20T00:00"],
    ["rttyops-weekend", "2026-12-19T06:00", "2026-12-19T12:00"],
    ["rttyops-weekend", "2026-12-20T12:00", "2026-12-20T18:00"],
    ["holyland", "2027-04-16T21:00", "2027-04-17T21:00"],
    ["sacw", "2026-11-21T18:00", "2026-11-22T21:00"],
    ["samuel-morse", "2026-04-26T14:00", "2026-04-26T20:00"],
    ["phone-weekly-test", "2027-01-06T02:30", "2027-01-06T03:00"],
    ["ybdxpi-ft8", "2025-11-01T00:00", "2025-11-03T00:00"],
    ["arlhs-christmas", "2026-12-19T00:01", "2027-01-06T23:59"],
    ["arlhs-spring", "2026-04-02T00:00", "2026-04-10T00:00"],
    ["ne-qso-party", "2026-04-25T14:00", "2026-04-27T02:00"],
    ["du3my", "2026-08-22T00:00", "2026-08-23T00:00"],
    ["nd-qso-party", "2027-04-10T18:00", "2027-04-11T18:00"],
    ["labre-rs-digi", "2027-02-07T00:00", "2027-02-08T00:00"],
    ["yv-hf-ntl", "2027-01-09T00:00", "2027-01-10T00:00"],
    ["was-county-qso-party", "2027-01-01T00:00", "2028-01-01T00:00"],
    ["wia-ross-hull", "2027-01-01T00:00", "2027-02-01T00:00"],
  ];
  for (const [id, since, until] of dates) {
    const before = Date.parse(since + ":00Z") - 3_600_000;
    assert.deepEqual(nextRunning(builtin(id).dates, before), { since, until }, id);
  }
});

test("a contest that counts below zero shows its signs", () => {
  const view = { qsos: 4, dupes: 0, points: 3671, multipliers: 0, total: -24683, factor: 4, factorOver: 1, bonus: 9999, notCounted: 0, unplaced: 0 } as unknown as Parameters<typeof scoreLine>[1]
  assert.equal(scoreLine("X", view, false), "X · 4 contacts · −3671 pts × 4 − 9999 = −24683")
  assert.equal(checkNote({ points: 936, newMultiplier: false }, true), "−936 pts")
  assert.match(definitionNote(builtin("sasquatch")), /below zero.*the number received, or the report without one, and 999 more/)
})

test("Zombie Shuffle starts at 3 pm on the operator's clock", () => {
  const dates = builtin("zombie").dates
  const local = (hour: number) => new Date(2026, 9, 30, hour).toISOString().slice(0, 16)
  assert.deepEqual(nextRunning(dates, Date.UTC(2026, 9, 29)), { since: local(15), until: local(24) })
})
