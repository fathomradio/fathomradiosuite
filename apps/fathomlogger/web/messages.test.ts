import assert from "node:assert/strict";
import { test } from "node:test";

import { cutNumbers, DEFAULT_MESSAGES, fillMessage, fillVoice, keyStrip, nextSpeed, recordingsOf, sentMode, MESSAGES_KEY, messageKindFor, readMessages, saveMessages } from "./messages.ts";
import { previewBackend } from "./preview.ts";

const values = { myCall: "N0CALL", call: "K1ABC", rst: "599", exch: "001 MA" };

test("a template is filled from the entry line, cut when asked", () => {
  assert.deepEqual(fillMessage("{CALL} {RST} {EXCH}", values, true), { text: "K1ABC 5NN TT1 MA" });
  assert.deepEqual(fillMessage("{call}  {rst}", values, false), { text: "K1ABC 599" });
  assert.deepEqual(fillMessage("TU {MYCALL}", values, true), { text: "TU N0CALL" });
  assert.equal(cutNumbers("1900"), "1NTT");
});

test("a message with a hole in it is refused", () => {
  assert.deepEqual(fillMessage("{CALL} {RST}", { ...values, call: " " }, false), { problem: "Type a call first" });
  assert.deepEqual(fillMessage("TU {MYCALL}", { ...values, myCall: "" }, false), { problem: "Set your callsign in Settings first" });
  assert.deepEqual(fillMessage("{NAME}", values, false), { problem: "{NAME} is not a message field; use {MYCALL}, {CALL}, {RST} or {EXCH}" });
  assert.deepEqual(fillMessage("  ", values, false), { problem: "The message is empty" });
});

test("the mode picks the message set", () => {
  assert.equal(messageKindFor("cw"), "cw");
  assert.equal(messageKindFor("USB"), "voice");
  for (const mode of ["FT8", "FT4", "JS8", "PKTUSB", "DATA-U", ""]) assert.equal(messageKindFor(mode), null, mode);
  for (const mode of ["rtty", "RTTYR", "PSK31", "QPSK63", "MFSK16", "OLIVIA", "CONTESTI", "MT63"]) assert.equal(messageKindFor(mode), "digital", mode);
  assert.equal(sentMode("rttyr"), "RTTY");
  assert.equal(keyStrip(DEFAULT_MESSAGES.cw.keys).split(" · ")[0], "F1 CQ");
  assert.ok(keyStrip(DEFAULT_MESSAGES.voice.keys).includes("F4 My call · F5 · F6 · F7 Again"), "a key without a name of its own is named once");
});

test("saved sets survive a restart and fill gaps from the defaults", () => {
  const data = new Map<string, string>();
  const store = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v) };
  assert.deepEqual(readMessages(store), DEFAULT_MESSAGES);
  const changed = { ...DEFAULT_MESSAGES, cw: { ...DEFAULT_MESSAGES.cw, wpm: 30, keys: [{ key: "F1", label: "Run", text: "CQ {MYCALL}" }] } };
  saveMessages(store, changed);
  const back = readMessages(store);
  assert.equal(back.cw.wpm, 30);
  assert.equal(back.cw.keys[0].label, "Run");
  assert.equal(back.cw.keys.length, 8);
  assert.equal(back.cw.search[3].text, "{MYCALL}", "sets saved before contest mode");
  data.set(MESSAGES_KEY, JSON.stringify({ cw: { ...changed.cw, wpm: 99 } }));
  assert.equal(readMessages(store).cw.wpm, null);
  data.set(MESSAGES_KEY, "{broken");
  assert.deepEqual(readMessages(store), DEFAULT_MESSAGES);
});

const phone = { myCall: "N0CALL", call: "K1ABC/P", rst: "59", exch: "047 MA" };

test("a digital message repeats what matters and never cuts a number", () => {
  const { keys, cut } = DEFAULT_MESSAGES.digital;
  const text = (key: string) => fillMessage(keys.find((k) => k.key === key)!.text, { ...phone, rst: "599", exch: "009" }, cut);
  assert.deepEqual(text("F1"), { text: "CQ TEST N0CALL N0CALL CQ" });
  assert.deepEqual(text("F2"), { text: "K1ABC/P 599 009 009 K1ABC/P" });
});

test("a phone message says numbers and calls from single recordings", () => {
  const own = ["exchange", "n0", "n4", "n7", "ma", "n1", "k", "a", "b", "c", "slash", "p"];
  const fill = (text: string, have = own, v = phone) => fillVoice(text, v, have, (n) => `N0CALL/${n}`);
  assert.deepEqual(fill("exchange {EXCH}"), { text: "N0CALL/exchange+N0CALL/n0+N0CALL/n4+N0CALL/n7+N0CALL/ma", parts: 5 });
  assert.deepEqual(fill("{call}", own), { text: "k n1 a b c slash p".split(" ").map((n) => `N0CALL/${n}`).join("+"), parts: 7 });
  assert.deepEqual(fill("cq"), { text: "N0CALL/cq", parts: 1 }, "the sender knows whether it has one of its own");
  assert.deepEqual(fill("exchange {EXCH}", own.filter((n) => n !== "n4")), { problem: "Record “n4” first, in Voice recording under Tools" });
  assert.deepEqual(fill("exchange {EXCH}", own, { ...phone, exch: "" }), { problem: "Fill in the exchange sent first" });
  assert.ok("problem" in fill("two words!") && "problem" in fill(" "));
  assert.ok("problem" in fill("{EXCH}", own, { ...phone, exch: "0".repeat(33) }), "no more than the sender joins");
});

test("the recordings to make are those that the keys need", () => {
  const of = (...texts: string[]) => recordingsOf(texts.map((text, i) => ({ key: `F${i + 1}`, label: "", text })));
  assert.deepEqual(of("cq", "exchange", "cq"), ["cq", "exchange"]);
  assert.deepEqual(of("exchange {RST}").slice(0, 3), ["exchange", "n0", "n1"]);
  assert.equal(of("{EXCH}").length, 36);
  assert.equal(of("{CALL}").at(-1), "slash");
});

test("the speed keys stay in what a message may ask for", () => {
  assert.equal(nextSpeed(null, 2), 26);
  assert.equal(nextSpeed(60, 2), 60);
  assert.equal(nextSpeed(6, -2), 5);
});

test("the preview sends nothing", async () => {
  const backend = previewBackend();
  assert.deepEqual(await backend.sendMessage("cw", "CQ TEST N0CALL", "F1 CQ", null), {
    kind: "refused",
    problem: "The preview sends nothing; messages go out from the window",
  });
  assert.equal(await backend.stopMessages(null), false);
});
