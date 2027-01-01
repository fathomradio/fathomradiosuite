// SPDX-License-Identifier: GPL-2.0-or-later
// The log on the page of a paired device. FathomLogger decides what it shows and takes.

const LOG_EVERY = 10000;
const LOG_MOST = 200;
/** What the radio fills in until the operator types there. */
const logTyped = { logmhz: false, logmode: false, logsent: false, logrcvd: false };
let logOn = false;
let logMost = 25;
let logAsked = 0;
let logSoon = 0;
let logKey = "";
let logSeen = "";

async function askLog(ask) {
  try {
    const got = await fetch("log", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(ask),
      signal: AbortSignal.timeout(6000),
    });
    const answer = await got.json();
    return got.ok ? answer : { problem: answer.error ?? "That failed. Try again." };
  } catch {
    return { problem: "" };
  }
}

function showLog(status) {
  const on = status.state === "in" && !!status.may_log;
  $("logbook").hidden = !on;
  if (on && status.station) logDial(status.station);
  if (on === logOn) return;
  logOn = on;
  if (on) return readLog();
  // Nothing of the log stays on a page that may not show it any more.
  logAsked++;
  clearTimeout(logSoon);
  logSeen = "";
  $("contacts").replaceChildren();
  $("entry").hidden = true;
  $("logfind").value = $("logsaid").textContent = $("wrote").textContent = "";
  logFresh();
}

const logModes = { USB: "SSB", LSB: "SSB", CW: "CW", CWR: "CW", RTTY: "RTTY", RTTYR: "RTTY", AM: "AM", FM: "FM" };

function logDial(station) {
  if (station.stale || !station.radio) return;
  if (!logTyped.logmhz) $("logmhz").value = (station.dial_hz / 1e6).toFixed(4);
  if (!logTyped.logmode) $("logmode").value = logModes[station.mode] ?? "";
  logReports();
}

function logReports() {
  const mode = $("logmode").value;
  const usual = ["CW", "RTTY"].includes(mode) ? "599" : ["FT8", "FT4"].includes(mode) ? "" : "59";
  for (const id of ["logsent", "logrcvd"]) if (!logTyped[id]) $(id).value = usual;
}

function logFresh() {
  logKey = "";
  for (const id of ["logcall", "logplace", "lognote"]) $(id).value = "";
  for (const id of Object.keys(logTyped)) logTyped[id] = false;
  $("logagain").hidden = true;
  if (last?.station) logDial(last.station);
}

async function readLog() {
  const mine = ++logAsked;
  clearTimeout(logSoon);
  if (!document.hidden) {
    const got = await askLog({ find: { text: $("logfind").value.trim(), most: logMost } });
    // An answer to an older search is dropped.
    if (mine !== logAsked) return;
    if (got.problem === undefined || got.lines) drawLog(got);
    else {
      $("logsaid").textContent = got.problem || "The logbook is not responding";
      $("entry").hidden = true;
    }
  }
  logSoon = setTimeout(readLog, LOG_EVERY);
}

function drawLog(got) {
  const lines = got.lines ?? [];
  $("entry").hidden = !got.adds;
  $("older").hidden = !got.more || logMost >= LOG_MOST;
  $("logsaid").textContent = lines.length ? "" : $("logfind").value ? "No contact matches." : "No contacts yet.";
  const key = JSON.stringify(lines);
  if (key === logSeen) return;
  logSeen = key;
  $("contacts").replaceChildren(...lines.map((c) => {
    const li = document.createElement("li");
    const call = document.createElement("strong");
    call.textContent = c.call;
    const below = document.createElement("small");
    below.textContent = [`${c.date} ${c.time.slice(0, 2)}:${c.time.slice(2, 4)}z`, c.sent && `sent ${c.sent}`, c.received && `rcvd ${c.received}`].filter(Boolean).join(" · ");
    li.append(call, [c.band, c.mode, c.place].filter(Boolean).join(" · "), below);
    return li;
  }));
}

async function logContact(again) {
  const call = $("logcall").value.trim();
  if (!call) return $("logcall").focus();
  const hz = hertz($("logmhz").value);
  if (!hz) return ($("wrote").textContent = "Enter a frequency in MHz, such as 14.025");
  // One key for one contact. When no answer came, the same one is asked for again.
  logKey ||= Array.from(crypto.getRandomValues(new Uint32Array(3)), (n) => n.toString(36)).join("");
  const value = (id) => $(id).value.trim();
  const add = {
    key: logKey, again, call, freq_hz: hz, mode: value("logmode"),
    sent: value("logsent"), received: value("logrcvd"), place: value("logplace"), note: value("lognote"),
  };
  $("logit").disabled = $("logagain").disabled = true;
  $("wrote").textContent = "";
  const got = await askLog({ add });
  $("logit").disabled = $("logagain").disabled = false;
  const done = got.added;
  $("logagain").hidden = done?.kind !== "dupe";
  if (!done) {
    $("wrote").textContent = got.problem || "No response. Select Log contact again. The contact is not added twice.";
    return;
  }
  $("wrote").textContent = ({ saved: "Logged: ", dupe: "Already in the log: " }[done.kind] ?? "") + done.text;
  if (done.kind !== "saved") return;
  logFresh();
  $("logcall").focus();
  readLog();
}

for (const id of Object.keys(logTyped)) {
  $(id).addEventListener("input", () => {
    logTyped[id] = $(id).value !== "";
    if (id === "logmode") logReports();
  });
}
// Another call is another contact.
$("logcall").addEventListener("input", () => {
  logKey = "";
  $("logagain").hidden = true;
});
$("entry").addEventListener("submit", (e) => {
  e.preventDefault();
  logContact(false);
});
$("logagain").addEventListener("click", () => logContact(true));
$("logfind").addEventListener("input", () => {
  logMost = 25;
  logAsked++;
  clearTimeout(logSoon);
  logSoon = setTimeout(readLog, 400);
});
$("older").addEventListener("click", () => {
  logMost = Math.min(LOG_MOST, logMost * 2);
  readLog();
});
