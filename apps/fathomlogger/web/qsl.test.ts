import assert from "node:assert/strict";
import { test } from "node:test";

import { previewBackend } from "./preview.ts";
import { cardIds, cardTo, perCardFrom, queueNote, routeName } from "./qsl.ts";

const line = (call: string) => ({
  call, freqHz: 14_025_000, mode: "CW", rstSent: "599", rstRcvd: "579",
  exchangeSent: "", exchangeRcvd: "", comment: "", theirRef: "", myRef: "",
});

test("three contacts with one station make one card, marked sent after printing", async () => {
  let t = Date.parse("2026-12-17T19:44:00Z");
  const backend = previewBackend(() => new Date(t));
  const ids: number[] = [];
  for (const call of ["K1ABC", "K1ABC", "K1ABC", "W1AMXY"]) {
    const logged = await backend.log(line(call), true);
    if (logged.kind === "saved") ids.push(logged.row.id);
    t += 5 * 60_000;
  }
  assert.equal(await backend.markQsl(ids, { kind: "queue", route: "bureau" }), 4);
  assert.equal(await backend.markQsl(ids, { kind: "queue", route: "bureau" }), 0, "already queued");
  const cards = await backend.qslQueue(null, 6);
  assert.deepEqual(
    cards.map((c) => [cardTo(c), c.rows.length]),
    [["K1ABC", 3], ["W1AMXY", 1]],
  );
  assert.equal(queueNote(cards), "2 cards, 4 contacts");
  assert.equal((await backend.qslQueue("direct", 6)).length, 0);
  assert.equal((await backend.qslQueue(null, 2)).length, 3);

  assert.equal(await backend.markQsl(cardIds(cards.slice(0, 1)), { kind: "sent" }), 3);
  assert.deepEqual((await backend.qslQueue(null, 6)).map(cardTo), ["W1AMXY"]);

  const found = await backend.contactsWith("k1abc", "2026-12-17", null);
  assert.equal(found.length, 3);
  assert.equal(await backend.markQsl([found[0].id], { kind: "received", route: "direct" }), 1);
  await assert.rejects(backend.contactsWith("K1ABC", "Dec 17", null));
});

test("the dialog's words and checks", () => {
  assert.equal(routeName("manager"), "Manager");
  assert.equal(cardTo({ call: "K1ABC", via: "K1AMXT", route: "manager", rows: [] }), "K1ABC via K1AMXT");
  assert.equal(perCardFrom("6"), 6);
  assert.match(perCardFrom("0") as string, /1 to 20/);
});
