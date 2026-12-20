import assert from "node:assert/strict";
import { test } from "node:test";

import { expectedExchange, fileNote, historyLine } from "./aids.ts";
import { previewBackend } from "./preview.ts";

const hint = { call: "K1ABC", name: "Avery", state: "NH", grid: "FN31", zone: 5, exchange: null };

test("the suggested exchange follows what the station sent and the contest", () => {
  assert.equal(expectedExchange(null, null), null);
  assert.equal(expectedExchange({ ...hint, exchange: "1D EMA" }, null), "1D EMA");
  assert.equal(expectedExchange(hint, null), "NH");
  assert.equal(expectedExchange(hint, { id: "TEST", points: 1, multiplier: "grid", since: null }), "FN31");
  assert.equal(historyLine(hint), "Avery · NH · FN31 · zone 5");
  assert.equal(fileNote(null, null), "None chosen");
  assert.equal(fileNote("/home/op/MASTER.SCP", 2), "MASTER.SCP: 2 calls");
  assert.equal(fileNote("C:\\logs\\MASTER.SCP", null), "MASTER.SCP (not read)");
});

test("the preview offers calls from its log and never edits the line", async () => {
  const backend = previewBackend(() => new Date("2026-12-20T19:51:00Z"));
  const base = { rstSent: "599", rstRcvd: "579", exchangeSent: "", comment: "", theirRef: "", myRef: "", freqHz: 14_025_000, mode: "CW" };
  await backend.log({ ...base, call: "K1ABC", exchangeRcvd: "1D EMA" }, false);
  await backend.log({ ...base, call: "K1ABD", exchangeRcvd: "042" }, false);
  const aids = await backend.callAids("1AB");
  assert.deepEqual(aids.matches, ["K1ABC", "K1ABD"]);
  assert.deepEqual((await backend.callAids("K1ABX")).neighbours, ["K1ABC", "K1ABD"]);
  assert.equal((await backend.callAids("k1abc")).history?.exchange, "1D EMA");
  assert.equal((await backend.callAids("K1ABD")).history?.exchange ?? null, null, "a serial is not offered");
});
