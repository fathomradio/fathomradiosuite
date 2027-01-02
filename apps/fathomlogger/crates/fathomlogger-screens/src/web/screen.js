// SPDX-License-Identifier: GPL-2.0-or-later
// Looks, and adds a contact when the operator chose that. Written for the browser of an older TV: no newer syntax here.
(function () {
  "use strict";
  var EVERY = 2000;
  /** Without news from the window for this long, what is shown is old. */
  var OLD = 150000;
  function $(id) { return document.getElementById(id); }
  var picture = 0;
  var wanted = 0;
  var last = null;

  function ask(method, path, body, then) {
    var r = new XMLHttpRequest();
    r.open(method, path);
    r.timeout = 8000;
    if (body) r.setRequestHeader("Content-Type", "application/json");
    r.onload = function () {
      var got = null;
      try { got = JSON.parse(r.responseText); } catch (e) { got = null; }
      then(r.status, got);
    };
    r.onerror = r.ontimeout = function () { then(0, null); };
    r.send(body ? JSON.stringify(body) : null);
  }

  function only(id) {
    ["out", "waiting", "nothing", "in"].forEach(function (one) { $(one).hidden = one !== id; });
    $("foot").hidden = id !== "in" && id !== "nothing";
  }

  function ago(ms) {
    var minutes = Math.floor(Math.max(0, ms) / 60000);
    return minutes < 1 ? "now" : minutes < 90 ? minutes + " min" : Math.round(minutes / 60) + " h";
  }

  function cell(row, text, below) {
    var td = document.createElement("td");
    td.textContent = text;
    if (below) {
      var small = document.createElement("small");
      small.textContent = below;
      td.appendChild(small);
    }
    row.appendChild(td);
  }

  /** As many lines as fit. The rest is told as a number. */
  function lines(s) {
    var body = $("spots");
    var list = $("list");
    while (body.firstChild) body.removeChild(body.firstChild);
    $("none").hidden = s.spots.length > 0;
    var bottom = list.getBoundingClientRect().bottom;
    if (document.body.className === "both" && window.innerHeight > window.innerWidth) bottom = window.innerHeight * 0.95;
    var shown = 0;
    for (var i = 0; i < s.spots.length; i++) {
      var one = s.spots[i];
      var row = document.createElement("tr");
      cell(row, one.call);
      cell(row, one.mhz);
      cell(row, one.mode);
      cell(row, one.place || "–", one.why);
      cell(row, ago(s.now_ms - one.heardMs));
      body.appendChild(row);
      if (row.getBoundingClientRect().bottom > bottom) {
        body.removeChild(row);
        break;
      }
      shown++;
    }
    $("more").textContent = s.spots.length > shown ? s.spots.length - shown + " more in FathomLogger" : "";
  }

  var most = 50;
  var read = "";
  var asked = 0;
  var soon = null;

  /** The contacts, newest first. Drawn again only when they changed. */
  function contacts(got) {
    var text = JSON.stringify(got);
    if (text === read) return;
    read = text;
    var list = $("contacts");
    while (list.firstChild) list.removeChild(list.firstChild);
    got.contacts.forEach(function (c) {
      var row = document.createElement("li");
      var call = document.createElement("strong");
      call.textContent = c.call;
      row.appendChild(call);
      row.appendChild(document.createTextNode([c.band, c.mode, c.place].filter(Boolean).join(" · ")));
      var below = document.createElement("small");
      var when = c.date + " " + c.time.slice(0, 2) + ":" + c.time.slice(2) + "z";
      below.textContent = [when, c.sent && "sent " + c.sent, c.received && "rcvd " + c.received].filter(Boolean).join(" · ");
      row.appendChild(below);
      list.appendChild(row);
    });
    $("empty").textContent = got.contacts.length ? "" : $("find").value ? "No contact matches." : "No contacts yet.";
    $("older").hidden = !got.more || most >= 500;
  }

  function forget() {
    read = "";
    asked++;
    clearTimeout(soon);
    $("find").value = "";
    $("wrote").textContent = "";
    fresh();
    var list = $("contacts");
    while (list.firstChild) list.removeChild(list.firstChild);
  }

  function logs(name) { return name === "log" || name === "write"; }

  // The radio fills these in until the operator types there.
  var typed = { mhz: false, mode: false, sent: false, received: false };
  var key = "";
  function dial(d) {
    if (d && !typed.mhz && $("mhz").value !== d.mhz) $("mhz").value = d.mhz;
    if (d && d.mode && !typed.mode && $("mode").value !== d.mode) $("mode").value = d.mode;
    reports();
  }
  function reports() {
    var mode = $("mode").value;
    var usual = mode === "CW" || mode === "RTTY" ? "599" : mode === "FT8" || mode === "FT4" ? "" : "59";
    ["sent", "received"].forEach(function (id) { if (!typed[id]) $(id).value = usual; });
  }
  function fresh() {
    key = "";
    ["call", "place", "note"].forEach(function (id) { $(id).value = ""; });
    Object.keys(typed).forEach(function (id) { typed[id] = false; });
    $("again").hidden = true;
    if (last) dial(last.dial);
    reports();
  }
  function write(again) {
    if (!$("call").value.trim()) { $("call").focus(); return; }
    // One key for one contact. When no answer came, the same one is asked for again.
    if (!key) key = Date.now().toString(36) + "-" + Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2);
    var entry = { key: key, again: again };
    ["call", "mhz", "mode", "sent", "received", "place", "note"].forEach(function (id) { entry[id] = $(id).value.trim(); });
    $("save").disabled = $("again").disabled = true;
    $("wrote").textContent = "";
    ask("POST", "write", entry, function (status, got) {
      $("save").disabled = $("again").disabled = false;
      $("again").hidden = !(got && got.kind === "dupe");
      if (status !== 200 || !got) {
        $("wrote").textContent = got && got.error ? got.error : "No answer. Press Log contact once more. It is not added twice.";
        return;
      }
      $("wrote").textContent = (got.kind === "saved" ? "Logged: " : got.kind === "dupe" ? "Already in the log: " : "") + got.text;
      if (got.kind !== "saved") return;
      fresh();
      $("call").focus();
      readLog();
    });
  }
  ["mhz", "mode", "sent", "received"].forEach(function (id) {
    $(id).oninput = $(id).onchange = function () { typed[id] = $(id).value !== ""; if (id === "mode") reports(); };
  });
  // Another call is another contact.
  $("call").oninput = function () { key = ""; $("again").hidden = true; };
  $("add").onsubmit = function (event) { event.preventDefault(); write(false); };
  $("again").onclick = function () { write(true); };

  function readLog() {
    var mine = ++asked;
    clearTimeout(soon);
    ask("POST", "log.json", { text: $("find").value, most: most }, function (status, got) {
      // An answer to an older search is dropped.
      if (mine !== asked) return;
      if (status === 200 && got) contacts(got);
      else if (got && got.error) $("empty").textContent = got.error;
      soon = setTimeout(function () { if (logs(document.body.className)) readLog(); }, 10000);
    });
  }

  $("find").oninput = function () {
    most = 50;
    asked++;
    clearTimeout(soon);
    soon = setTimeout(readLog, 400);
  };
  $("older").onclick = function () { most = Math.min(500, most * 2); readLog(); };

  function map(version) {
    if (!version || version === wanted) return;
    wanted = version;
    // The old picture stays until the new one is there.
    var next = new Image();
    next.onload = function () {
      if (version < picture) return;
      picture = version;
      $("picture").src = next.src;
    };
    next.onerror = function () { wanted = picture; };
    next.src = "map.svg?v=" + version;
  }

  function show(s) {
    last = s;
    if (s.state !== "in" || s.show === "nothing") {
      if (logs(document.body.className)) forget();
      document.body.className = "";
    }
    if (s.state === "out") {
      if ($("out").hidden) {
        only("out");
        $("name").focus();
      }
      return;
    }
    if (s.state === "waiting") return only("waiting");
    if (s.show === "nothing") {
      $("more").textContent = "";
      only("nothing");
      return;
    }
    var before = document.body.className;
    document.body.className = s.show;
    only("in");
    if (logs(s.show)) {
      $("more").textContent = "";
      if (s.show === "write") dial(s.dial);
      if (before !== s.show) readLog();
      return;
    }
    // Nothing of the log stays on a screen that no longer shows it.
    if (logs(before)) forget();
    map(s.map);
    if (s.show !== "map") lines(s);
    else $("more").textContent = "";
  }

  function old(text) {
    if ($("old").textContent !== text) $("old").textContent = text;
  }

  function look() {
    ask("GET", "status.json", null, function (status, s) {
      if (status === 200 && s) {
        show(s);
        // The log is read as it is now, and does not wait for the window.
        old(!logs(s.show) && (s.age_ms === null || s.age_ms > OLD) ? "FathomLogger has stopped updating this" : "");
      } else if (last) {
        old("FathomLogger is not responding. This is old");
      }
      setTimeout(look, EVERY);
    });
  }

  $("out").onsubmit = function (event) {
    event.preventDefault();
    $("said").textContent = "";
    ask("POST", "join", { code: $("code").value, name: $("name").value }, function (status, got) {
      if (status === 200) only("waiting");
      else $("said").textContent = got && got.error ? got.error : "FathomLogger is not responding";
    });
  };
  $("compare").hidden = location.protocol !== "https:";
  setInterval(function () { $("utc").textContent = new Date().toISOString().slice(11, 16) + " UTC"; }, 1000);
  window.onresize = function () { if (last) show(last); };
  look();
})();
