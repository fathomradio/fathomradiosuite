// SPDX-License-Identifier: GPL-2.0-or-later
// The operator's page. Names come from other devices, so all of it is text.

const $ = (id) => document.getElementById(id);
let code = "";

function make(tag, text, className) {
  const el = document.createElement(tag);
  if (text !== undefined) el.textContent = text;
  if (className) el.className = className;
  return el;
}

function button(text, label, act) {
  const el = make("button", text);
  el.type = "button";
  el.setAttribute("aria-label", label);
  el.addEventListener("click", act);
  return el;
}

function say(text) {
  if ($("said").textContent !== text) $("said").textContent = text;
}

function set(id, text) {
  if ($(id).textContent !== text) $(id).textContent = text;
}

async function post(path, body) {
  try {
    const got = await fetch(path, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(5000),
    });
    say(got.ok ? "" : ((await got.json()).error ?? "That failed. Try again."));
    if (got.ok) await refresh();
    return got.ok;
  } catch {
    say("The station is not responding");
    return false;
  }
}

/** Replace the rows only when something changed, so the keyboard keeps its place. */
function fill(list, items, draw) {
  const key = JSON.stringify(items);
  if (list.dataset.key === key) return;
  list.dataset.key = key;
  list.replaceChildren(...items.map(draw));
}

function tick(label, on, act) {
  const box = make("input");
  box.type = "checkbox";
  box.checked = on;
  box.setAttribute("aria-label", label);
  box.addEventListener("change", () => act(box.checked));
  return box;
}

function row(cells) {
  const tr = make("tr");
  for (const cell of cells) {
    const td = make("td");
    td.append(cell);
    tr.append(td);
  }
  return tr;
}

/** Who uses a device. One whose operator was removed can only view. */
function people(d, operators) {
  const list = make("select");
  list.setAttribute("aria-label", `Operator of ${d.name}`);
  const gone = d.whose && !operators.some((o) => o.id === d.whose);
  list.append(new Option("No operator", ""), ...operators.map((o) => new Option(o.name, o.id)));
  if (gone) list.append(new Option("Removed operator, view only", d.whose));
  list.value = d.whose ?? "";
  list.addEventListener("change", () => post("give", { id: d.id, operator: list.value || null }));
  return list;
}

const clock = (utc) => utc?.replace("T", " ").replace("Z", "") ?? "Never";

function show(s) {
  set("address", s.address);
  $("problem").hidden = !s.problem && !s.fault;
  set("problem", [s.problem, s.fault].filter(Boolean).join(". "));
  set("listen", s.on ? "Turn off network access" : "Turn on network access");
  $("listen").dataset.on = s.on;
  set("print", s.fingerprint ?? "Not created yet");

  $("ask").hidden = !s.waiting.length;
  fill($("waiting"), s.waiting, (w) => {
    const li = make("li");
    li.append(
      make("strong", w.name), ` from ${w.from} `,
      button("Accept", `Accept ${w.name}`, () => post("decide", { id: w.id, yes: true })), " ",
      button("Reject", `Reject ${w.name}`, () => post("decide", { id: w.id, yes: false })),
    );
    return li;
  });

  $("closed").hidden = !!s.code;
  $("add").disabled = !s.on;
  $("shown").hidden = !s.code;
  if (s.code) {
    if (code !== s.code.text) $("qr").src = `qr.svg?${Date.now()}`;
    set("code", `${s.code.text.slice(0, 4)}-${s.code.text.slice(4)}`);
    set("left", `Valid for one device, for ${Math.max(1, Math.ceil(s.code.left_s / 60))} min`);
  }
  code = s.code?.text ?? "";

  $("none").hidden = s.devices.length > 0;
  $("devices").hidden = !s.devices.length;
  $("about").hidden = !s.receive;
  for (const el of document.querySelectorAll(".hear")) el.hidden = !s.receive;
  for (const el of document.querySelectorAll(".reach")) el.hidden = !s.aerial;
  for (const el of document.querySelectorAll(".staff")) el.hidden = !s.operators.length;
  const can = [["tune", "may tune"], s.receive && ["listen", "may listen"], s.aerial && ["aerial", "may use the antenna"], ["send", "may transmit"], ["log", "may use the log"]].filter(Boolean);
  // What is offered changes the rows, too.
  const about = [can.length, s.receive, s.aerial, s.operators.map((o) => [o.id, o.name])];
  fill($("devices").tBodies[0], s.devices.map((d) => ({ ...d, about })), (d) => {
    const now = [d.sending && "Transmitting allowed", d.tuning && "Tuning", d.listening && "Listening"].filter(Boolean).join(", ");
    return row([d.name, now || (d.here ? "Viewing" : "Offline"), clock(d.seen),
      ...can.map(([what, words]) => tick(`${d.name} ${words}`, d[what], (yes) => post("grant", { id: d.id, may: what, yes }))),
      ...(s.operators.length ? [people(d, s.operators)] : []),
      button("Remove", `Remove ${d.name}`, () => post("remove", { id: d.id }))]);
  });
  $("operators").hidden = !s.operators.length;
  fill($("operators").tBodies[0], s.operators.map((o) => ({ ...o, about })), (o) => row([o.name,
    ...can.map(([what, words]) => tick(`${o.name} ${words}`, o.may.includes(what), (yes) => post("operator/may", { id: o.id, may: what, yes }))),
    button("Remove", `Remove ${o.name}`, () => post("operator/remove", { id: o.id }))]));

  set("shared", !s.password ? "Off." : s.sessions === 1 ? "On. 1 session." : `On. ${s.sessions} sessions.`);
  $("nopass").disabled = !s.password;
  set("callnow", s.callsign ? `Shown: ${s.callsign}` : "Not shown");
  $("nocall").disabled = !s.callsign;
  fill($("log"), s.log, (l) => make("li", [clock(l.at), l.name, l.what, l.from && `from ${l.from}`].filter(Boolean).join(" ")));
}

async function refresh() {
  try {
    const got = await fetch("state.json", { signal: AbortSignal.timeout(3000) });
    $("shut").hidden = got.status !== 403;
    $("open").hidden = got.status === 403;
    if (got.status === 403) return set("link", "Locked");
    if (!got.ok) throw new Error(String(got.status));
    const state = await got.json();
    show(state);
    set("link", state.on ? "On" : "Off");
  } catch {
    set("link", "The station is not responding");
  }
}

async function loop() {
  await refresh();
  setTimeout(loop, 1000);
}

$("listen").addEventListener("click", () => post("listen", { on: $("listen").dataset.on !== "true" }));
$("add").addEventListener("click", () => post("code", { on: true }));
$("hide").addEventListener("click", () => post("code", { on: false }));
$("nopass").addEventListener("click", () => post("password", { password: null }));
$("nocall").addEventListener("click", () => post("callsign", { callsign: null }));
$("person").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (await post("operator", { name: $("who").value })) $("who").value = "";
});
$("password").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (await post("password", { password: $("secret").value })) $("secret").value = "";
});
$("call").addEventListener("submit", (e) => {
  e.preventDefault();
  post("callsign", { callsign: $("callsign").value });
});

async function start() {
  // The key is after the #, which is not sent when the page loads.
  const key = new URLSearchParams(location.hash.slice(1)).get("key");
  if (key) {
    history.replaceState(null, "", location.pathname);
    await post("open", { key });
  }
  loop();
}
start();
