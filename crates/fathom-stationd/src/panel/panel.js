// SPDX-License-Identifier: MIT
// Shows the station's report once a second. It only reads.

const $ = (id) => document.getElementById(id);
const APPS = {
  fathom_cw: "FathomCW",
  fathom_digital: "FathomDigital",
  fathom_modem: "FathomModem",
  fathom_logger: "FathomLogger",
  fathom_satellite: "FathomSatellite",
  fathom_sdr: "FathomSDR",
  wsjt_x: "WSJT-X",
  station: "Station",
};
/** Reports older than this mean the station's own loop has stopped. */
const OLD_MS = 5000;

/** `14.025.000`, or a dash when no radio has said. */
function dial(hz) {
  if (!hz) return "—";
  const text = String(hz).padStart(7, "0");
  return `${text.slice(0, -6)}.${text.slice(-6, -3)}.${text.slice(-3)}`;
}

function span(ms) {
  const s = Math.round(ms / 1000);
  if (s < 90) return `${s} s`;
  const m = Math.round(s / 60);
  if (m < 90) return `${m} min`;
  const h = Math.floor(m / 60);
  return h < 48 ? `${h} h ${m % 60} min` : `${Math.floor(h / 24)} days`;
}

/** Rows of [name, value, warn]. Text only: names come from other programs. */
function rows(list, items) {
  list.replaceChildren(
    ...items.filter(Boolean).flatMap(([name, value, warn]) => {
      const dt = document.createElement("dt");
      const dd = document.createElement("dd");
      dt.textContent = name;
      dd.textContent = value;
      if (warn) dd.className = "warn";
      return [dt, dd];
    }),
  );
}

function radio({ cat, rig, radio_reason }) {
  const none = cat.radio === "none";
  $("freq").textContent = none ? "No radio" : dial(rig.freq_hz);
  $("mode").textContent = none ? "" : rig.mode;
  $("freq").parentElement.classList.toggle("old", cat.stale);
  rows($("radio"), [
    [none ? "Reason" : "Through", none ? radio_reason : cat.radio],
    !none && ["Link", cat.answering ? "Answering" : "Not answering", !cat.answering],
    !none && cat.stale && ["Dial", "Too old to use for a contact", true],
    !none && cat.last_answer_ms !== null && !cat.answering && ["Last answer", `${span(cat.last_answer_ms)} ago`],
    !none && cat.last_answer_ms === null && ["Last answer", "Never", true],
    !none && rig.split && ["Split", `Transmits on ${dial(rig.tx_freq_hz)}`],
  ]);
}

function transmit({ armed, lease, max_key_ms, watchdog_trips }) {
  rows($("transmit"), [
    ["State", !armed ? "Receive only" : lease?.keyed ? "Transmitting" : "Allowed, not transmitting", lease?.keyed],
    lease && ["In use by", lease.client],
    armed && ["Time limit", span(max_key_ms)],
    watchdog_trips > 0 && ["Cut off by the time limit", `${watchdog_trips} times`, true],
  ]);
}

function audio({ audio, audio_fault }) {
  rows($("audio"), [
    ...audio.map((a) => [
      a.direction === "capture" ? "Input" : "Output",
      `${a.device}, ${a.sample_rate_hz} Hz, ${a.channels === 1 ? "1 channel" : `${a.channels} channels`}`,
    ]),
    audio_fault && ["Problem", audio_fault, true],
    !audio.length && !audio_fault && ["Devices", "The station has no audio open"],
  ]);
}

function clock({ clock }) {
  if (!clock) return rows($("clock"), [["Reference", "None. Uses this computer's clock"]]);
  const off = clock.offset_ms;
  const late = off > 0 ? "behind" : "ahead";
  rows($("clock"), [
    ["Reference", { gps: "GPS", manual: "Set by hand" }[clock.source] ?? "This computer"],
    ["This computer", off === null ? "Not compared yet" : off === 0 ? "On time" : `${Math.abs(off)} ms ${late}`, clock.stale || Math.abs(off) >= 1000],
    clock.uncertainty_ms != null && ["Sure within", `${clock.uncertainty_ms} ms`],
    clock.stale && clock.age_ms != null && ["Last time", `${span(clock.age_ms)} ago`, true],
    clock.satellites != null && ["Satellites", String(clock.satellites)],
    clock.note && ["Note", clock.note],
  ]);
}

function apps({ clients, api }) {
  $("no-apps").hidden = clients.length > 0;
  $("apps").hidden = clients.length === 0;
  $("apps").tBodies[0].replaceChildren(
    ...clients.map((c) => {
      const tr = document.createElement("tr");
      const speaks = `${c.api.major}.${c.api.minor}`;
      const older = c.api.minor < api.minor;
      for (const text of [APPS[c.peer] ?? c.peer, c.client, c.version, older ? `${speaks} (older than the station)` : speaks]) {
        const td = document.createElement("td");
        td.textContent = text;
        tr.append(td);
      }
      return tr;
    }),
  );
}

function say(text, bad) {
  // Only a change is announced to a screen reader.
  if ($("link").textContent !== text) $("link").textContent = text;
  $("link").classList.toggle("bad", bad);
  $("panel").classList.toggle("old", bad);
}

async function refresh() {
  try {
    const got = await fetch("status.json", { signal: AbortSignal.timeout(3000) });
    if (!got.ok) throw new Error(String(got.status));
    const { age_ms, report } = await got.json();
    [radio, transmit, audio, clock, apps].forEach((show) => show(report));
    $("about").textContent = `Station ${report.version}, API ${report.api.major}.${report.api.minor}, running ${span(report.uptime_ms)}`;
    $("panel").hidden = false;
    if (age_ms > OLD_MS) say("The station has stopped updating. These values are old.", true);
    else say("Connected", false);
  } catch {
    say($("panel").hidden ? "The station is not answering." : "The station is not answering. These values are old.", true);
  }
  setTimeout(refresh, 1000);
}
refresh();
