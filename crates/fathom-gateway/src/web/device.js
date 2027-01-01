// SPDX-License-Identifier: GPL-2.0-or-later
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

/** The station's clock less this page's, in ms. The quickest answer of late is the truest. */
let clocks = [];
const stationNow = (at = performance.now()) => Math.round(at + Math.max(...clocks));

async function read() {
  const got = await fetch("status.json", { signal: AbortSignal.timeout(3000) });
  if (!got.ok) throw new Error(String(got.status));
  const status = await got.json();
  clocks = [...clocks.slice(-9), status.stamp - performance.now()];
  return status;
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
    say(got.ok ? "" : ((await got.json()).error ?? "That failed. Try again."));
    return got.ok;
  } catch {
    say("The station is not responding");
    return false;
  }
}

function show(status) {
  last = status;
  for (const id of ["out", "waiting", "in"]) $(id).hidden = status.state !== id;
  if (status.state !== "in") {
    stopListening();
    stopWatching();
  }
  showLog(status);
  if (status.state !== "in") return link(status.state === "waiting" ? "Waiting" : "Not added");
  const s = status.station;
  link(!s ? "The station is not responding" : !s.radio ? "The radio is not answering" : "Connected", !s?.radio || s.stale);
  $("receiver").hidden = !status.may_listen;
  if (!status.may_listen) {
    stopListening();
    stopWatching();
  }
  $("hears").textContent = (audio || watching) && !status.receiver ? "Waiting for the receiver on the station computer" : "";
  $("stop").hidden = !status.may_stop || !!s?.stopped;
  $("stops").hidden = $("stop").hidden;
  $("who").textContent = status.operator ? `Operator: ${status.operator}` : "";
  $("aerial").hidden = !status.aerial || !s;
  $("sender").hidden = !status.may_send || !s;
  $("read").hidden = !status.heard.length;
  $("tuner").hidden = !status.may_tune;
  $("on").hidden = status.tuning;
  $("set").hidden = !status.tuning;
  if (!s) return;
  $("call").textContent = s.callsign ?? "";
  showAerial(status);
  showSending(status);
  $("freq").textContent = dial(s.dial_hz);
  $("mode").textContent = s.mode;
  $("state").textContent = s.transmitting ? `Transmitting${s.by ? `, ${s.by}` : ""}` : "Receiving";
  $("state").classList.toggle("warn", s.transmitting);
  $("filter").textContent = s.filter_hz ? `Filter: ${s.filter_hz} Hz` : "";
  $("width").hidden = !s.filter_hz;
  offer($("to").value || s.mode);
  $("stopped").hidden = !s.stopped;
  $("split").textContent = s.split_hz ? `Split, transmitting on ${dial(s.split_hz)}` : "";
}

function showAerial({ aerial, aerial_said: said }) {
  if (!aerial) return;
  $("sockets").hidden = !aerial.antennas.length;
  const names = JSON.stringify(aerial.antennas);
  if ($("socket").dataset.names !== names) {
    $("socket").dataset.names = names;
    $("socket").replaceChildren(...["", ...aerial.antennas].map((name) => new Option(name || "Unknown", name)));
  }
  if (document.activeElement !== $("socket")) $("socket").value = aerial.antenna ?? "";
  $("rotator").hidden = !aerial.rotator;
  $("points").textContent = aerial.azimuth == null ? "—" : `${Math.round(aerial.azimuth) % 360}°`;
  $("turning").textContent = aerial.turning ? `Turning to ${Math.round(aerial.to ?? 0) % 360}°` : "";
  $("halt").disabled = !aerial.turning;
  const text = said || aerial.note || "";
  if ($("aerialsaid").textContent !== text) $("aerialsaid").textContent = text;
}

const PHASES = { asked: "Requested", sending: "Transmitting", sent: "Sent", stopped: "Stopped", refused: "Not sent" };
const wayOf = { cw: "Text", digital: "Text", voice: "Message name, such as cq" };

function showSending({ sending, message, heard, station, voice }) {
  $("voice").hidden = !sending || !voice;
  if (!sending || !voice) closeMic();
  $("talk").disabled = !over && (station.transmitting || station.stopped || ["asked", "sending"].includes(message?.phase));
  $("arm").hidden = sending;
  $("send").hidden = !sending;
  const open = message && ["asked", "sending"].includes(message.phase);
  $("go").disabled = open || station.transmitting || station.stopped;
  $("hush").disabled = !open;
  const text = message ? `${PHASES[message.phase] ?? ""}: ${message.text}${message.note ? `. ${message.note}` : ""}` : "";
  if ($("became").textContent !== text) $("became").textContent = text;
  const key = JSON.stringify(heard);
  if ($("heard").dataset.key === key) return;
  $("heard").dataset.key = key;
  $("heard").replaceChildren(...heard.map((h) => {
    const li = document.createElement("li");
    li.textContent = `${new Date(h.at_ms).toISOString().slice(11, 19)} ${h.mode} ${h.text}`;
    return li;
  }));
}

/** Read the station first, so an order is about the antenna as it is now. */
async function moveAerial(order) {
  try {
    show(await read());
  } catch {
    return say("The station is not responding");
  }
  if (await post("aerial", { ...order, stamp: last.stamp })) setTimeout(refresh, 500);
}

/** Usual widths of the receive filter, in hertz. The radio takes the nearest it has. */
const WIDTHS = {
  CW: [100, 250, 400, 500, 800, 1000, 2400],
  SSB: [1500, 1800, 2100, 2400, 2700, 3000],
  DATA: [500, 1000, 2400, 3000],
  RTTY: [250, 350, 500, 1000, 2400],
  AM: [3000, 6000, 9000, 12000],
  FM: [7000, 10000, 15000],
};
const kindOf = (mode) => (/^(USB|LSB)$/.test(mode) ? "SSB" : /^(PKT|DATA)/.test(mode) ? "DATA" : (Object.keys(WIDTHS).find((k) => mode.startsWith(k)) ?? "SSB"));

function offer(mode) {
  const kind = kindOf(mode);
  if ($("wide").dataset.kind === kind) return;
  $("wide").dataset.kind = kind;
  const none = new Option("No change", "");
  $("wide").replaceChildren(none, ...WIDTHS[kind].map((hz) => new Option(`${hz} Hz`, hz)));
}

async function refresh() {
  try {
    show(await read());
  } catch {
    link("The station is not responding", true);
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
    return say("The station is not responding");
  }
  const order = make(last.station);
  if (order && (await post("tune", { ...order, stamp: last.stamp }))) setTimeout(refresh, 300);
}

// ------------------------------------------------------------- receiver

const RATE = 8000;
/** Seconds of audio held back, so a slow moment on the network is not heard. */
const AHEAD = 0.6;
let audio = null;
let watching = null;

/** The bytes of `audio` or `lines` from a number on. */
async function receive(what, from) {
  const got = await fetch(`${what}/${from ?? "new"}`, { signal: AbortSignal.timeout(5000) });
  if (got.status === 403) {
    say((await got.json()).error);
    return null;
  }
  if (!got.ok) throw new Error(String(got.status));
  return new DataView(await got.arrayBuffer());
}

async function startListening() {
  const context = new AudioContext();
  const gain = context.createGain();
  gain.gain.value = loudness();
  gain.connect(context.destination);
  const own = (audio = { context, gain });
  $("listen").setAttribute("aria-pressed", "true");
  $("listen").textContent = "Stop audio";
  $("loud").hidden = false;
  let from = null;
  let next = 0;
  while (audio === own) {
    try {
      const data = await receive("audio", from);
      if (audio !== own) return;
      if (!data) return stopListening();
      const first = Number(data.getBigUint64(0, true));
      const count = (data.byteLength - 8) >> 1;
      from = first + count;
      if (count) {
        const buffer = context.createBuffer(1, count, RATE);
        const samples = buffer.getChannelData(0);
        for (let k = 0; k < count; k++) samples[k] = data.getInt16(8 + 2 * k, true) / 32768;
        const now = context.currentTime;
        // Ran dry, or fell too far behind: hold some back again.
        if (next < now || next > now + 4 * AHEAD) next = now + AHEAD;
        const source = context.createBufferSource();
        source.buffer = buffer;
        source.connect(gain);
        source.start(next);
        next += count / RATE;
      }
    } catch {
      from = null;
    }
    await new Promise((done) => setTimeout(done, 200));
  }
}

function stopListening() {
  audio?.context.close();
  audio = null;
  $("listen").setAttribute("aria-pressed", "false");
  $("listen").textContent = "Play audio";
  $("loud").hidden = true;
}

const loudness = () => (Number($("volume").value) / 100) ** 2;

/** Dark blue to yellow to white, for 0 to 1. */
const COLOURS = new Uint8ClampedArray(256 * 3);
for (let k = 0; k < 256; k++) {
  const x = k / 255;
  COLOURS.set([(x - 0.35) * 500, (x - 0.3) * 380, x < 0.5 ? 20 + x * 300 : 170 - (x - 0.5) * 330 + Math.max(0, x - 0.8) * 1250], k * 3);
}

function paint(canvas, levels, width) {
  const pen = canvas.getContext("2d");
  if (canvas.width !== width) canvas.width = width;
  const lines = levels.length / width;
  pen.drawImage(canvas, 0, lines);
  const image = pen.createImageData(width, lines);
  for (let line = 0; line < lines; line++) {
    const row = levels.subarray(line * width, (line + 1) * width);
    // The noise is in the middle of the levels. Half a dB a step.
    const noise = Uint8Array.from(row).sort()[width >> 1];
    const out = (lines - 1 - line) * width * 4;
    for (let k = 0; k < width; k++) {
      const at = Math.max(0, Math.min(255, Math.round((row[k] - noise + 6) * 3.2))) * 3;
      image.data[out + 4 * k] = COLOURS[at];
      image.data[out + 4 * k + 1] = COLOURS[at + 1];
      image.data[out + 4 * k + 2] = COLOURS[at + 2];
      image.data[out + 4 * k + 3] = 255;
    }
  }
  pen.putImageData(image, 0, 0);
}

async function startWatching() {
  const own = (watching = {});
  $("watchband").setAttribute("aria-pressed", "true");
  $("band").hidden = false;
  const canvas = $("fall");
  let from = null;
  let place = "";
  while (watching === own) {
    try {
      // A page that is not shown needs no waterfall.
      const data = document.hidden ? undefined : await receive("lines", from);
      if (watching !== own) return;
      if (data === null) return stopWatching();
      if (data) from = Number(data.getBigUint64(0, true));
      if (data?.byteLength > 32) {
        const [low, span] = [data.getFloat64(8, true), data.getFloat64(16, true)];
        const sound = data.getUint32(24, true) === 1;
        const width = data.getUint32(28, true);
        const levels = new Uint8Array(data.buffer, 32);
        from += levels.length / width;
        if (place !== `${low} ${span} ${sound}`) {
          place = `${low} ${span} ${sound}`;
          canvas.getContext("2d").clearRect(0, 0, canvas.width, canvas.height);
          const name = (hz) => (sound ? `${hz} Hz` : dial(Math.round(hz)));
          $("low").textContent = name(low);
          $("mid").textContent = name(low + span / 2);
          $("high").textContent = name(low + span);
        }
        paint(canvas, levels, width);
      }
    } catch {
      from = null;
    }
    await new Promise((done) => setTimeout(done, 250));
  }
}

function stopWatching() {
  watching = null;
  $("watchband").setAttribute("aria-pressed", "false");
  $("band").hidden = true;
}

// ---------------------------------------------------------------- voice

/** The most samples in one request, a quarter of a second. */
const PIECE = 2000;
/** More than this waits: the connection is too slow. In samples. */
const BEHIND = 5200;
let mic = null;
/** The press that goes on, or null. */
let over = null;

async function openMic() {
  if (!navigator.mediaDevices?.getUserMedia) return say("This browser does not allow this page to use a microphone");
  const own = (mic = { context: null, stream: null });
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true } });
    if (mic !== own) return stream.getTracks().forEach((t) => t.stop());
    own.stream = stream;
    const context = (own.context = new AudioContext());
    await context.audioWorklet.addModule("talk.js");
    if (mic !== own) return;
    let node = context.createMediaStreamSource(stream);
    // Nothing above the 4 kHz that 8,000 samples a second can hold.
    for (const Q of [0.52, 0.71, 1.93]) {
      const low = new BiquadFilterNode(context, { type: "lowpass", frequency: 3300, Q: 20 * Math.log10(Q) });
      node.connect(low);
      node = low;
    }
    const tap = new AudioWorkletNode(context, "tap", { numberOfOutputs: 0 });
    tap.port.onmessage = ({ data }) => hearMic(data, context.sampleRate);
    node.connect(tap);
    // A microphone that is pulled out, or taken by a call.
    stream.getTracks()[0].addEventListener("ended", closeMic);
  } catch (e) {
    if (mic === own) closeMic();
    return say(e.name === "NotAllowedError" ? "Allow this page to use the microphone in your browser, then try again" : "The microphone is not available");
  }
  showMic();
}

function closeMic() {
  if (!mic) return;
  release();
  const old = mic;
  mic = null;
  old.stream?.getTracks().forEach((t) => t.stop());
  old.context?.close();
  showMic();
}

function showMic() {
  const on = !!mic?.context;
  $("mic").setAttribute("aria-pressed", String(on));
  $("mic").textContent = on ? "Turn off microphone" : "Turn on microphone";
  $("talk").hidden = !on;
}

/** Sound from the microphone, at the rate of the device, to 8,000 samples a second. */
function hearMic(sound, rate) {
  if (!over || over.last) return;
  const step = rate / RATE;
  let at = over.phase;
  for (; at < sound.length; at += step) {
    const k = Math.floor(at);
    const next = sound[Math.min(k + 1, sound.length - 1)];
    const value = sound[k] + (next - sound[k]) * (at - k);
    over.sound.push(Math.round(Math.max(-1, Math.min(1, value)) * 32767));
  }
  over.phase = at - sound.length;
  over.end = performance.now();
  if (over.sound.length > BEHIND) cut("The connection is too slow to talk");
  else over.wake();
}

function base64(samples) {
  const bytes = new Uint8Array(samples.length * 2);
  const view = new DataView(bytes.buffer);
  samples.forEach((s, k) => view.setInt16(2 * k, s, true));
  return btoa(String.fromCharCode(...bytes));
}

/** The button is down. Pieces go one after another, each with all that was spoken meanwhile. */
async function press() {
  if (!mic?.context || over || !clocks.length) return;
  mic.context.resume();
  const own = (over = { sound: [], phase: 0, end: performance.now(), last: false, wake: () => {} });
  const name = Array.from(crypto.getRandomValues(new Uint32Array(3)), (n) => n.toString(36)).join("");
  $("talk").setAttribute("aria-pressed", "true");
  // The receiver would come back through the microphone.
  if (audio) audio.gain.gain.value = 0;
  for (let n = 0; over === own; n++) {
    while (over === own && !own.last && own.sound.length < RATE / 10) {
      await new Promise((done) => (own.wake = done));
    }
    if (over !== own) break;
    const sound = own.sound.splice(0, PIECE);
    const last = own.last && !own.sound.length;
    // Let go before a word was said.
    if (!n && !sound.length) break;
    // When its first sample was spoken.
    const at = stationNow(own.end - ((own.sound.length + sound.length) / RATE) * 1000);
    const ok = await post("talk", { press: name, n, sound: base64(sound), last, at });
    if (!ok || last) break;
  }
  if (over === own) over = null;
  $("talk").setAttribute("aria-pressed", "false");
  if (audio) audio.gain.gain.value = loudness();
  setTimeout(refresh, 300);
}

/** The button is up. What was spoken before still goes out. */
function release() {
  if (!over) return;
  over.last = true;
  over.wake();
}

/** End it now, without the rest. */
function cut(why) {
  if (!over) return;
  const own = over;
  over = null;
  own.wake();
  post("hush", {}).then(() => say(why));
}

$("mic").addEventListener("click", () => (mic ? closeMic() : openMic()));
$("talk").addEventListener("pointerdown", (e) => {
  if (e.button) return;
  $("talk").setPointerCapture(e.pointerId);
  press();
});
for (const up of ["pointerup", "pointercancel", "lostpointercapture", "blur"]) $("talk").addEventListener(up, release);
$("talk").addEventListener("contextmenu", (e) => e.preventDefault());
$("talk").addEventListener("keydown", (e) => {
  if (e.key !== " " && e.key !== "Enter") return;
  e.preventDefault();
  if (!e.repeat) press();
});
$("talk").addEventListener("keyup", release);
document.addEventListener("visibilitychange", () => document.hidden && closeMic());
addEventListener("pagehide", closeMic);

$("listen").addEventListener("click", () => (audio ? stopListening() : startListening()));
$("watchband").addEventListener("click", () => (watching ? stopWatching() : startWatching()));
$("volume").addEventListener("input", () => audio && !over && (audio.gain.gain.value = loudness()));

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
  const filter_hz = Number($("wide").value) || null;
  if (!typed && !mode && !filter_hz) return say("Enter a frequency, or select a mode or a filter");
  tune((station) => {
    const hz = typed ? hertz(typed) : station?.dial_hz;
    if (!hz) return say("Enter the frequency in MHz, such as 14.025"), null;
    return { hz, mode, filter_hz };
  });
});
$("to").addEventListener("change", () => offer($("to").value || last?.station?.mode || ""));
$("socket").addEventListener("change", () => {
  const name = $("socket").value;
  $("socket").blur();
  if (name) moveAerial({ do: "choose", name });
});
$("turn").addEventListener("submit", (e) => {
  e.preventDefault();
  const typed = $("bearing").value.trim();
  if (!/^\d{1,3}$/.test(typed) || Number(typed) > 360) return say("Enter a bearing from 0 to 359 degrees");
  moveAerial({ do: "turn", azimuth: Number(typed) % 360 });
});
for (const button of document.querySelectorAll("[data-bearing]")) {
  button.addEventListener("click", () => ($("bearing").value = button.dataset.bearing));
}
$("arm").addEventListener("click", async () => (await post("sending", { on: true })) && refresh());
$("disarm").addEventListener("click", async () => (await post("sending", { on: false })) && refresh());
$("kind").addEventListener("change", () => ($("what").textContent = wayOf[$("kind").value]));
$("send").addEventListener("submit", async (e) => {
  e.preventDefault();
  const text = $("text").value.trim();
  if (!text) return say("Enter a message first");
  try {
    show(await read());
  } catch {
    return say("The station is not responding");
  }
  const kind = $("kind").value;
  const ready = kind === "cw" ? text.toUpperCase() : text;
  if (await post("send", { kind, text: ready, stamp: last.stamp })) {
    $("text").value = "";
    setTimeout(refresh, 300);
  }
});
$("hush").addEventListener("click", async () => (await post("hush", {})) && setTimeout(refresh, 300));
// A stop does not wait for the station to be read first.
$("halt").addEventListener("click", async () => (await post("aerial", { do: "stop" })) && setTimeout(refresh, 500));
// One press, without a question: whoever presses it is in a hurry.
$("stop").addEventListener("click", async () => {
  if (await post("stop", {})) setTimeout(refresh, 300);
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
