import assert from "node:assert/strict";
import { test } from "node:test";

import { previewBackend } from "./preview.ts";
import { sendable, unsentLine, queuedNote, queueLine, SYNC_TARGETS } from "./sync.ts";

const view = { target: "lotw" as const, name: "LoTW", takes: "every contact", on: true, waiting: 0, sent: 0, failed: 0, conflicts: 0, lastError: null };

test("the queue line names only what is there", () => {
  assert.equal(queueLine(view), "Nothing queued");
  assert.equal(queueLine({ ...view, waiting: 2, sent: 5, failed: 1, conflicts: 1 }), "2 waiting · 5 sent · 1 failed · 1 conflict");
  assert.equal(queueLine({ ...view, conflicts: 2 }), "2 conflicts");
  assert.equal(queuedNote("LoTW", 1), "Queued 1 contact for LoTW");
  assert.equal(queuedNote("LoTW", 0), "Every contact LoTW takes is already queued or sent");
});

test("every target starts off and queues only what it takes", async () => {
  const backend = previewBackend();
  const start = await backend.syncStatus();
  assert.deepEqual(
    start.map((t) => t.target),
    SYNC_TARGETS.map(([t]) => t),
  );
  assert.ok(start.every((t) => !t.on && t.waiting === 0));
  const line = { call: "K1ABC", freqHz: 14_025_000, mode: "CW", rstSent: "599", rstRcvd: "599", exchangeSent: "", exchangeRcvd: "", theirRef: "", myRef: "", comment: "" };
  await backend.log(line, false, null);
  await backend.setSyncTarget("lotw", true);
  await backend.setSyncTarget("pota", true);
  await backend.log({ ...line, call: "W1AMXY" }, false, null);
  const after = await backend.syncStatus();
  assert.equal(after.find((t) => t.target === "lotw")?.waiting, 1);
  assert.equal(after.find((t) => t.target === "pota")?.waiting, 0);
  assert.equal(await backend.queueEarlier("lotw"), "Queued 1 contact for LoTW");
  assert.match(await backend.queueEarlier("lotw"), /already queued/);
});

test("a waiting contact is one line, naming another station call", () => {
  const u = { call: "K1ABC", date: "20261220", time: "1944", band: "20M", mode: "CW", station: "N0CALL", state: "pending", error: null } as const
  assert.equal(unsentLine(u, "n0call"), "K1ABC 2026-12-20 1944 20M CW")
  assert.equal(unsentLine(u, "K1ABD"), "K1ABC 2026-12-20 1944 20M CW as N0CALL")
  assert.ok(sendable("lotw") && sendable("eqsl") && !sendable("pota"))
})
