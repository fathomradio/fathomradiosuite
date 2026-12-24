// SPDX-License-Identifier: MIT
// Only looks. Written for the browser of an older TV: no newer syntax here.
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
    var list = $("contacts");
    while (list.firstChild) list.removeChild(list.firstChild);
  }

  function readLog() {
    var mine = ++asked;
    clearTimeout(soon);
    ask("POST", "log.json", { text: $("find").value, most: most }, function (status, got) {
      // An answer to an older search is dropped.
      if (mine !== asked) return;
      if (status === 200 && got) contacts(got);
      else if (got && got.error) $("empty").textContent = got.error;
      soon = setTimeout(function () { if (document.body.className === "log") readLog(); }, 10000);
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
      if (document.body.className === "log") forget();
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
    if (s.show === "log") {
      $("more").textContent = "";
      if (before !== "log") readLog();
      return;
    }
    // Nothing of the log stays on a screen that no longer shows it.
    if (before === "log") forget();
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
        old(s.show !== "log" && (s.age_ms === null || s.age_ms > OLD) ? "FathomLogger does not update this now" : "");
      } else if (last) {
        old("FathomLogger does not answer. This is old");
      }
      setTimeout(look, EVERY);
    });
  }

  $("out").onsubmit = function (event) {
    event.preventDefault();
    $("said").textContent = "";
    ask("POST", "join", { code: $("code").value, name: $("name").value }, function (status, got) {
      if (status === 200) only("waiting");
      else $("said").textContent = got && got.error ? got.error : "FathomLogger does not answer";
    });
  };
  $("compare").hidden = location.protocol !== "https:";
  setInterval(function () { $("utc").textContent = new Date().toISOString().slice(11, 16) + " UTC"; }, 1000);
  window.onresize = function () { if (last) show(last); };
  look();
})();
