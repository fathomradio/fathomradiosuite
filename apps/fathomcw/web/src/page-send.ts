// Sending from a listener's page. The listener checks everything again: it
// answers only a paired device that its operator lets send, for the one page
// that armed. Nothing here is ever sent twice or kept for later.
import type { SendStatus } from "./send.ts"

/** Shorter than the 3 seconds after which the listener disarms a quiet page. */
const ANSWER_MS = 2_000

/** The key of this page while it is armed. */
let session: string | null = null
/** Orders are numbered, so the listener can refuse one that arrives late. */
let number = 0
/** Texts go one after the other. Stop and disarm drop those still to go. */
let texts: Promise<unknown> = Promise.resolve()
let round = 0
let idle: SendStatus = closed("")

function closed(station: string, line?: string): SendStatus {
  return { open: true, armed: false, connected: false, station, sending: null, waiting: 0, lines: line ? [line] : [] }
}

async function post<T>(what: string, body: object, last = false): Promise<T> {
  let response: Response
  try {
    response = await fetch(`/api/send/${what}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
      // Lets the last word out while the page closes.
      keepalive: last,
      signal: AbortSignal.timeout(ANSWER_MS),
    })
  } catch {
    throw new Error("The listener is not responding.")
  }
  const answer = (await response.json().catch(() => ({}))) as T & { reason?: string }
  if (!response.ok) throw new Error(answer.reason ?? `The listener answered ${response.status}.`)
  return answer
}

function drop() {
  round += 1
  texts = Promise.resolve()
}

async function disarm() {
  const old = session
  session = null
  drop()
  idle = closed("")
  if (old) await post("disarm", { session: old }, true)
}

async function arm(speed: object) {
  drop()
  const mine = round
  const { session: fresh } = await post<{ session: string }>("arm", speed)
  // Closed while this was on its way.
  if (mine !== round) return void (await post("disarm", { session: fresh }, true))
  number = 0
  session = fresh
}

async function status(): Promise<SendStatus> {
  const asked = session
  const now = await post<{ armedBy: string | null; ended: string | null; keyer: SendStatus | null }>("status", { session: asked })
  // Armed or disarmed while this was on its way.
  if (asked !== session) return idle
  if (now.keyer) return now.keyer
  if (asked) {
    session = null
    drop()
    idle = closed("", now.ended ?? "transmitting is not allowed")
  }
  return now.armedBy ? { ...idle, open: false, station: `${now.armedBy} may transmit now` } : idle
}

async function send(text: string, label: string) {
  const [mine, of] = [round, session]
  if (!of) throw new Error("Press Allow transmitting first.")
  const next = texts.then(async () => {
    if (mine !== round) return
    number += 1
    try {
      await post("text", { session: of, number, text, label })
    } catch (err) {
      // It may or may not have arrived. Those after it make no sense alone.
      if (mine === round) drop()
      throw err
    }
  })
  texts = next.catch(() => {})
  await next
}

/** The desktop shell's commands, done by the listener. */
export async function sendFromPage(command: string, args: object = {}): Promise<unknown> {
  const given = args as { on?: boolean; text?: string; label?: string; charWpm?: number; overallWpm?: number }
  const speed = { charWpm: given.charWpm, overallWpm: given.overallWpm }
  switch (command) {
    case "send_open":
    case "send_close":
      return disarm()
    case "send_status":
      return status()
    case "send_arm":
      return given.on ? arm(speed) : disarm()
    case "send_text":
      return send(given.text ?? "", given.label ?? "")
    case "send_stop":
      drop()
      number += 1
      return session ? post("stop", { session, number }) : undefined
    case "send_speed":
      return session ? post("speed", { session, ...speed }) : undefined
    default:
      throw new Error("This works in the desktop app.")
  }
}

if (typeof window !== "undefined") {
  window.addEventListener("pagehide", () => void disarm().catch(() => {}))
}
