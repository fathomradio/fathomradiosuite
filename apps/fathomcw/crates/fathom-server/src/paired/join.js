// Joining with the one-time code. The listener decides what a device may do.

const $ = (id) => document.getElementById(id);

async function look() {
  try {
    const got = await fetch("/join/state", { signal: AbortSignal.timeout(3000) });
    const { state } = await got.json();
    if (state === "in") return location.replace("/");
    $("out").hidden = state !== "out";
    $("waiting").hidden = state !== "waiting";
  } catch {
    $("said").textContent = "The listener is not answering";
  }
  setTimeout(look, 1500);
}

$("out").addEventListener("submit", async (event) => {
  event.preventDefault();
  $("said").textContent = "";
  try {
    const got = await fetch("/join", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code: $("code").value, name: $("name").value }),
      signal: AbortSignal.timeout(5000),
    });
    if (!got.ok) {
      $("said").textContent = (await got.json()).reason;
      return;
    }
    $("out").hidden = true;
    $("waiting").hidden = false;
  } catch {
    $("said").textContent = "The listener did not answer";
  }
});

// The code from the QR is after the #, which no server sees. Take it off the
// address so it is not kept in the history.
const code = new URLSearchParams(location.hash.slice(1)).get("code");
if (code) {
  $("code").value = code;
  history.replaceState(null, "", location.pathname);
}
look();
