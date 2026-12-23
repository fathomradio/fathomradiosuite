import { Button } from "@fathom/ui"
import { useEffect, useState } from "react"

import type { Backend, PhoneAccount, PhoneService, PhoneView } from "./api.ts"

const SERVICES: Record<PhoneService, { name: string; about: string; fields: [keyof PhoneAccount, string, string, boolean][] }> = {
  pushover: {
    name: "Pushover",
    about: "Needs the Pushover app and an account. Register an application at pushover.net to get a token of your own.",
    fields: [["token", "Application token", "", true], ["to", "User key", "", true], ["place", "Device, or empty for all", "", false]],
  },
  ntfy: {
    name: "ntfy",
    about: "Free, with no account. Choose a long topic nobody would guess, and subscribe to it in the ntfy app. Anyone who knows the topic can read it.",
    fields: [["to", "Topic", "", true], ["place", "Server", "https://ntfy.sh", false], ["token", "Access token, if the server needs one", "", true]],
  },
}
const EMPTY: PhoneAccount = { token: "", to: "", place: "" }

/** Alerts on a phone. */
export function Phones({ backend, field }: { backend: Backend; field: string }) {
  const [phones, setPhones] = useState<PhoneView[]>([])
  const [typed, setTyped] = useState<Partial<Record<PhoneService, PhoneAccount>>>({})
  const [said, setSaid] = useState("")
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    let live = true
    const read = () => backend.phones().then((p) => live && setPhones(p), (e) => live && setSaid(String(e)))
    read()
    const every = setInterval(read, 5_000)
    return () => {
      live = false
      clearInterval(every)
    }
  }, [backend])
  const run = (work: Promise<PhoneView[]>, done = "") => {
    setBusy(true)
    setSaid("")
    return work.then((p) => {
      setPhones(p)
      setSaid(done)
      return true
    }, (e) => {
      setSaid(String(e))
      return false
    }).finally(() => setBusy(false))
  }
  return (
    <section aria-label="Phone" className="flex flex-col gap-2">
      <h3 className="font-medium">Phone</h3>
      {phones.map((p) => {
        const about = SERVICES[p.service]
        const account = typed[p.service]
        const set = (part: Partial<PhoneView>) => {
          const next = { ...p, ...part }
          void run(backend.setPhone(p.service, next.on, next.cluster, next.suite))
        }
        return (
          <div key={p.service} role="group" aria-label={about.name} className="rounded border border-line p-2">
            <div className="flex flex-wrap items-center gap-3">
              <label className="flex items-center gap-2"><input type="checkbox" role="switch" aria-checked={p.on} disabled={!p.saved || busy} checked={p.on} onChange={(e) => set({ on: e.target.checked })} />{about.name}</label>
              {p.saved && <>
                <label className="flex items-center gap-2 text-xs"><input type="checkbox" checked={p.cluster} disabled={busy} onChange={(e) => set({ cluster: e.target.checked })} />From the cluster</label>
                <label className="flex items-center gap-2 text-xs"><input type="checkbox" checked={p.suite} disabled={busy} onChange={(e) => set({ suite: e.target.checked })} />From suite apps</label>
                <Button size="sm" variant="ghost" disabled={busy} onClick={() => run(backend.testPhone(p.service), `${about.name} took the test message. Look at your phone.`)}>Send a test</Button>
                <Button size="sm" variant="ghost" disabled={busy} onClick={() => run(backend.forgetPhone(p.service), `${about.name} is forgotten`)}>Forget</Button>
              </>}
              {!account && <Button size="sm" variant="ghost" onClick={() => setTyped({ ...typed, [p.service]: EMPTY })}>{p.saved ? "Change account…" : "Add account…"}</Button>}
            </div>
            {account && (
              <form aria-label={`${about.name} account`} className="mt-2 flex flex-wrap items-end gap-2 text-xs text-muted" onSubmit={(e) => {
                e.preventDefault()
                void run(backend.setPhoneAccount(p.service, account), "Saved in this computer's password store").then((ok) => ok && setTyped(({ [p.service]: _, ...rest }) => rest))
              }}>
                {about.fields.map(([key, label, example, secret]) => (
                  <label key={key} className="flex flex-col gap-1">{label}
                    <input type={secret ? "password" : "text"} className={field} autoComplete="off" spellCheck={false} maxLength={200} placeholder={example} value={account[key]} onChange={(e) => setTyped({ ...typed, [p.service]: { ...account, [key]: e.target.value } })} />
                  </label>
                ))}
                <Button size="sm" type="submit" disabled={busy || !account.to.trim()}>Save</Button>
                <Button size="sm" type="button" variant="ghost" onClick={() => setTyped(({ [p.service]: _, ...rest }) => rest)}>Cancel</Button>
              </form>
            )}
            <p className="mt-1 text-xs text-muted">{about.about}</p>
            {(p.sent > 0 || p.waiting > 0) && <p className="text-xs text-muted">{p.sent} {p.sent === 1 ? "message" : "messages"} sent since the start{p.waiting > 0 && `, ${p.waiting} waiting`}</p>}
            {p.problem && <p role="alert" className="text-xs text-amber">{p.problem}</p>}
          </div>
        )
      })}
      {said && <p role="status" className="text-xs text-muted">{said}</p>}
      <p className="text-xs text-muted">The line of the alert is sent to the service: the station, its frequency and why. Alerts within a minute go as one message.</p>
    </section>
  )
}
