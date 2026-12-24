// SPDX-License-Identifier: MIT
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
    say(got.ok ? "" : ((await got.json()).error ?? "That did not work"));
    if (got.ok) await refresh();
    return got.ok;
  } catch {
    say("The station did not answer");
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

const clock = (utc) => utc?.replace("T", " ").replace("Z", "") ?? "Never";

function show(s) {
  set("address", s.address);
  $("problem").hidden = !s.problem && !s.fault;
  set("problem", [s.problem, s.fault].filter(Boolean).join(". "));
  set("listen", s.on ? "Turn off" : "Turn on");
  $("listen").dataset.on = s.on;
  set("print", s.fingerprint ?? "None yet");

  $("ask").hidden = !s.waiting.length;
  fill($("waiting"), s.waiting, (w) => {
    const li = make("li");
    li.append(
      make("strong", w.name), ` from ${w.from} `,
      button("Accept", `Accept ${w.name}`, () => post("decide", { id: w.id, yes: true })), " ",
      button("Refuse", `Refuse ${w.name}`, () => post("decide", { id: w.id, yes: false })),
    );
    return li;
  });

  $("closed").hidden = !!s.code;
  $("add").disabled = !s.on;
  $("shown").hidden = !s.code;
  if (s.code) {
    if (code !== s.code.text) $("qr").src = `qr.svg?${Date.now()}`;
    set("code", `${s.code.text.slice(0, 4)}-${s.code.text.slice(4)}`);
    set("left", `Works once, for ${Math.max(1, Math.ceil(s.code.left_s / 60))} more minutes`);
  }
  code = s.code?.text ?? "";

  $("none").hidden = s.devices.length > 0;
  $("devices").hidden = !s.devices.length;
  $("hear").hidden = $("about").hidden = !s.receive;
  fill($("devices").tBodies[0], s.devices, (d) => {
    const tr = make("tr");
    const tune = make("input");
    tune.type = "checkbox";
    tune.checked = d.tune;
    tune.setAttribute("aria-label", `${d.name} may tune`);
    tune.addEventListener("change", () => post("grant", { id: d.id, yes: tune.checked }));
    const listen = make("input");
    listen.type = "checkbox";
    listen.checked = d.listen;
    listen.setAttribute("aria-label", `${d.name} may listen`);
    listen.addEventListener("change", () => post("listener", { id: d.id, yes: listen.checked }));
    const now = [d.tuning && "Tuning", d.listening && "Listening"].filter(Boolean).join(", ");
    const cells = [d.name, now || (d.here ? "Viewing" : "Away"), clock(d.seen), tune, ...(s.receive ? [listen] : []),
      button("Remove", `Remove ${d.name}`, () => post("remove", { id: d.id }))];
    for (const cell of cells) {
      const td = make("td");
      td.append(cell);
      tr.append(td);
    }
    return tr;
  });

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
    set("link", "The station is not answering");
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
