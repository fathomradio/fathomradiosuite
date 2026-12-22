// SPDX-License-Identifier: MIT
// What a paired device sees. The station decides what it may do.

const $ = (id) => document.getElementById(id);
let last = null;

function dial(hz) {
  if (!hz) return "—";
  const text = String(hz).padStart(7, "0");
  return `${text.slice(0, -6)}.${text.slice(-6, -3)}.${text.slice(-3)}`;
}

/** Hertz from what was typed: `14.025`, `14.025.500` or `14,025`. */
function hertz(text) {
  const parts = text.trim().replaceAll(",", ".").split(".");
  if (!/^\d+$/.test(parts[0]) || !/^\d{0,6}$/.test(parts.slice(1).join(""))) return null;
  return Number(parts[0]) * 1e6 + Number(parts.slice(1).join("").padEnd(6, "0"));
}

function say(text) {
  if ($("said").textContent !== text) $("said").textContent = text;
}

function link(text, bad = false) {
  if ($("link").textContent !== text) $("link").textContent = text;
  $("link").classList.toggle("bad", bad);
  $("in").classList.toggle("old", bad);
}

async function read() {
  const got = await fetch("status.json", { signal: AbortSignal.timeout(3000) });
  if (!got.ok) throw new Error(String(got.status));
  return got.json();
}

/** True when it was done. Otherwise the reason is on the page. */
async function post(path, body) {
  try {
    const got = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(5000),
    });
    say(got.ok ? "" : ((await got.json()).error ?? "That did not work"));
    return got.ok;
  } catch {
    say("The station did not answer");
    return false;
  }
}

function show(status) {
  last = status;
  for (const id of ["out", "waiting", "in"]) $(id).hidden = status.state !== id;
  if (status.state !== "in") return link(status.state === "waiting" ? "Waiting" : "Not joined");
  const s = status.station;
  link(!s ? "The station is not answering" : !s.radio ? "The radio is not answering" : "Connected", !s?.radio || s.stale);
  $("tuner").hidden = !status.may_tune;
  $("on").hidden = status.tuning;
  $("set").hidden = !status.tuning;
  if (!s) return;
  $("call").textContent = s.callsign ?? "";
  $("freq").textContent = dial(s.dial_hz);
  $("mode").textContent = s.mode;
  $("state").textContent = s.transmitting ? `Transmitting${s.by ? `, ${s.by}` : ""}` : "Receiving";
  $("state").classList.toggle("warn", s.transmitting);
  $("split").textContent = s.split_hz ? `Split: transmits on ${dial(s.split_hz)}` : "";
}

async function refresh() {
  try {
    show(await read());
  } catch {
    link("The station is not answering", true);
  }
}

async function loop() {
  await refresh();
  setTimeout(loop, 1000);
}

/** Read the station first, so an order is about the dial as it is now. */
async function tune(make) {
  try {
    show(await read());
  } catch {
    return say("The station did not answer");
  }
  const order = make(last.station);
  if (order && (await post("tune", { ...order, stamp: last.stamp }))) setTimeout(refresh, 300);
}

$("join").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (await post("join", { code: $("code").value, name: $("name").value })) {
    $("code").value = "";
    refresh();
  }
});
$("watch").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (await post("password", { password: $("password").value })) refresh();
  $("password").value = "";
});
$("on").addEventListener("click", async () => (await post("tuning", { on: true })) && refresh());
$("off").addEventListener("click", async () => (await post("tuning", { on: false })) && refresh());
$("leave").addEventListener("click", async () => (await post("leave", {})) && refresh());
$("set").addEventListener("submit", (e) => {
  e.preventDefault();
  const typed = $("mhz").value.trim();
  const mode = $("to").value || null;
  if (!typed && !mode) return say("Type a frequency or choose a mode");
  tune((station) => {
    const hz = typed ? hertz(typed) : station?.dial_hz;
    if (!hz) return say("Type the frequency in MHz, such as 14.025"), null;
    return { hz, mode };
  });
});
for (const button of document.querySelectorAll("[data-step]")) {
  button.addEventListener("click", () => tune((s) => (s?.dial_hz ? { hz: s.dial_hz + Number(button.dataset.step), mode: null } : null)));
}

// The code from the QR is after the #, which no server sees. Take it off the
// address so it is not kept in the history.
const code = new URLSearchParams(location.hash.slice(1)).get("code");
if (code) {
  $("code").value = code;
  history.replaceState(null, "", location.pathname);
}
loop();
