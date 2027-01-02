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

test("the correction form refuses what the logbook could not use", async () => {
  const { fixFrom, correctedNote } = await import("./contacts.ts");
  assert.deepEqual(fixFrom("band", " 40m "), { kind: "band", band: "40M" });
  assert.match(fixFrom("mode", "") as string, /Type a mode/);
  assert.deepEqual(fixFrom("operator", ""), { kind: "operator", call: "" });
  assert.deepEqual(fixFrom("shiftTime", "-60"), { kind: "shiftTime", minutes: -60 });
  assert.match(fixFrom("shiftTime", "1.5") as string, /whole minutes/);
  assert.match(fixFrom("shiftTime", "0") as string, /whole minutes/);
  assert.equal(correctedNote({ kind: "saved", changed: 2, unchanged: 1 }), "Corrected 2 contacts; 1 already had it");
  assert.equal(correctedNote({ kind: "saved", changed: 0, unchanged: 1 }), "Nothing changed; 1 contact already had it");
});

test("the preview corrects many contacts and finds duplicates", async () => {
  let t = Date.parse("2026-12-20T19:51:00Z");
  const backend = previewBackend(() => new Date(t));
  const ids: number[] = [];
  for (const call of ["N0CALL", "K1ABC", "N0CALL"]) {
    const logged = await backend.log(line(call), true);
    if (logged.kind === "saved") ids.push(logged.row.id);
    t += 60_000;
  }
  const groups = await backend.findDuplicates(2);
  assert.deepEqual(
    groups.map((g) => g.map((r) => r.id)),
    [[ids[0], ids[2]]],
  );
  assert.deepEqual(await backend.correctContacts(ids, { kind: "myRef", reference: "US-9998" }), {
    kind: "saved",
    changed: 3,
    unchanged: 0,
  });
  const refused = await backend.correctContacts(ids, { kind: "band", band: "11M" });
  assert.equal(refused.kind, "refused");
  await backend.correctContacts(ids, { kind: "shiftTime", minutes: 60 });
  assert.ok((await backend.search("")).every((r) => r.time.startsWith("20")));
});

test("a satellite contact is named, found and is not a dupe of a direct one", async () => {
  const backend = previewBackend(() => new Date("2026-12-20T19:51:00Z"));
  const up = { ...line("K1ABC"), freqHz: 145_950_000 };
  assert.equal((await backend.log(up, false)).kind, "saved");
  const unnamed = await backend.log({ ...up, satellite: " " }, false);
  assert.equal(unnamed.kind === "refused" && unnamed.problem.field, "satellite");
  const via = { ...up, satellite: "ao-7", downHz: 29_450_000 };
  const logged = await backend.log(via, false);
  assert.equal(logged.kind === "saved" && logged.row.satellite, "AO-7");
  assert.equal((await backend.log(via, false)).kind, "dupe");
  for (const [query, count] of [["sat:yes", 1], ["sat:no", 1], ["sat:ao-7", 1], ["sat:so-50", 0]] as const)
    assert.equal((await backend.search(query)).length, count, query);
  const edit = (await backend.contact(logged.kind === "saved" ? logged.row.id : 0)).edit;
  assert.deepEqual([edit.satellite, edit.mhzRx], ["AO-7", "29.45"]);
});
