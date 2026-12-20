import assert from "node:assert/strict";
import { test } from "node:test";

import { deletedNote, editedNote, undoTarget } from "./contacts.ts";
import { formatFrequency } from "./entry.ts";
import { previewBackend } from "./preview.ts";

const line = (call: string) => ({
  call,
  freqHz: 14_025_000,
  mode: "CW",
  rstSent: "599",
  rstRcvd: "579",
  exchangeSent: "",
  exchangeRcvd: "",
  comment: "",
  theirRef: "",
  myRef: "",
});

test("a saved contact is corrected, refused, deleted and restored", async () => {
  const backend = previewBackend(() => new Date("2026-12-20T19:51:00Z"));
  const logged = await backend.log(line("N0CALL"), false);
  assert.equal(logged.kind, "saved");
  const id = logged.kind === "saved" ? logged.row.id : 0;

  const view = await backend.contact(id);
  assert.equal(view.edit.call, "N0CALL");
  assert.equal(editedNote(await backend.editContact(id, view.edit)), "Nothing changed");

  const fixed = await backend.editContact(id, { ...view.edit, call: "k1abc", mhz: "7.0305" });
  assert.equal(fixed.kind, "saved");
  assert.equal(fixed.kind === "saved" && fixed.row.band, "40M");
  assert.equal(fixed.kind === "saved" && fixed.row.mhz, formatFrequency(7_030_500));
  const refused = await backend.editContact(id, { ...view.edit, mhz: "99" });
  assert.equal(refused.kind === "refused" && refused.problem.field, "mhz");

  const history = (await backend.contact(id)).history;
  assert.deepEqual(
    history.map((h) => h.kind),
    ["edit"],
  );
  assert.ok(history[0].changes.includes("call: N0CALL → K1ABC"), history[0].changes.join("; "));

  const gone = await backend.deleteContact(id);
  assert.equal(deletedNote(gone), "Deleted K1ABC 2026-12-20 1951. Ctrl+Z restores it.");
  assert.equal((await backend.search("")).length, 0);
  await assert.rejects(backend.contact(id));
  assert.deepEqual(
    (await backend.deletedContacts()).map((r) => r.id),
    [id],
  );

  assert.equal((await backend.restoreContact(id)).call, "K1ABC");
  assert.equal((await backend.search("")).length, 1);
  assert.equal((await backend.deletedContacts()).length, 0);
  assert.deepEqual(
    (await backend.contact(id)).history.map((h) => h.kind),
    ["edit", "delete", "restore"],
  );
});

test("Ctrl+Z restores the most recent delete", () => {
  assert.equal(undoTarget([]), null);
  assert.equal(undoTarget([3, 7]), 7);
});
