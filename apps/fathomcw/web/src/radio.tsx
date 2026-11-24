import { useEffect, useRef, useState } from "react"
import { Button } from "./components/ui/button"
import { apiToken } from "./tune"

export type RigSnapshot = {
  state: string
  frequencyHz?: number | null
  mode?: string | null
  band?: string
  error?: string | null
  link?: string | null
  ok?: boolean
  reason?: string
  detail?: string
  overridden?: boolean
}

type Preset = {
  name: string
  detail: string
  example: string
  kind: string
}

type Fields = {
  host: string
  port: string
  serial: string
  baud: string
  model: string
  transport: "tcp" | "serial"
}

const EMPTY: Fields = {
  host: "127.0.0.1",
  port: "4532",
  serial: "",
  baud: "9600",
  model: "2036",
  transport: "tcp",
}

type Invoke = (command: string, args?: object) => Promise<unknown>

function tauriInvoke(): Invoke | null {
  const tauri = (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__
  return tauri?.core?.invoke ?? null
}

export function hasTauri() {
  return tauriInvoke() !== null
}

function authHeaders(): HeadersInit {
  const headers: Record<string, string> = { "content-type": "application/json" }
  const token = apiToken()
  if (token) headers["x-api-token"] = token
  return headers
}

export async function readRig(): Promise<RigSnapshot | null> {
  try {
    const response = await fetch("/api/rig")
    const type = response.headers.get("content-type") ?? ""
    if (response.ok && type.includes("json")) {
      const body = (await response.json()) as RigSnapshot
      if (body.state) return body
    }
  } catch {
    // The desktop window has no listener. Ask the shell.
  }
  const invoke = tauriInvoke()
  if (!invoke) return null
  try {
    return (await invoke("cat_status")) as RigSnapshot
  } catch {
    return null
  }
}

function inferKind(preset: Preset) {
  if (preset.kind) return preset.kind
  if (preset.example.startsWith("rigctld:")) return "rigctld"
  if (preset.example.startsWith("kenwood:/") || preset.example.includes("COM")) return "kenwood-serial"
  if (preset.example.startsWith("kenwood:")) return "kenwood-tcp"
  if (preset.example.startsWith("hamlib:")) return "hamlib"
  if (preset.example.startsWith("flrig:")) return "flrig"
  return "rigctld"
}

function fieldsFromExample(kind: string, example: string): Fields {
  const next = { ...EMPTY }
  if (kind === "flrig") {
    next.port = "12345"
    const rest = example.slice("flrig:".length)
    const [host, port] = rest.split(":")
    if (host) next.host = host
    if (port) next.port = port
    next.transport = "tcp"
  }
  if (kind === "rigctld" || kind === "kenwood-tcp") {
    const rest = example.split(":").slice(1).join(":")
    const [host, port] = rest.split(":")
    if (host) next.host = host
    if (port) next.port = port
    next.transport = "tcp"
  }
  if (kind === "kenwood-serial") {
    const rest = example.slice("kenwood:".length)
    const [serial, baud] = rest.split(",")
    if (serial) next.serial = serial
    if (baud) next.baud = baud
    next.transport = "serial"
  }
  if (kind === "hamlib") {
    const rest = example.slice("hamlib:".length)
    const [model, dest] = rest.split("@")
    if (model) next.model = model
    if (dest?.startsWith("/") || dest?.toUpperCase().startsWith("COM")) {
      const [serial, baud] = dest.split(",")
      next.serial = serial
      if (baud) next.baud = baud
      next.transport = "serial"
    } else if (dest) {
      const [host, port] = dest.split(":")
      if (host) next.host = host
      if (port) next.port = port
      next.transport = "tcp"
    }
  }
  return next
}

function buildLink(kind: string, fields: Fields) {
  if (kind === "none") return ""
  if (kind === "rigctld") return `rigctld:${fields.host}:${fields.port}`
  if (kind === "kenwood-tcp" || (kind === "kenwood-serial" && fields.transport === "tcp")) {
    return `kenwood:${fields.host}:${fields.port}`
  }
  if (kind === "kenwood-serial" || (kind === "kenwood-tcp" && fields.transport === "serial")) {
    return `kenwood:${fields.serial},${fields.baud}`
  }
  if (kind === "hamlib") {
    if (fields.transport === "serial") return `hamlib:${fields.model}@${fields.serial},${fields.baud}`
    return `hamlib:${fields.model}@${fields.host}:${fields.port}`
  }
  if (kind === "flrig") return `flrig:${fields.host}:${fields.port || "12345"}`
  return ""
}

export function RadioSetup({ current, onChanged }: { current?: string | null; onChanged: () => void }) {
  const [presets, setPresets] = useState<Preset[]>([])
  const [kind, setKind] = useState("none")
  const [fields, setFields] = useState<Fields>(EMPTY)
  const [ports, setPorts] = useState<string[]>([])
  const [token, setToken] = useState(apiToken())
  const [note, setNote] = useState("")
  const [busy, setBusy] = useState(false)
  const seeded = useRef(false)

  useEffect(() => {
    if (seeded.current || !current) return
    seeded.current = true
    if (current.startsWith("rigctld:")) choose("rigctld", current)
    else if (current.startsWith("kenwood:/") || /^kenwood:COM/i.test(current)) choose("kenwood-serial", current)
    else if (current.startsWith("kenwood:")) choose("kenwood-tcp", current)
    else if (current.startsWith("hamlib:")) choose("hamlib", current)
    else if (current.startsWith("flrig:")) choose("flrig", current)
  }, [current])

  useEffect(() => {
    void (async () => {
      const loaded = await loadPresets()
      setPresets(loaded)
      const listed = await loadPorts()
      setPorts(listed)
      if (listed[0]) setFields((current) => ({ ...current, serial: current.serial || listed[0] }))
    })()
  }, [])

  function choose(nextKind: string, example: string) {
    setKind(nextKind)
    setFields(fieldsFromExample(nextKind, example))
    setNote("")
  }

  const link = buildLink(kind, fields)
  const kenwood = kind === "kenwood-tcp" || kind === "kenwood-serial"
  const hamlib = kind === "hamlib"
  const showTcp = kind === "rigctld" || kind === "flrig" || ((kenwood || hamlib) && fields.transport === "tcp")
  const showSerial = (kenwood || hamlib) && fields.transport === "serial"

  async function run(action: "test" | "apply") {
    setBusy(true)
    setNote("")
    try {
      const result = await (action === "test" ? testLink(link) : applyLink(link))
      if (result.ok === false) {
        setNote(result.reason || result.error || "The radio did not answer.")
      } else if (action === "test") {
        const khz = (result.frequencyHz ?? 0) / 1000
        setNote(`Read ${khz.toFixed(3)} kHz ${result.mode ?? ""} ${result.band ? `· ${result.band} m` : ""}`.trim())
      } else {
        const where = result.overridden ? "Saved. FATHOM_CAT is overriding that setting." : "CAT updated."
        const khz = typeof result.frequencyHz === "number" ? ` Dial ${(result.frequencyHz / 1000).toFixed(3)} kHz ${result.mode ?? ""}.` : ""
        setNote(`${where}${khz} ${result.error ?? ""}`.trim())
        onChanged()
      }
    } catch (err) {
      setNote(err instanceof Error ? err.message : "The radio did not answer.")
    } finally {
      setBusy(false)
    }
  }

  return (
    <section className="flex flex-col gap-3 border-b border-line bg-panel/80 px-4 py-3 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-xs tracking-[0.16em] text-muted">RADIO</span>
        <select
          className="h-8 rounded-md border border-line bg-abyss px-2 text-sm text-ink"
          value={kind}
          onChange={(event) => {
            const next = event.target.value
            const preset = presets.find((item) => inferKind(item) === next)
            choose(next, preset?.example ?? "")
          }}
        >
          <option value="none">None</option>
          {presets.map((preset) => (
            <option key={preset.example} value={inferKind(preset)}>
              {preset.name}
            </option>
          ))}
        </select>
        {kenwood ? (
          <select
            className="h-8 rounded-md border border-line bg-abyss px-2 text-sm text-ink"
            value={fields.transport}
            onChange={(event) => setFields({ ...fields, transport: event.target.value === "serial" ? "serial" : "tcp" })}
          >
            <option value="tcp">TCP</option>
            <option value="serial">Serial</option>
          </select>
        ) : null}
        {hamlib ? (
          <>
            <label className="flex items-center gap-2 text-xs text-muted">
              Model
              <input
                className="h-8 w-24 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
                value={fields.model}
                onChange={(event) => setFields({ ...fields, model: event.target.value })}
              />
            </label>
            <select
              className="h-8 rounded-md border border-line bg-abyss px-2 text-sm text-ink"
              value={["2036", "3073", "1"].includes(fields.model) ? fields.model : ""}
              onChange={(event) => {
                if (event.target.value) setFields({ ...fields, model: event.target.value })
              }}
            >
              <option value="2036">2036 Flex 6xxx</option>
              <option value="3073">3073 IC-7300</option>
              <option value="1">1 dummy</option>
              <option value="">Custom</option>
            </select>
            <select
              className="h-8 rounded-md border border-line bg-abyss px-2 text-sm text-ink"
              value={fields.transport}
              onChange={(event) => setFields({ ...fields, transport: event.target.value === "serial" ? "serial" : "tcp" })}
            >
              <option value="tcp">TCP</option>
              <option value="serial">Serial</option>
            </select>
          </>
        ) : null}
      </div>
      {showTcp ? (
          <div className="flex flex-wrap items-center gap-2">
            <label className="flex items-center gap-2 text-xs text-muted">
              Host
              <input
                className="h-8 w-40 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
                value={fields.host}
                onChange={(event) => setFields({ ...fields, host: event.target.value })}
              />
            </label>
            <label className="flex items-center gap-2 text-xs text-muted">
              Port
              <input
                className="h-8 w-24 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
                value={fields.port}
                onChange={(event) => setFields({ ...fields, port: event.target.value })}
              />
            </label>
          </div>
      ) : null}
      {showSerial ? (
        <div className="flex flex-wrap items-center gap-2">
          <label className="flex items-center gap-2 text-xs text-muted">
            Serial port
            <select
              className="h-8 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
              value={fields.serial}
              onChange={(event) => setFields({ ...fields, serial: event.target.value })}
            >
              <option value="">Select a port</option>
              {ports.map((port) => (
                <option key={port} value={port}>
                  {port}
                </option>
              ))}
              {fields.serial && !ports.includes(fields.serial) ? <option value={fields.serial}>{fields.serial}</option> : null}
            </select>
          </label>
          <label className="flex items-center gap-2 text-xs text-muted">
            Baud
            <select
              className="h-8 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
              value={fields.baud}
              onChange={(event) => setFields({ ...fields, baud: event.target.value })}
            >
              {["4800", "9600", "19200", "38400", "57600", "115200"].map((baud) => (
                <option key={baud} value={baud}>
                  {baud}
                </option>
              ))}
            </select>
          </label>
        </div>
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-2 text-xs text-muted">
          API token
          <input
            className="h-8 w-40 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
            value={token}
            placeholder="only off this machine"
            onChange={(event) => {
              setToken(event.target.value)
              try {
                localStorage.setItem("fathom.apiToken", event.target.value)
              } catch {
                // Private mode can refuse storage. The header is still sent this session.
              }
            }}
          />
        </label>
        <Button variant="outline" disabled={busy || kind === "none"} onClick={() => void run("test")}>
          Test connection
        </Button>
        <Button disabled={busy} onClick={() => void run("apply")}>
          Apply
        </Button>
        <span className="font-mono text-xs text-muted">{link || "no radio"}</span>
      </div>
      {note ? <p className="text-xs text-foam">{note}</p> : null}
      {presets.find((preset) => inferKind(preset) === kind)?.detail ? (
        <p className="text-xs text-muted">{presets.find((preset) => inferKind(preset) === kind)?.detail}</p>
      ) : null}
    </section>
  )
}

async function loadPresets(): Promise<Preset[]> {
  try {
    const response = await fetch("/api/presets")
    const type = response.headers.get("content-type") ?? ""
    if (response.ok && type.includes("json")) {
      const body = (await response.json()) as Preset[]
      if (Array.isArray(body) && body.length) return body
    }
  } catch {
    // Desktop shell.
  }
  const invoke = tauriInvoke()
  if (!invoke) return []
  return (await invoke("cat_presets")) as Preset[]
}

async function loadPorts(): Promise<string[]> {
  try {
    const response = await fetch("/api/serial-ports")
    const type = response.headers.get("content-type") ?? ""
    if (response.ok && type.includes("json")) {
      const body = (await response.json()) as string[]
      if (Array.isArray(body)) return body
    }
  } catch {
    // Desktop shell.
  }
  const invoke = tauriInvoke()
  if (!invoke) return []
  return (await invoke("cat_ports")) as string[]
}

async function testLink(cat: string): Promise<RigSnapshot> {
  const invoke = tauriInvoke()
  try {
    const response = await fetch("/api/rig/test", {
      method: "POST",
      headers: authHeaders(),
      body: JSON.stringify({ cat }),
    })
    if (response.status === 401) return { state: "off", ok: false, reason: "API token required" }
    const type = response.headers.get("content-type") ?? ""
    if (type.includes("json")) return (await response.json()) as RigSnapshot
  } catch {
    if (!invoke) throw new Error("No listener is running.")
  }
  if (!invoke) return { state: "off", ok: false, reason: "No listener is running." }
  return (await invoke("cat_test", { cat })) as RigSnapshot
}

async function applyLink(cat: string): Promise<RigSnapshot> {
  const invoke = tauriInvoke()
  try {
    const response = await fetch("/api/rig/connect", {
      method: "POST",
      headers: authHeaders(),
      body: JSON.stringify({ cat }),
    })
    if (response.status === 401) return { state: "off", ok: false, reason: "API token required" }
    const type = response.headers.get("content-type") ?? ""
    if (response.ok && type.includes("json")) return { ...(await response.json() as RigSnapshot), ok: true }
    if (type.includes("json")) {
      const body = (await response.json()) as RigSnapshot
      return { ...body, ok: false, reason: body.reason || "Could not save CAT" }
    }
  } catch {
    if (!invoke) throw new Error("No listener is running.")
  }
  if (!invoke) return { state: "off", ok: false, reason: "No listener is running." }
  return (await invoke("cat_apply", { cat })) as RigSnapshot
}

export function rigLabel(rig: RigSnapshot | null) {
  if (!rig || rig.state === "off") return "CAT off"
  if (rig.state === "connected") return "CAT connected"
  return "CAT disconnected"
}
