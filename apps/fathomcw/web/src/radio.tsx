import { useEffect, useRef, useState } from "react"
import { Button } from "@fathom/ui"
import { apiToken } from "./tune"
import { authHeaders, tauriInvoke, type RigSnapshot } from "./rig-client"
import { ManagedRigctld, ModelPicker } from "./managed-rig"
import { useRigModels } from "./use-rig-models"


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
  const shell = tauriInvoke() !== null
  const { models, source } = useRigModels()

  useEffect(() => {
    if (seeded.current || !current) return
    seeded.current = true
    const invoke = tauriInvoke()
    if (invoke && current.startsWith("rigctld:")) {
      // The managed rigctld's own address opens its panel, not the plain rigctld one.
      void (invoke("rigctld_status") as Promise<{ enabled: boolean; link: string }>)
        .then((panel) => {
          if (panel.enabled && panel.link === current) setKind("managed")
        })
        .catch(() => {})
    }
    const seed = (nextKind: string) => {
      setKind(nextKind)
      setFields(fieldsFromExample(nextKind, current))
    }
    if (current.startsWith("rigctld:")) seed("rigctld")
    else if (current.startsWith("kenwood:/") || /^kenwood:COM/i.test(current)) seed("kenwood-serial")
    else if (current.startsWith("kenwood:")) seed("kenwood-tcp")
    else if (current.startsWith("hamlib:")) seed("hamlib")
    else if (current.startsWith("flrig:")) seed("flrig")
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
        setNote(result.reason || result.error || "The radio is not responding.")
      } else if (action === "test") {
        const khz = (result.frequencyHz ?? 0) / 1000
        setNote(`Read ${khz.toFixed(3)} kHz ${result.mode ?? ""} ${result.band ? `· ${result.band} m` : ""}`.trim())
      } else {
        const where = result.overridden ? "Saved. FATHOM_CAT is overriding that setting." : "Saved."
        const khz = typeof result.frequencyHz === "number" ? ` The radio is on ${(result.frequencyHz / 1000).toFixed(3)} kHz ${result.mode ?? ""}.` : ""
        setNote(`${where}${khz} ${result.error ?? ""}`.trim())
        onChanged()
      }
    } catch (err) {
      setNote(err instanceof Error ? err.message : "The radio is not responding.")
    } finally {
      setBusy(false)
    }
  }

  return (
    <section className="flex flex-col gap-3 border-b border-line bg-panel/80 px-4 py-3 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-xs text-muted">Radio</span>
        <select
          className="h-8 rounded-md border border-line bg-abyss px-2 text-sm text-ink"
          aria-label="Radio link"
          value={kind}
          onChange={(event) => {
            const next = event.target.value
            const preset = presets.find((item) => inferKind(item) === next)
            choose(next, preset?.example ?? "")
          }}
        >
          <option value="none">None</option>
          {shell ? <option value="managed">Any Hamlib radio (FathomCW runs rigctld)</option> : null}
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
            <option value="tcp">Network (TCP)</option>
            <option value="serial">Serial or USB</option>
          </select>
        ) : null}
        {hamlib ? (
          <>
            {models.length ? (
              <ModelPicker
                models={models}
                source={source}
                value={Number(fields.model)}
                onChange={(id) => setFields({ ...fields, model: String(id) })}
              />
            ) : (
              <label className="flex items-center gap-2 text-xs text-muted">
                Hamlib model number
                <input
                  className="h-8 w-24 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
                  value={fields.model}
                  onChange={(event) => setFields({ ...fields, model: event.target.value })}
                />
              </label>
            )}
            <select
              className="h-8 rounded-md border border-line bg-abyss px-2 text-sm text-ink"
              value={fields.transport}
              onChange={(event) => setFields({ ...fields, transport: event.target.value === "serial" ? "serial" : "tcp" })}
            >
              <option value="tcp">Network (TCP)</option>
              <option value="serial">Serial or USB</option>
            </select>
          </>
        ) : null}
      </div>
      {kind === "managed" ? (
        <ManagedRigctld
          ports={ports}
          onChanged={() => {
            setNote("")
            onChanged()
          }}
        />
      ) : null}
      {showTcp ? (
          <div className="flex flex-wrap items-center gap-2">
            <label className="flex items-center gap-2 text-xs text-muted">
              Address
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
            Speed (baud)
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
      <div className={kind === "managed" ? "hidden" : "flex flex-wrap items-center gap-2"}>
        <label className="flex items-center gap-2 text-xs text-muted">
          API token
          <input
            className="h-8 w-52 rounded-md border border-line bg-abyss px-2 font-mono text-sm text-ink"
            value={token}
            placeholder="Only for another computer"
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
        <span className="font-mono text-xs text-muted">{link}</span>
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
    if (response.status === 401) return { state: "off", ok: false, reason: "This listener needs its API token" }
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
    if (response.status === 401) return { state: "off", ok: false, reason: "This listener needs its API token" }
    const type = response.headers.get("content-type") ?? ""
    if (response.ok && type.includes("json")) return { ...(await response.json() as RigSnapshot), ok: true }
    if (type.includes("json")) {
      const body = (await response.json()) as RigSnapshot
      return { ...body, ok: false, reason: body.reason || "The radio setting was not saved" }
    }
  } catch {
    if (!invoke) throw new Error("No listener is running.")
  }
  if (!invoke) return { state: "off", ok: false, reason: "No listener is running." }
  return (await invoke("cat_apply", { cat })) as RigSnapshot
}

