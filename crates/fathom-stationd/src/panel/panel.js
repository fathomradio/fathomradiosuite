// SPDX-License-Identifier: GPL-2.0-or-later
// Shows the station's report once a second. The one thing it sends is the
// operator's answer to an app that asks to follow something.

const $ = (id) => document.getElementById(id);
const APPS = {
  fathom_cw: "FathomCW",
  fathom_digital: "FathomDigital",
  fathom_modem: "FathomModem",
  fathom_logger: "FathomLogger",
  fathom_satellite: "FathomSatellite",
  fathom_sdr: "FathomSDR",
  plugin: "Plugin",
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
  turning(none ? null : rig);
  $("mode").textContent = none ? "" : rig.mode;
  $("freq").parentElement.classList.toggle("old", cat.stale);
  rows($("radio"), [
    [none ? "Reason" : "Connection", none ? radio_reason : cat.radio],
    !none && ["Status", cat.answering ? "Connected" : "Not answering", !cat.answering],
    !none && cat.stale && ["Frequency", "Out of date. Do not log it", true],
    !none && cat.last_answer_ms !== null && !cat.answering && ["Last reading", `${span(cat.last_answer_ms)} ago`],
    !none && cat.last_answer_ms === null && ["Last reading", "Never", true],
    !none && rig.split && ["Split", `Transmits on ${dial(rig.tx_freq_hz)}`],
  ]);
}

function transmit({ armed, lease, max_key_ms, watchdog_trips, tx_stopped }) {
  $("tx-buttons").hidden = !armed;
  $("tx-stop").hidden = !!tx_stopped;
  $("tx-allow").hidden = !tx_stopped;
  rows($("transmit"), [
    ["State", !armed ? "Receive only" : tx_stopped ? "Stopped. No app can transmit" : lease?.keyed ? "Transmitting" : "Ready. Not transmitting", tx_stopped || lease?.keyed],
    lease && ["In use by", lease.client],
    armed && ["Time limit", span(max_key_ms)],
    watchdog_trips > 0 && ["Stopped by the time limit", watchdog_trips === 1 ? "once" : `${watchdog_trips} times`, true],
  ]);
}

function audio({ audio, audio_fault }) {
  rows($("audio"), [
    ...audio.map((a) => [
      a.direction === "capture" ? "Input" : "Output",
      `${a.device}, ${a.sample_rate_hz} Hz, ${a.channels === 1 ? "1 channel" : `${a.channels} channels`}`,
    ]),
    audio_fault && ["Problem", audio_fault, true],
    !audio.length && !audio_fault && ["Devices", "No sound device is open"],
  ]);
}

function clock({ clock }) {
  $("place-box").hidden = clock?.source !== "gps";
  if (!clock) return rows($("clock"), [["Reference", "This computer's clock"]]);
  const off = clock.offset_ms;
  const late = off > 0 ? "behind" : "ahead";
  rows($("clock"), [
    ["Reference", clock.broadcast ?? { gps: "GPS", manual: "Set manually" }[clock.source] ?? "This computer"],
    ["This computer", off === null ? "Not checked yet" : off === 0 ? "On time" : `${Math.abs(off)} ms ${late}`, clock.stale || Math.abs(off) >= 1000],
    clock.uncertainty_ms != null && ["Accuracy", `±${clock.uncertainty_ms} ms`],
    clock.stale && clock.age_ms != null && ["Last reading", `${span(clock.age_ms)} ago`, true],
    clock.satellites != null && ["Satellites", String(clock.satellites)],
    clock.note && ["Note", clock.note],
  ]);
}

/** Moving the clock asks for the system's password. Its answer comes with a later report. */
let correctSaid = "";
function correction({ can, why, waiting, late_ms, done }, { clock }) {
  $("correct-box").hidden = !clock;
  if (!clock) return;
  $("correct").disabled = !can;
  const serial = clock.source === "gps" && can ? ` A receiver's times come late by up to half a second${clock.uncertainty_ms === 500 ? "" : "; its known delay is counted in"}.` : "";
  const text = waiting
    ? "Enter your password in the system prompt."
    : can
      ? `Moves this computer's clock by ${clock.offset_ms} ms once. Your system asks for a password first.${serial}`
      : late_ms !== null
        ? `The network keeps this clock right, so the receiver's times come ${late_ms} ms late. Start the station with --gps-delay-ms ${late_ms} to count that in elsewhere.`
        : why && `Not available: ${why}.`;
  const all = [correctSaid, text].filter(Boolean).join(" ");
  if ($("correct-why").textContent !== all) $("correct-why").textContent = all;
  $("correct-done").replaceChildren(
    ...done.map(({ ago_ms, text: what }) => {
      const li = document.createElement("li");
      li.textContent = `${what}, ${span(ago_ms)} ago`;
      return li;
    }),
  );
}
$("correct").addEventListener("click", async () => {
  $("correct").disabled = true;
  try {
    const got = await fetch("clock", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ do: "correct" }),
      signal: AbortSignal.timeout(3000),
    });
    correctSaid = got.ok ? "" : `Clock not set: ${(await got.text()).trim()}.`;
  } catch {
    correctSaid = "The station is not responding.";
  }
});

const mhz = (hz) => (hz / 1e6).toFixed(3);
/** The request or lease on screen. A click answers this one and no other. */
let shown = null;

function tracking({ tracking: t, clients }) {
  $("tracking").hidden = !t;
  if (!t) {
    shown = null;
    $("tracking-problem").textContent = "";
    return;
  }
  if (shown !== t.lease) $("tracking-problem").textContent = "";
  shown = t.lease;
  const app = clients.find((c) => c.client === t.client);
  const who = APPS[app?.peer] ?? t.client;
  const parts = [t.receive && "tune the receiver", t.uplink && "set the transmit frequency", t.rotator && "turn the antenna"].filter(Boolean).join(", ").replace(/, ([^,]*)$/, " and $1");
  const what = t.granted ? `${who} is following ${t.target}` : `${who} asks to ${parts} to follow ${t.target}`;
  if ($("tracking-what").textContent !== what) $("tracking-what").textContent = what;
  rows($("tracking-list"), [
    t.receive && ["Receiver", `${mhz(t.receive.low_hz)} to ${mhz(t.receive.high_hz)} MHz`],
    t.rotator && ["Antenna", "Follows the satellite. Make sure nobody is near the antenna"],
    t.uplink
      ? ["Transmitter", `Sets split to ${mhz(t.uplink.low_hz)} to ${mhz(t.uplink.high_hz)} MHz. It never transmits, and restores your settings afterwards`]
      : ["Transmitter", "Not used"],
    [t.granted ? "Ends in" : "Request ends in", span(t.left_ms)],
  ]);
  $("allow").hidden = $("refuse").hidden = t.granted;
  $("stop").hidden = !t.granted;
}

/** Send the operator's answer, and say so when the station did not take it. */
async function post(path, body, problem) {
  try {
    const got = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(3000),
    });
    // 409 comes with the reason.
    $(problem).textContent = got.ok ? "" : got.status === 409 ? `Not done: ${await got.text()}.` : "The station rejected that. Try again.";
  } catch {
    $(problem).textContent = "The station is not responding.";
  }
}
for (const what of ["allow", "refuse", "stop"]) $(what).addEventListener("click", () => shown !== null && post("tracking", { do: what, lease: shown }, "tracking-problem"));
for (const what of ["stop", "allow"]) $(`tx-${what}`).addEventListener("click", () => post("transmit", { do: what }, "tx-problem"));

/** The pointing request on screen. A press answers this one and no other. */
let asked = null;
const degrees = (d) => `${Math.round(d)}°`;

function pointing({ pointing: p, rotator: r, clients }) {
  $("pointing").hidden = !p;
  if (!p) {
    asked = null;
    $("pointing-problem").textContent = "";
    return;
  }
  const fresh = asked !== p.id;
  if (fresh) $("pointing-problem").textContent = "";
  asked = p.id;
  const who = APPS[clients.find((c) => c.client === p.client)?.peer] ?? p.client;
  const what = p.over ? p.note : p.turning ? `Turning to ${p.target}` : `${who} asks to point the antenna at ${p.target}`;
  if ($("pointing-what").textContent !== what) $("pointing-what").textContent = what;
  const way = p.to && r ? p.to.azimuth_deg - r.azimuth_deg : 0;
  rows($("pointing-list"), [
    ["Bearing", `${degrees(p.azimuth_deg)}${p.long_path ? ", long path" : ""}`],
    r && ["Current direction", degrees(r.azimuth_deg)],
    p.to && [p.turning ? "Turning to" : "Would turn to", `${degrees(p.to.azimuth_deg)}, ${degrees(Math.abs(way))} ${way < 0 ? "counterclockwise" : "clockwise"}`],
    p.to && !p.turning && ["Before you turn it", "Make sure nobody is near the antenna"],
    !p.over && p.note && ["Problem", p.note, true],
    !p.over && !p.turning && ["Request ends in", span(p.left_ms)],
  ]);
  $("point-turn").hidden = p.over || p.turning;
  // One that has just replaced another must not take the press meant for it.
  $("point-turn").disabled = !p.to || fresh;
  $("point-ignore").hidden = p.over || p.turning;
  $("point-stop").hidden = !p.turning;
}
for (const what of ["turn", "ignore", "stop"]) $(`point-${what}`).addEventListener("click", () => asked !== null && post("point", { do: what, id: asked }, "pointing-problem"));

function rotator({ rotator: r }) {
  $("rotator-box").hidden = !r;
  if (!r) return;
  rows($("rotator"), [
    ["Azimuth", `${r.azimuth_deg.toFixed(1)}°`],
    ["Elevation", `${r.elevation_deg.toFixed(1)}°`],
    r.stale && ["Status", "Not answering. Showing the last position", true],
  ]);
}

/** What each decoder program does, and when it was last heard. */
function decoders({ decoders: list = [] }) {
  $("decoders-none").hidden = list.length > 0;
  rows($("decoders"), list.map((d) => {
    const quiet = d.heard_ms > 30_000;
    const doing = quiet ? `No data for ${span(d.heard_ms)}` : d.transmitting ? "Transmitting" : d.tx_enabled ? "Transmit enabled" : d.decoded_ms == null ? "No decodes yet" : `Last decode ${span(d.decoded_ms)} ago`;
    return [APPS[d.program] ?? d.program, [d.dial_hz && dial(d.dial_hz), d.mode, doing].filter(Boolean).join(", "), quiet || d.transmitting];
  }));
}

/** What other programs of this computer offer to listen to. */
function streams(list) {
  $("streams-box").hidden = !list.length;
  rows($("streams"), list.map((s) => [
    s.name,
    [s.audio && `audio at ${s.audio} Hz`, s.iq && `I/Q at ${s.iq} Hz`, `from ${s.from}`].filter(Boolean).join(", "),
  ]));
}

const EVENTS = {
  app_joined: (who) => `${who} connected`,
  app_left: (who) => `${who} disconnected`,
  radio_lost: () => "The radio stopped answering",
  radio_back: () => "The radio is answering again",
  transmit_began: (who) => `${who} started using the transmitter`,
  transmit_ended: (who) => `${who} stopped using the transmitter`,
  watchdog: () => "The time limit ended a transmission",
  transmit_stopped: (_, by) => (by ? `Transmitting was stopped from ${by}` : "You stopped transmitting"),
  transmit_allowed: () => "You allowed transmitting",
  decoder_found: (who) => `${who} found`,
  decoder_gone: (who) => `${who} closed`,
  audio_fault: () => "Audio failed",
  clock_lost: () => "Clock reference lost",
  clock_back: () => "Clock reference is back",
  copies_failed: (who) => `Reports cannot be forwarded to ${who}`,
  tracking_began: (who) => `${who} started tracking`,
  tracking_ended: (who) => `${who} stopped tracking`,
  radio_in_the_way: (_, why) => `Did not transmit: ${why}`,
  antenna_turns: () => "Antenna started turning",
  antenna_stopped: () => "Antenna stopped",
  rule_done: (_, what) => `Rule applied: ${what}`,
  rule_stopped: (_, what) => `Stopped transmitting by rule ${what}`,
  activity: (who, line) => `${who}: ${line}`,
  activity_failed: (who, line) => `${who}: ${line}`,
};
const BAD = ["radio_in_the_way", "radio_lost", "watchdog", "transmit_stopped", "audio_fault", "clock_lost", "copies_failed", "activity_failed", "rule_stopped"];
/** What takes back each of these. Stopping the transmitter is the operator's own doing. */
const MENDS = { radio_lost: "radio_back", clock_lost: "clock_back", watchdog: null, audio_fault: null, copies_failed: null, activity_failed: null, rule_stopped: null };
let told = "";
/** Problems up to this moment were seen, or were there before the page was opened. */
let seenAt = Date.now();
const words = (e) => (EVENTS[e.kind] ?? (() => "Something changed"))(APPS[e.peer ?? e.name] ?? (e.name || "An app"), e.name);
const clockTime = (e) => new Date(Date.now() - e.ago_ms).toISOString().slice(11, 19);

/** Puts the newest problem over the page until it is seen or over. */
function notice(list) {
  const at = list.findIndex((e, n) => e.kind in MENDS && Date.now() - e.ago_ms > seenAt && !list.slice(0, n).some((later) => later.kind === MENDS[e.kind]));
  $("notice").hidden = at < 0;
  const what = at < 0 ? "" : `${clockTime(list[at])} ${words(list[at])}`;
  // The second may round either way, and only a new problem is announced.
  if ($("notice-what").textContent.slice(9) !== what.slice(9)) $("notice-what").textContent = what;
}
$("notice-close").addEventListener("click", () => {
  seenAt = Date.now();
  $("notice").hidden = true;
  $("notice-what").textContent = "";
});

const keep = (key, on) => {
  try {
    localStorage.setItem(key, on ? "on" : "");
  } catch {
    // Without storage the choice lasts as long as the page.
  }
};
const kept = (key) => {
  try {
    return localStorage.getItem(key) === "on";
  } catch {
    return false;
  }
};
$("events-bad").checked = kept("station.events.bad");
$("events-float").checked = kept("station.events.float");
$("events-box").classList.toggle("floating", $("events-float").checked);
$("events-bad").addEventListener("change", (e) => {
  keep("station.events.bad", e.target.checked);
  told = "";
});
$("events-float").addEventListener("change", (e) => {
  keep("station.events.float", e.target.checked);
  $("events-box").classList.toggle("floating", e.target.checked);
});

/** What changed lately, newest first, by this computer's clock in UTC. */
function events({ events: all = [] }) {
  notice(all);
  const only = $("events-bad").checked;
  const list = only ? all.filter((e) => BAD.includes(e.kind)) : all;
  $("no-events").hidden = list.length > 0;
  $("no-events").textContent = only && all.length ? "No recent problems." : "No events since the station started.";
  // Rebuilt only when there is something new, so that it can be read and copied.
  const mark = JSON.stringify([only, list.map((e) => [e.kind, e.name, e.peer])]);
  if (mark === told) return;
  told = mark;
  $("events").replaceChildren(
    ...list.map((e) => {
      const item = document.createElement("li");
      const time = document.createElement("time");
      time.textContent = clockTime(e);
      item.append(time, ` ${words(e)}`);
      if (BAD.includes(e.kind)) item.className = "warn";
      return item;
    }),
  );
}

/** Who gets copies of what the decoders report. */
function forwards({ forwards: list = [] }) {
  $("forwards-box").hidden = !list.length;
  rows($("forwards"), list.map((f) => [
    f.name,
    f.problem ? `Not sent: ${f.problem}` : f.last_ms == null ? "Nothing sent yet" : `${f.sent} sent, last ${span(f.last_ms)} ago`,
    !!f.problem,
  ]));
}

const DOES = {
  off: "Not running",
  quiet: "Radio is not answering",
  receives: "Receiving",
  transmits: "Transmitting",
  unsure: "May still be transmitting. Its station ended during a transmission, so other radios are blocked",
};
let radiosShown = "";

/** The radios that take turns to transmit. Text only: names are the operator's. */
function radios({ radios: list = [] }) {
  $("radios-box").hidden = !list.length;
  // Rebuilt only when something is new, so that a button keeps the focus.
  const mark = JSON.stringify(list, (key, value) => (key === "decoded_ms" && value != null ? Math.floor(value / 5000) : value));
  if (mark === radiosShown) return;
  radiosShown = mark;
  const make = (tag, text, name) => {
    const el = document.createElement(tag);
    if (text) el.textContent = text;
    if (name) el.className = name;
    return el;
  };
  const focus = document.activeElement?.dataset?.radio;
  $("radios").replaceChildren(
    ...list.map((r, at) => {
      const item = make("li");
      const name = make("p", "", "name");
      if (r.panel && !r.this) {
        const link = make("a", r.name);
        link.href = `http://${r.panel}/`;
        name.append(link);
      } else name.append(r.name);
      if (r.this) name.append(make("small", "This station"));
      const does = make("p", "", r.state === "unsure" || r.state === "transmits" ? "warn" : "");
      does.append([r.freq_hz && dial(r.freq_hz), r.mode, DOES[r.state] ?? "Unknown"].filter(Boolean).join(", "));
      const more = [
        r.state !== "off" && !r.armed && r.state !== "unsure" && "Receive only",
        r.together && "May transmit at the same time as another radio",
        r.shares?.length && `Shares ${r.shares.join(", ")}`,
        r.follows && (r.paused ? `Not following ${r.follows}: ${r.paused}` : `Follows ${r.follows}`),
        r.decoders > 0 && (r.decoded_ms == null ? "Decoder: no decodes yet" : `Decoder: last decode ${span(r.decoded_ms)} ago`),
      ].filter(Boolean);
      if (more.length) does.append(make("small", more.join(". ")));
      const buttons = make("p", "", "buttons");
      const button = (text, label, path, body) => {
        const b = make("button", text);
        b.type = "button";
        b.setAttribute("aria-label", label);
        b.dataset.radio = `${body.do} ${r.name}`;
        b.addEventListener("click", () => post(path, body, "radios-problem"));
        buttons.append(b);
      };
      const of = (what) => ({ do: what, name: r.name });
      if (r.state === "unsure") button("Confirm it is not transmitting", `Confirm that ${r.name} is not transmitting`, "radios", of("clear"));
      if (r.this && r.follows) {
        if (r.paused) button("Follow", `Follow ${r.follows}`, "follow", { do: "follow" });
        else button("Stop following", `Stop following ${r.follows}`, "follow", { do: "pause" });
      }
      if (at > 0) button("↑", `Move ${r.name} up`, "radios", of("up"));
      if (at < list.length - 1) button("↓", `Move ${r.name} down`, "radios", of("down"));
      if (r.state === "off") button("Remove", `Remove ${r.name}`, "radios", of("forget"));
      item.append(name, does, buttons);
      return item;
    }),
  );
  if (focus) [...$("radios").querySelectorAll("button")].find((b) => b.dataset.radio === focus)?.focus();
}

/** The other dial of the radio, when its VFO was named. */
function second({ second: s, lease }) {
  $("second-box").hidden = !s;
  if (!s) return;
  $("second").textContent = s.freq_hz ? `${dial(s.freq_hz)} ${s.mode ?? ""}`.trim() : "—";
  const old = s.age_ms != null && s.age_ms > 10000 ? `read ${span(s.age_ms)} ago` : "";
  $("second-more").textContent = [`Second VFO, ${s.vfo}`, s.selected ? "selected on the radio" : old].filter(Boolean).join(", ");
  $("swap").disabled = !!lease || !s.freq_hz || !!s.selected;
  $("second-problem").textContent = s.problem ?? "";
}
$("swap").addEventListener("click", () => post("second", { do: "swap" }, "second-problem"));

/** S9 is 0 dB and one S unit is 6 dB. */
function strength(db) {
  if (db > 0) return `S9 +${db} dB`;
  return `S${Math.max(0, 9 + Math.ceil(db / 6))}`;
}

/** Why the station did not do something, from the page or from the station. */
let radioSaid = "";
let antennasShown = "";

/** The meter, the clarifier and the antenna, where the radio has them. */
function extras({ extras: x = {}, lease }) {
  $("signal-box").hidden = x.signal_db == null;
  if (x.signal_db != null) {
    $("signal").value = x.signal_db;
    $("signal-says").textContent = strength(x.signal_db);
  }
  $("rit-box").hidden = x.rit_hz == null;
  $("rit").textContent = x.rit_hz ? `${x.rit_hz > 0 ? "+" : "−"}${Math.abs(x.rit_hz)} Hz` : "off";
  $("rit").dataset.hz = String(x.rit_hz ?? 0);
  const names = x.antennas ?? [];
  $("antenna-box").hidden = names.length === 0;
  const mark = JSON.stringify(names);
  if (mark !== antennasShown) {
    antennasShown = mark;
    $("antennas").replaceChildren(
      ...names.map((name) => {
        const b = document.createElement("button");
        b.type = "button";
        b.textContent = name;
        b.addEventListener("click", () => post("radio", { do: "antenna", name }, "radio-problem"));
        return b;
      }),
    );
  }
  for (const b of $("antennas").children) {
    b.setAttribute("aria-pressed", String(b.textContent === x.antenna));
    b.disabled = !!lease;
  }
}
for (const b of document.querySelectorAll("[data-rit]")) {
  b.addEventListener("click", () => {
    const by = Number(b.dataset.rit);
    void post("radio", { do: "rit", hz: by === 0 ? 0 : Number($("rit").dataset.hz) + by }, "radio-problem");
  });
}

/** Digits of the dial, counted from the ones. The marked one is turned. */
let digit = 2;
/** Where the operator sent the radio, until its report has caught up. */
let sent = null;
let sending = false;
let rigNow = null;
let shownDial = "";

/** Amateur bands with the widest edges in use anywhere, in kilohertz. */
const BANDS = [["160 m", 1800, 2000], ["80 m", 3500, 4000], ["60 m", 5250, 5450], ["40 m", 7000, 7300], ["30 m", 10100, 10150], ["20 m", 14000, 14350], ["17 m", 18068, 18168], ["15 m", 21000, 21450], ["12 m", 24890, 24990], ["10 m", 28000, 29700], ["6 m", 50000, 54000], ["2 m", 144000, 148000], ["70 cm", 420000, 450000], ["23 cm", 1240000, 1300000]];
/** Where the radio last was on each band while this page was open. */
const lastOn = {};
const MODES = ["LSB", "USB", "CW", "CWR", "AM", "FM", "WFM", "RTTY", "RTTYR", "PKTLSB", "PKTUSB", "DATA"];
const bandOf = (hz) => BANDS.find(([, low, high]) => hz >= low * 1000 && hz <= high * 1000)?.[0] ?? "";
const option = (value, text) => Object.assign(document.createElement("option"), { value, textContent: text });
$("tune-band").append(option("", "Out of band"), ...BANDS.map(([name]) => option(name, name)));

/** The dial with its digits, and what can turn it. */
function turning(rig) {
  rigNow = rig;
  const hz = rig?.freq_hz;
  $("tune-box").hidden = !hz;
  $("freq").classList.toggle("turns", !!hz);
  if (!hz) {
    sent = null;
    shownDial = "";
    $("freq").removeAttribute("tabindex");
    $("freq").textContent = rig ? dial(0) : "No radio";
    return;
  }
  $("freq").tabIndex = 0;
  if (sent && (sent.hz === hz || Date.now() > sent.until)) sent = null;
  const band = bandOf(hz);
  if (band) lastOn[band] = hz;
  if (document.activeElement !== $("tune-band")) $("tune-band").value = band;
  if (document.activeElement !== $("tune-mode")) {
    const modes = MODES.includes(rig.mode) ? MODES : [rig.mode, ...MODES];
    if ($("tune-mode").options.length !== modes.length || $("tune-mode").options[0].value !== modes[0]) {
      $("tune-mode").replaceChildren(...modes.map((m) => option(m, m)));
    }
    $("tune-mode").value = rig.mode;
  }
  digits();
}

function digits() {
  const hz = sent?.hz ?? rigNow.freq_hz;
  const text = dial(hz);
  if (shownDial === `${text} ${digit}`) return;
  shownDial = `${text} ${digit}`;
  let place = text.replaceAll(".", "").length;
  $("freq").replaceChildren(
    ...[...text].map((c) => {
      if (c === ".") return c;
      place -= 1;
      const span = document.createElement("span");
      span.textContent = c;
      span.dataset.place = String(place);
      if (place === digit) span.className = "at";
      return span;
    }),
  );
  $("freq").setAttribute("aria-valuenow", String(hz));
  const step = 10 ** digit;
  const said = step >= 1e6 ? `${step / 1e6} MHz` : step >= 1e3 ? `${step / 1e3} kHz` : `${step} Hz`;
  $("freq").setAttribute("aria-valuetext", `${text}, step ${said}`);
  $("tune-down").textContent = `− ${said}`;
  $("tune-up").textContent = `+ ${said}`;
}

/** Send the radio there. While one answer is awaited, only the last wish is kept. */
async function goTo(hz, mode) {
  sent = { hz, mode: mode ?? sent?.mode, until: Date.now() + 4000 };
  digits();
  if (sending) return;
  sending = true;
  let done;
  while (sent && done !== sent) {
    done = sent;
    const body = { do: "tune", freq_hz: done.hz };
    if (done.mode) body.mode = done.mode;
    await post("radio", body, "radio-problem");
  }
  sending = false;
  if (sent) sent.mode = undefined;
}
function turn(by) {
  if (!rigNow?.freq_hz) return;
  const hz = (sent?.hz ?? rigNow.freq_hz) + by * 10 ** digit;
  if (hz >= 1000) void goTo(hz);
}
/** Mark another digit, up to one more than the frequency has. */
function mark(place) {
  if (!rigNow?.freq_hz) return;
  digit = Math.max(0, Math.min(place, String(rigNow.freq_hz).length - 1));
  digits();
}
$("tune-down").addEventListener("click", () => turn(-1));
$("tune-up").addEventListener("click", () => turn(1));
$("freq").addEventListener("click", (e) => e.target.dataset.place && mark(Number(e.target.dataset.place)));
$("freq").addEventListener("wheel", (e) => {
  if (!e.target.dataset.place || !e.deltaY) return;
  e.preventDefault();
  mark(Number(e.target.dataset.place));
  turn(e.deltaY < 0 ? 1 : -1);
}, { passive: false });
$("freq").addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.altKey || e.metaKey) return;
  const act = { ArrowUp: () => turn(1), ArrowDown: () => turn(-1), PageUp: () => turn(10), PageDown: () => turn(-10), ArrowLeft: () => mark(digit + 1), ArrowRight: () => mark(digit - 1) }[e.key];
  if (!act) return;
  e.preventDefault();
  act();
});
$("tune-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const text = $("tune-to").value.trim().replace(",", ".");
  // `14.025.300`, as the dial shows it, or megahertz.
  const mhz = /^\d+(\.\d{3}){2}$/.test(text) ? Number(text.replaceAll(".", "")) / 1e6 : /^\d+(\.\d*)?$/.test(text) ? Number(text) : NaN;
  const hz = Math.round(mhz * 1e6);
  if (!(hz >= 1000 && hz <= 3e11)) return void ($("radio-problem").textContent = "Enter the frequency in MHz, such as 14.025.");
  $("tune-to").value = "";
  void goTo(hz);
});
$("tune-band").addEventListener("change", (e) => {
  const band = BANDS.find(([name]) => name === e.target.value);
  e.target.blur();
  if (band) void goTo(lastOn[band[0]] ?? band[1] * 1000);
});
$("tune-mode").addEventListener("change", (e) => {
  const mode = e.target.value;
  e.target.blur();
  if (MODES.includes(mode) && rigNow) void goTo(sent?.hz ?? rigNow.freq_hz, mode);
});

/** What the station does beside its report. Its words are only shown when they are new. */
function beside({ scan, held, said }) {
  $("scan").textContent = scan ? "Stop scan" : "Scan memories";
  $("scan").dataset.on = scan ? "1" : "";
  const at = scan ? (held ? `Signal found on ${scan}` : `Listening on ${scan}`) : "";
  if ($("scan-at").textContent !== at) $("scan-at").textContent = at;
  if (said !== radioSaid) {
    radioSaid = said;
    const scans = said.startsWith("The scan");
    $("memories-problem").textContent = scans ? `${said}.` : "";
    $("radio-problem").textContent = said && !scans ? `Not done: ${said}.` : "";
  }
}
$("scan").addEventListener("click", () => {
  if ($("scan").dataset.on) return void post("radio", { do: "stop_scan" }, "memories-problem");
  const above = $("scan-above").value;
  void post("radio", { do: "scan", dwell_s: Number($("scan-dwell").value), above_db: above === "" ? null : Number(above) }, "memories-problem");
});

/** The operator's frequencies. Each answer is the whole list. */
async function memories(wants) {
  let list;
  try {
    const got = await fetch("memories", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(wants),
      signal: AbortSignal.timeout(3000),
    });
    if (!got.ok) {
      $("memories-problem").textContent = got.status === 409 ? `Not done: ${await got.text()}.` : "The station rejected that. Try again.";
      return false;
    }
    list = await got.json();
  } catch {
    $("memories-problem").textContent = "The station is not responding.";
    return false;
  }
  $("memories-problem").textContent = "";
  $("scan-box").hidden = list.length < 2;
  $("memories").replaceChildren(
    ...list.map(({ name, freq_hz, mode }) => {
      const item = document.createElement("li");
      const what = document.createElement("p");
      what.className = "name";
      what.textContent = name;
      const small = document.createElement("small");
      small.textContent = `${dial(freq_hz)} ${mode ?? ""}`.trim();
      what.append(small);
      const buttons = document.createElement("p");
      buttons.className = "buttons";
      const button = (text, click) => {
        const b = document.createElement("button");
        b.type = "button";
        b.textContent = text;
        b.setAttribute("aria-label", `${text} ${name}`);
        b.addEventListener("click", click);
        buttons.append(b);
      };
      button("Tune", () => post("radio", { do: "go", name }, "memories-problem"));
      button("Remove", () => memories({ do: "remove", name }));
      item.append(what, buttons);
      return item;
    }),
  );
  return true;
}
$("memory-keep").addEventListener("click", async () => {
  if (await memories({ do: "keep", name: $("memory-name").value })) $("memory-name").value = "";
});
void memories({ do: "list" });

let recorded = [];
const LENGTH = (s) => (s < 59.5 ? `${Math.round(s)} s` : s < 3570 ? `${Math.round(s / 60)} min` : `${(s / 3600).toFixed(1)} h`);
const RECORDED = { audio: "Audio", iq: "I/Q", contact: "Contact" };
/** The list tells where files are, so the page asks for it with a POST. */
async function recordings(wants = { do: "list" }) {
  try {
    const got = await fetch("recordings", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(wants),
      signal: AbortSignal.timeout(6000),
    });
    if (!got.ok) return void ($("recordings-problem").textContent = `${await got.text()}.`);
    recorded = await got.json();
    $("recordings-problem").textContent = "";
    showRecordings();
  } catch {
    $("recordings-problem").textContent = "The station is not responding.";
  }
}
function showRecordings() {
  const words = $("recordings-find").value.toLowerCase().split(/\s+/).filter(Boolean);
  const told = recorded.map((r) => {
    const file = r.file.split(/[/\\]/).pop();
    const when = r.start_ms > 0 ? `${new Date(r.start_ms).toISOString().slice(0, 16).replace("T", " ")} UTC` : "";
    const what = [r.freq_hz && `${(r.freq_hz / 1e6).toFixed(3)} MHz`, r.mode, RECORDED[r.kind], r.seconds > 0 && LENGTH(r.seconds), r.from].filter(Boolean).join(" · ");
    return { r, file, lines: [when, what, r.file], text: [file, r.call, r.note, when, what].join(" ").toLowerCase() };
  });
  const fits = told.filter((t) => words.every((w) => t.text.includes(w)));
  $("recordings-none").textContent = !recorded.length ? "No recordings yet." : !fits.length ? "No recording matches." : fits.length > 50 ? `Showing the newest 50 of ${fits.length}.` : "";
  $("recordings").replaceChildren(
    ...fits.slice(0, 50).map(({ r, file, lines }) => {
      const item = document.createElement("li");
      const what = document.createElement("p");
      what.className = "name";
      what.textContent = r.call || r.note || file;
      for (const line of [...lines, r.bytes === null && "File not found."].filter(Boolean)) {
        const small = document.createElement("small");
        small.textContent = line;
        what.append(small);
      }
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = "Remove from list";
      b.setAttribute("aria-label", `Remove ${file} from the list. Keep the file`);
      b.addEventListener("click", () => recordings({ do: "forget", id: r.id }));
      item.append(what, b);
      return item;
    }),
  );
}
$("recordings-box").addEventListener("toggle", (e) => e.target.open && recordings());
$("recordings-find").addEventListener("input", showRecordings);

/** The words that say something to an operator. The others are left out. */
const ABILITIES = {
  STRENGTH: "signal", SWR: "SWR", RFPOWER_METER_WATTS: "power in watts", VD_METER: "supply", TEMP_METER: "temperature", ALC: "ALC", ID_METER: "current",
  RFPOWER: "power", AF: "volume", RF: "RF gain", SQL: "squelch", MICGAIN: "microphone gain", KEYSPD: "keyer speed", CWPITCH: "CW pitch", PREAMP: "preamplifier", ATT: "attenuator", AGC: "AGC", COMP: "compressor", NR: "noise reduction", NB: "noise blanker", MONITOR_GAIN: "monitor",
  TUNER: "tuner", VOX: "VOX", FBKIN: "full break-in", SBKIN: "semi break-in", ANF: "automatic notch", MN: "manual notch", TONE: "tone", TSQL: "tone squelch", LOCK: "dial lock", RIT: "RIT", XIT: "XIT", SATMODE: "satellite mode",
};
const AMPLIFIER = { off: "Off", on: "On", standby: "Standby", operate: "Operate", unknown: "Not reported" };
/** The amplifier on ampctld, and the radio's own tuner. */
function amplifier({ amplifier: a, extras: x, lease }) {
  $("tuner-box").hidden = x?.tuner == null;
  for (const b of document.querySelectorAll("[data-tuner]")) {
    b.setAttribute("aria-pressed", String((b.dataset.tuner === "in") === x?.tuner));
    b.disabled = !!lease;
  }
  $("amplifier-box").hidden = !a;
  if (!a) return;
  rows($("amplifier"), [
    ["State", AMPLIFIER[a.state] ?? "Not answering", !a.state],
    a.power_w != null && ["Power", `${a.power_w} W`],
    a.swr_hundredths != null && ["SWR", (a.swr_hundredths / 100).toFixed(1)],
    a.fault && ["Fault", a.fault],
    a.problem && ["Problem", a.problem, true],
  ]);
  for (const b of document.querySelectorAll("[data-amplifier]")) b.setAttribute("aria-pressed", String(b.dataset.amplifier === a.state));
}
for (const b of document.querySelectorAll("[data-tuner]")) b.addEventListener("click", () => post("radio", { do: "tuner", on: b.dataset.tuner === "in" }, "radio-problem"));
for (const b of document.querySelectorAll("[data-amplifier]")) b.addEventListener("click", () => post("radio", { do: "amplifier", operate: b.dataset.amplifier === "operate" }, "amplifier-problem"));

let canShown = "";
function abilities({ extras }) {
  const can = extras?.can;
  const mark = JSON.stringify(can ?? null);
  if (mark === canShown) return;
  canShown = mark;
  const known = (list = []) => list.map((w) => ABILITIES[w]).filter(Boolean).join(", ");
  const all = can ? [["Reads", known(can.tells)], ["Levels", known(can.sets)], ["Switches", known(can.switches)], ["Modes", (can.modes ?? []).join(", ")]].filter(([, what]) => what) : [];
  $("can-box").hidden = !all.length;
  rows($("can"), all);
}

/** What the radio's other meters say. */
function meters({ meters: m = {} }) {
  rows($("meters"), [
    m.power_w != null && ["Power", `${m.power_w} W`],
    m.swr_hundredths != null && ["SWR", (m.swr_hundredths / 100).toFixed(1)],
    m.supply_mv != null && ["Supply", `${(m.supply_mv / 1000).toFixed(1)} V`],
    m.temperature_c != null && ["Temperature", `${m.temperature_c} °C`],
  ]);
}

const RULE_BANDS = ["160 m", "80 m", "60 m", "40 m", "30 m", "20 m", "17 m", "15 m", "12 m", "10 m", "6 m", "4 m", "2 m", "1.25 m", "70 cm", "23 cm"];
const RULE_MODES = [["cw", "CW"], ["ssb", "SSB"], ["data", "Data"], ["am", "AM"], ["fm", "FM"]];
const METERS = { swr: ["SWR", "", 3], power: ["Power", "W", 100], volts: ["Supply", "V", 11.5], temperature: ["Temperature", "°C", 70] };
let rulesShown = "";
/** The rule in the form had this name. Null for a new one. */
let ruleWas = null;

/** A rule in words. */
function ruleText({ when, then }) {
  const [name, unit] = METERS[when.meter] ?? [];
  const some = (list, any) => (list.length ? list.join(", ") : any);
  const modes = RULE_MODES.filter(([id]) => when.modes?.includes(id)).map(([, name]) => name);
  const at = when.is === "dial" ? `${some(when.bands, "Any band")}, ${some(modes, "any mode")}` : `${name} ${when.above ? "above" : "below"} ${when.limit}${unit && ` ${unit}`}`;
  const does = [then.antenna && `antenna ${then.antenna}`, then.power != null && `power ${then.power}%`, then.stop && "stop transmitting"].filter(Boolean);
  return `${at}: ${does.join(", ") || "log an event only"}`;
}

async function changeRules(wants) {
  try {
    const got = await fetch("rules", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(wants),
      signal: AbortSignal.timeout(6000),
    });
    if (!got.ok) {
      $("rules-problem").textContent = got.status === 409 ? `Not done: ${await got.text()}.` : "The station rejected that. Check the numbers.";
      return false;
    }
    rulesNow(await got.json());
  } catch {
    $("rules-problem").textContent = "The station is not responding.";
    return false;
  }
  $("rules-problem").textContent = "";
  return true;
}

function rulesNow(list = []) {
  const mark = JSON.stringify(list);
  if (mark === rulesShown) return;
  rulesShown = mark;
  const focus = document.activeElement?.dataset?.rule;
  $("rules-none").hidden = list.length > 0;
  $("rules").replaceChildren(
    ...list.map((rule, at) => {
      const item = document.createElement("li");
      const what = document.createElement("p");
      const line = (text, warn) => {
        const small = document.createElement("small");
        small.textContent = text;
        if (warn) small.className = "warn";
        what.append(small);
      };
      what.className = rule.on ? "name" : "name off";
      what.textContent = rule.name;
      line(`${rule.on ? "" : "Off. "}${ruleText(rule)}`);
      if (rule.on && rule.problem) line(rule.problem, true);
      const buttons = document.createElement("p");
      buttons.className = "buttons";
      const button = (text, click) => {
        const b = document.createElement("button");
        b.type = "button";
        b.textContent = text;
        b.dataset.rule = `${text} ${rule.name}`;
        b.setAttribute("aria-label", `${text} ${rule.name}`);
        b.addEventListener("click", click);
        buttons.append(b);
      };
      const { name } = rule;
      button(rule.on ? "Turn off" : "Turn on", () => changeRules({ do: "switch", name, on: !rule.on }));
      button("Edit", () => openRule(rule));
      if (at > 0) button("↑", () => changeRules({ do: "up", name }));
      button("Remove", () => changeRules({ do: "remove", name }));
      item.append(what, buttons);
      return item;
    }),
  );
  if (focus) [...$("rules").querySelectorAll("button")].find((b) => b.dataset.rule === focus)?.focus();
}

function ticks(box, all, on) {
  $(box).replaceChildren(
    ...all.map(([id, name]) => {
      const label = document.createElement("label");
      const input = document.createElement("input");
      input.type = "checkbox";
      input.value = id;
      input.checked = on.includes(id);
      label.append(input, ` ${name}`);
      return label;
    }),
  );
}
const ticked = (box) => [...$(box).querySelectorAll("input:checked")].map((i) => i.value);

/** Show what goes with the chosen kind. */
function ruleKind() {
  const kind = $("rule-when").value;
  const dials = kind === "dial";
  $("rule-dial").hidden = !dials;
  $("rule-does").hidden = !dials;
  $("rule-meter").hidden = dials;
  $("rule-limit").required = !dials;
  if (dials) return;
  $("rule-unit").textContent = METERS[kind][1] || "Ratio, such as 3";
}

function openRule(rule) {
  ruleWas = rule?.name ?? null;
  const { when = { is: "dial" }, then = {} } = rule ?? {};
  $("rule-name").value = rule?.name ?? "";
  $("rule-when").value = when.is === "dial" ? "dial" : when.meter;
  ticks("rule-bands", RULE_BANDS.map((b) => [b, b]), when.bands ?? []);
  ticks("rule-modes", RULE_MODES, when.modes ?? []);
  $("rule-above").value = when.above === false ? "below" : "above";
  $("rule-limit").value = when.limit ?? "";
  // One that a rule names stays in the list, also when the radio is away.
  const names = [...new Set([...JSON.parse(antennasShown || "[]"), then.antenna].filter(Boolean))];
  $("rule-antenna").replaceChildren(option("", names.length ? "No change" : "None named (see --antennas)"), ...names.map((n) => option(n, n)));
  $("rule-antenna").value = then.antenna ?? "";
  $("rule-power").value = then.power ?? "";
  $("rule-stop").checked = !!then.stop;
  $("rules-problem").textContent = "";
  ruleKind();
  $("rule").hidden = false;
  $("rule-new").setAttribute("aria-expanded", "true");
  $("rule-name").focus();
}
function closeRule() {
  $("rule").hidden = true;
  $("rule-new").setAttribute("aria-expanded", "false");
  $("rule-new").focus();
}
$("rule-new").addEventListener("click", () => ($("rule").hidden ? openRule(null) : closeRule()));
$("rule-cancel").addEventListener("click", closeRule);
$("rule-when").addEventListener("change", (e) => {
  ruleKind();
  if (e.target.value === "dial") return;
  $("rule-above").value = e.target.value === "volts" ? "below" : "above";
  $("rule-limit").value = METERS[e.target.value][2];
  $("rule-stop").checked = e.target.value === "swr";
});
$("rule").addEventListener("submit", async (e) => {
  e.preventDefault();
  const kind = $("rule-when").value;
  const dials = kind === "dial";
  const power = $("rule-power").value;
  const old = JSON.parse(rulesShown || "[]").find((r) => r.name === ruleWas);
  const rule = {
    name: $("rule-name").value,
    on: old?.on ?? true,
    when: dials
      ? { is: "dial", bands: ticked("rule-bands"), modes: ticked("rule-modes") }
      : { is: "meter", meter: kind, above: $("rule-above").value === "above", limit: Number($("rule-limit").value) },
    then: dials ? { antenna: $("rule-antenna").value || null, power: power === "" ? null : Number(power), stop: $("rule-stop").checked } : { stop: $("rule-stop").checked },
  };
  if (await changeRules({ do: "keep", rule, was: ruleWas })) closeRule();
});

let setups = [];
let setupsShown = "";

/** Saved setups to start another station with. One that runs is not offered. */
function stations({ radios: list = [], setup: own }) {
  const runs = (name) => list.some((r) => r.name.toLowerCase() === name.toLowerCase() && !["off", "unsure"].includes(r.state));
  const offered = setups.filter((s) => s.name !== own?.name && !(s.radio && runs(s.radio)));
  const mark = JSON.stringify(offered);
  if (mark === setupsShown) return;
  setupsShown = mark;
  $("setups").replaceChildren(
    ...offered.map((s) => {
      const item = document.createElement("li");
      const name = document.createElement("p");
      name.className = "name";
      name.textContent = s.name;
      const small = document.createElement("small");
      small.textContent = "Starts receive only";
      name.append(small);
      const buttons = document.createElement("p");
      buttons.className = "buttons";
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = "Start";
      b.setAttribute("aria-label", `Start ${s.name}`);
      b.addEventListener("click", async () => {
        b.disabled = true;
        await post("start", { setup: s.name }, "stations-problem");
        b.disabled = false;
      });
      buttons.append(b);
      item.append(name, buttons);
      return item;
    }),
  );
}

async function readSetups() {
  try {
    const got = await fetch("setups.json", { signal: AbortSignal.timeout(3000) });
    if (got.ok) setups = await got.json();
  } catch {
    // The status line says when the station does not answer.
  }
  setTimeout(readSetups, 5000);
}
void readSetups();

let models = [];

/** What there is to choose from. It is asked for when the form opens. */
async function choices() {
  try {
    const got = await fetch("choices.json", { signal: AbortSignal.timeout(10_000) });
    if (!got.ok) return;
    const c = await got.json();
    models = c.models;
    const options = (names) => names.map((name) => Object.assign(document.createElement("option"), { value: name }));
    $("models").replaceChildren(...options(models.map(([, name]) => name)));
    $("ports").replaceChildren(...options(c.ports));
    $("found").replaceChildren(
      ...c.found.map((f) => {
        const b = document.createElement("button");
        b.type = "button";
        b.textContent = f.name;
        b.title = f.port;
        b.addEventListener("click", () => {
          $("connect-model").value = models.find(([id]) => id === f.model)?.[1] ?? "";
          $("connect-port").value = f.port;
          $("connect-baud").value = "";
          $("connect-name").value ||= f.name.slice(0, 32);
          $("tried").textContent = "Select Test connection to read the frequency.";
          $("try").focus();
        });
        return b;
      }),
    );
    kinds();
    $("connect-problem").textContent = c.problem ?? c.no_models ?? "";
  } catch {
    $("connect-problem").textContent = "The station is not responding.";
  }
}

function kinds() {
  const kind = $("connect-kind").value;
  $("connect-found").hidden = kind !== "managed" || !$("found").childElementCount;
  $("connect-more").hidden = $("connect-model-label").hidden = kind !== "managed";
  $("connect-managed").hidden = kind !== "managed" && kind !== "kenwood";
  $("connect-try").hidden = kind === "rigctld" || kind === "none";
  $("connect-xmlrpc").hidden = kind !== "xml_rpc";
  $("connect-rigctld").hidden = kind !== "rigctld";
}
$("connect-kind").addEventListener("change", kinds);
$("connect-open").addEventListener("click", () => {
  const open = $("connect").hidden;
  $("connect").hidden = !open;
  $("connect-open").setAttribute("aria-expanded", String(open));
  if (open) void choices();
});
$("connect-name").addEventListener("input", () => ($("connect-replace").hidden = true));

/** The radio in the form, or why it is none. */
function wantedRadio() {
  const kind = $("connect-kind").value;
  if (kind === "none") return { kind };
  if (kind === "rigctld") return { kind, at: $("connect-at").value, password: $("connect-password").value };
  if (kind === "xml_rpc") return { kind, at: $("connect-xmlrpc-at").value };
  const baud = Number($("connect-baud").value) || null;
  if (kind === "kenwood") return $("connect-port").value.trim() ? { kind, port: $("connect-port").value, baud } : "Choose a port";
  const typed = $("connect-model").value.trim();
  const model = models.find(([id, name]) => name === typed || String(id) === typed);
  if (!model) return "Choose a model from the list";
  const line = [...document.querySelectorAll("[data-line]")].filter((s) => s.value).map((s) => `${s.dataset.line}=${s.value}`);
  return { kind, model: model[0], port: $("connect-port").value, baud, civ: $("connect-civ").value, line: line.join(","), extra: $("connect-extra").value };
}

let trying = false;
/** Ask the radio in the form for its dial, at each speed until it answers. */
async function tryRadio() {
  if (trying) return void (trying = false);
  const radio = wantedRadio();
  const say = (text) => ($("tried").textContent = text);
  if (typeof radio === "string") return void say(`${radio}.`);
  trying = true;
  $("try").textContent = "Stop test";
  const speeds = [...$("connect-baud").options].map((o) => Number(o.value) || null);
  // A radio on the network has no speed.
  const one = radio.baud || !radio.port || /^[^/]+:\d+$/.test(radio.port);
  const wants = one ? [radio.baud] : [null, ...speeds.filter(Boolean).reverse()];
  let why = "";
  for (const baud of wants) {
    say(baud ? `Testing at ${baud} baud…` : "Testing…");
    try {
      const got = await fetch("try", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ radio: radio.kind === "xml_rpc" ? radio : { ...radio, baud } }),
        signal: AbortSignal.timeout(40_000),
      });
      if (got.ok) {
        const { freq_hz, mode } = await got.json();
        if (trying) $("connect-baud").value = baud ?? "";
        say(`The radio reports ${(freq_hz / 1e6).toFixed(5)} MHz, ${mode}. If the radio shows the same, save the setup. If not, check the model.`);
        why = "";
        break;
      }
      why = got.status === 409 ? await got.text() : "the station rejected that";
      // Another speed does not help with these.
      if (/ now$|still runs|cannot/.test(why)) break;
    } catch {
      why = "the station is not responding";
      break;
    }
    if (!trying) {
      why = "stopped";
      break;
    }
  }
  if (why) say(why === "stopped" ? "Stopped." : `No radio: ${why.slice(0, 200)}. Check the cable, model, port and CI-V address.`);
  trying = false;
  $("try").textContent = "Test connection";
}
$("try").addEventListener("click", () => void tryRadio());

$("connect").addEventListener("submit", async (event) => {
  event.preventDefault();
  const radio = wantedRadio();
  if (typeof radio === "string") return void ($("connect-problem").textContent = `${radio}.`);
  const replace = event.submitter?.id === "connect-replace";
  await post("connect", { name: $("connect-name").value, replace, radio }, "connect-problem");
  const said = $("connect-problem").textContent;
  $("connect-replace").hidden = !said.includes("there is a setup named");
  if (said) return;
  $("connect-password").value = "";
  $("connect").hidden = true;
  $("connect-open").setAttribute("aria-expanded", "false");
  $("connect-open").focus();
  $("connect-problem").textContent = "Restarting…";
  // Long enough to unkey, let go of the port and start.
  setTimeout(() => {
    $("connect-problem").textContent = "";
    void choices();
  }, 4000);
});

let found = [];

/** The decoder programs with settings on this computer. Asked for when the form opens. */
async function findDecoders() {
  try {
    const got = await fetch("decoders.json", { signal: AbortSignal.timeout(20_000) });
    const list = got.ok ? await got.json() : null;
    found = list?.found ?? [];
    $("decoder-none").textContent = list
      ? "No settings of WSJT-X or JTDX were found on this computer. Start the program once, then open this again."
      : "This station cannot restart by itself. Add --wsjtx-udp when you start it.";
    $("decoder-none").hidden = found.length > 0;
    $("decoder-some").hidden = !found.length;
    $("decoder-program").replaceChildren(...found.map((d) => option(d.program, d.program)));
    $("decoder-problem").textContent = list?.problem ?? "";
    decoderChosen();
  } catch {
    $("decoder-problem").textContent = "The station is not responding.";
  }
}

function decoderChosen() {
  const d = found.find((d) => d.program === $("decoder-program").value);
  if (!d) return;
  $("decoder-name").value = d.program.slice(0, 32);
  $("decoder-replace").hidden = true;
  $("decoder-save").disabled = d.heard || d.problem != null;
  $("decoder-at").textContent = d.heard
    ? `The station already listens at ${d.at}. If nothing appears here, start ${d.program}.`
    : d.problem
      ? `${d.problem}.`
      : `${d.program} sends its decodes to ${d.at}. The station will listen there.${
          /^2(2[4-9]|3\d)\./.test(d.at) ? " This is a group address, so select the loopback interface for it in the program." : ""
        }`;
}
$("decoder-program").addEventListener("change", decoderChosen);
$("decoder-name").addEventListener("input", () => ($("decoder-replace").hidden = true));
$("decoder-open").addEventListener("click", () => {
  const open = $("decoder").hidden;
  $("decoder").hidden = !open;
  $("decoder-open").setAttribute("aria-expanded", String(open));
  $("decoder-some").hidden = true;
  $("decoder-none").textContent = "Looking…";
  $("decoder-none").hidden = false;
  if (open) void findDecoders();
});
$("decoder").addEventListener("submit", async (event) => {
  event.preventDefault();
  const replace = event.submitter?.id === "decoder-replace";
  await post("decoder", { program: $("decoder-program").value, name: $("decoder-name").value, replace }, "decoder-problem");
  const said = $("decoder-problem").textContent;
  $("decoder-replace").hidden = !said.includes("there is a setup named");
  if (said) return;
  $("decoder").hidden = true;
  $("decoder-open").setAttribute("aria-expanded", "false");
  $("decoder-open").focus();
  $("decoder-problem").textContent = "Restarting…";
  setTimeout(() => {
    $("decoder-problem").textContent = "";
    void findDecoders();
  }, 4000);
});

function asking(on) {
  $("quit").hidden = on;
  $("quit-yes").hidden = $("quit-no").hidden = !on;
  $(on ? "quit-no" : "quit").focus();
}
$("quit").addEventListener("click", () => asking(true));
$("quit-no").addEventListener("click", () => asking(false));
$("quit-yes").addEventListener("click", async () => {
  await post("quit", { do: "quit" }, "stations-problem");
  asking(false);
});

function setup({ setup: s }) {
  $("setup-box").hidden = !s;
  if (!s) return;
  rows($("setup"), [s.name && ["Name", s.name], s.antenna && ["Antenna", s.antenna], s.amplifier && ["Amplifier", s.amplifier]]);
}

/** The wires that must say yes before the station keys the radio. */
function interlocks({ interlocks: all = [] }) {
  $("interlocks-box").hidden = !all.length;
  rows(
    $("interlocks"),
    all.map((wire) => [wire.name, wire.ready ? "Transmitting allowed" : `Transmitting blocked: ${wire.why}`]),
  );
}

const HEALTH = { uploads: "log uploads", shared_log: "shared log", backup: "backup" };
/** A backup older than this is worth a look. */
const OLD_BACKUP_MS = 7 * 86_400_000;

/** What apps say about their own records: contacts that wait, and backups. */
function health({ clients }) {
  rows(
    $("health"),
    clients.flatMap((c) =>
      (c.health ?? []).map((h) => {
        const age = h.last_ok_ms == null ? null : Math.max(0, Date.now() - h.last_ok_ms);
        const old = h.kind === "backup" && (age === null || age > OLD_BACKUP_MS);
        const says = [
          h.problem,
          h.waiting > 0 && `${h.waiting} waiting`,
          h.review > 0 && `${h.review} to review`,
          age === null ? h.kind === "backup" && "never made" : `last success ${span(age)} ago`,
        ].filter(Boolean);
        return [`${APPS[c.peer] ?? c.peer}, ${HEALTH[h.kind] ?? h.kind.replaceAll("_", " ")}`, says.join(", ") || "OK", !!h.problem || h.review > 0 || old];
      }),
    ),
  );
}

/** The desktop apps that can be started here. One that runs shows its window. */
async function launcher() {
  try {
    const got = await fetch("apps.json", { signal: AbortSignal.timeout(3000) });
    if (!got.ok) return;
    const all = await got.json();
    $("launch-box").hidden = !all.length;
    $("launch").replaceChildren(
      ...all.map(({ id, name }) => {
        const b = document.createElement("button");
        b.type = "button";
        b.textContent = `Open ${name}`;
        b.addEventListener("click", async () => {
          b.disabled = true;
          await post("launch", { app: id }, "launch-problem");
          b.disabled = false;
        });
        return b;
      }),
    );
  } catch {
    // The status line says when the station does not answer.
  }
}
void launcher();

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

/** Off again whenever the page is opened, and only this page asks for it. */
let placeShown = false;
let placeTurn = 0;

function where({ lat, lon, altitude_m, grid, age_ms }) {
  const side = (value, plus, minus) => `${Math.abs(value).toFixed(5)}° ${value < 0 ? minus : plus}`;
  rows($("place"), [
    ["Latitude", side(lat, "N", "S")],
    ["Longitude", side(lon, "E", "W")],
    ["Altitude", altitude_m === null ? "Not given" : `${Math.round(altitude_m)} m`],
    ["Grid square", grid],
    age_ms > 5000 && ["Last reading", `${span(age_ms)} ago`, true],
  ]);
}

async function place() {
  if (!placeShown) return;
  const turn = ++placeTurn;
  const show = (what) => placeShown && turn === placeTurn && what();
  try {
    const got = await fetch("position", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ do: "show" }),
      signal: AbortSignal.timeout(3000),
    });
    const at = got.ok ? await got.json() : null;
    show(() => (at ? where(at) : rows($("place"), [["Position", "No GPS position", true]])));
  } catch {
    show(() => rows($("place"), [["Position", "The station is not responding", true]]));
  }
}

$("place-show").addEventListener("click", () => {
  placeShown = !placeShown;
  $("place").replaceChildren();
  $("place").hidden = !placeShown;
  $("place-show").setAttribute("aria-expanded", String(placeShown));
  $("place-show").textContent = placeShown ? "Hide position" : "Show position";
  void place();
});

/** Whose station this is. Asked for until it is known, and never part of the report. */
let ownerKnown = false;
let ownerAsking = false;
async function owner(keep, said) {
  ownerAsking = true;
  try {
    const got = await fetch("identity", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ keep }),
      signal: AbortSignal.timeout(3000),
    });
    if (!got.ok) {
      $("owner-said").textContent = got.status === 409 ? `Not saved: ${await got.text()}.` : "The station rejected that. Try again.";
      return;
    }
    const kept = await got.json();
    $("owner-call").value = kept.call;
    $("owner-grid").value = kept.grid;
    $("owner-height").value = kept.height_m ?? "";
    $("owner-units").value = kept.units ?? "";
    $("owner-theme").value = kept.theme ?? "";
    $("owner-said").textContent = said;
    ownerKnown = true;
    // Empty fields that were never filled in must not be saved over what is kept.
    $("owner-save").disabled = false;
    $("owner-forget").disabled = false;
  } catch {
    $("owner-said").textContent = "The station is not responding.";
  } finally {
    ownerAsking = false;
  }
}
$("owner-save").addEventListener("click", () => {
  const height = $("owner-height");
  if (!height.validity.valid) {
    $("owner-said").textContent = "Enter an elevation between −450 and 9,000 meters.";
    return;
  }
  const height_m = height.value === "" ? null : Number(height.value);
  void owner({ call: $("owner-call").value, grid: $("owner-grid").value, height_m, units: $("owner-units").value, theme: $("owner-theme").value }, "Station settings saved.");
});
$("owner-forget").addEventListener("click", () => {
  if (window.confirm("Clear the saved station settings on this computer? Other apps keep their current settings.")) {
    void owner({}, "Station settings cleared.");
  }
});
void owner(null, "");

/** The radio's band scope, asked for while the page can be seen. */
let sweep = null;
let scoping = false;
function scope(has) {
  $("scope-box").hidden = !has;
  if (has && !scoping) void sweeps();
}
async function sweeps() {
  scoping = true;
  while (!$("scope-box").hidden && !document.hidden) {
    let got = {};
    try {
      const answer = await fetch("scope.json", { signal: AbortSignal.timeout(3000) });
      if (answer.ok) got = await answer.json();
    } catch {
      // The refresh says that the station is not answering.
    }
    drawScope(got);
    await new Promise((done) => setTimeout(done, 250));
  }
  scoping = false;
}
function drawScope({ low_hz, high_hz, top, levels, problem = "" }) {
  sweep = levels ? { low_hz, high_hz } : null;
  const canvas = $("scope");
  const { width, height } = canvas;
  const pen = canvas.getContext("2d");
  pen.clearRect(0, 0, width, height);
  const says = problem || (levels && !levels.length ? "No band scope at this frequency." : "");
  if ($("scope-says").textContent !== says) $("scope-says").textContent = says;
  $("scope-low").textContent = sweep ? dial(Math.max(0, low_hz)) : "";
  if (sweep && document.activeElement !== $("scope-width")) {
    const width = String(high_hz - low_hz);
    $("scope-width").value = [...$("scope-width").options].some((o) => o.value === width) ? width : "";
  }
  $("scope-high").textContent = sweep ? dial(high_hz) : "";
  if (!levels?.length) return;
  const { color } = getComputedStyle(canvas);
  pen.fillStyle = color;
  pen.beginPath();
  pen.moveTo(0, height);
  levels.forEach((level, i) => pen.lineTo((i / (levels.length - 1)) * width, height * (1 - level / top)));
  pen.lineTo(width, height);
  pen.fill();
  const at = ((rigNow?.freq_hz ?? 0) - low_hz) / (high_hz - low_hz);
  if (at < 0 || at > 1) return;
  pen.fillStyle = getComputedStyle(document.body).color;
  pen.fillRect(at * width - 1, 0, 2, height);
}
const WIDTHS = [5, 10, 20, 50, 100, 200, 500, 1000];
$("scope-width").append(option("", "As on the radio"), ...WIDTHS.map((khz) => option(String(khz * 1000), khz < 1000 ? `${khz} kHz` : "1 MHz")));
$("scope-width").addEventListener("change", (e) => {
  const width_hz = Number(e.target.value);
  e.target.blur();
  if (width_hz) void post("scope", { width_hz }, "radio-problem");
});
$("scope").addEventListener("click", (e) => {
  if (!sweep) return;
  const box = $("scope").getBoundingClientRect();
  const hz = sweep.low_hz + ((e.clientX - box.left) / box.width) * (sweep.high_hz - sweep.low_hz);
  // To the nearest 100 Hz: a point of the scope is wider than that.
  if (hz >= 1000) void goTo(Math.round(hz / 100) * 100);
});

const showUtc = () => ($("utc").textContent = `${new Date().toISOString().slice(11, 19)} UTC`);
showUtc();
setInterval(showUtc, 1000);

async function refresh() {
  try {
    const got = await fetch("status.json", { signal: AbortSignal.timeout(3000) });
    if (!got.ok) throw new Error(String(got.status));
    const { age_ms, report, beside: more, correct, streams: named, rules: kept_rules, scope: scoped } = await got.json();
    streams(named);
    correction(correct, report);
    beside(more);
    rulesNow(kept_rules);
    scope(scoped);
    void place();
    [tracking, pointing, radios, stations, radio, extras, amplifier, abilities, meters, second, transmit, rotator, decoders, forwards, events, setup, interlocks, audio, clock, health, apps].forEach((show) => show(report));
    $("about").textContent = `Station ${report.version}, API ${report.api.major}.${report.api.minor}, running ${span(report.uptime_ms)}`;
    $("panel").hidden = false;
    if (age_ms > OLD_MS) say("The station has stopped updating. These values are out of date.", true);
    else say("Connected", false);
    if (!ownerKnown && !ownerAsking) void owner(null, "");
  } catch {
    say($("panel").hidden ? "The station is not responding." : "The station is not responding. These values are out of date.", true);
  }
  setTimeout(refresh, 1000);
}
refresh();
