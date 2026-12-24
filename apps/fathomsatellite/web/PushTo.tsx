import { Button } from "@fathom/ui"
import { useState } from "react"
import { ago, type Ask, type Login, type Status } from "./remote.ts"

type How = "none" | "password" | "token"

/** Where announcements are also sent, such as a push service for a phone. */
export function PushTo({ push, offline, now, field, send }: {
  push: Status["push"]
  offline: boolean
  now: number
  field: string
  /** Returns why it was not done, or an empty string. */
  send: (what: Ask) => Promise<string>
}) {
  const [url, setUrl] = useState("")
  const [how, setHow] = useState<How>("none")
  const [user, setUser] = useState("")
  const [secret, setSecret] = useState("")
  const [said, setSaid] = useState("")
  const { site, sent } = push
  if (site) {
    return (
      <div className="border-t border-line py-1">
        <div className="flex items-center justify-between gap-2">
          <p className="min-w-0 break-words">Also sent to {site}{offline && ", not while you work offline"}</p>
          <Button size="sm" variant="ghost" onClick={() => void send({ do: "push", to: null }).then(setSaid)}>Stop sending</Button>
        </div>
        <p role="status" className="text-xs text-muted">{sent.good === null ? "Nothing has been sent yet." : `Last taken ${ago(now - sent.good)} ago.`}</p>
        {(said || sent.error) && <p role="alert" className="text-xs text-amber">{said || sent.error}</p>}
      </div>
    )
  }
  const set = async () => {
    const login: Login | null = how === "none" ? null : how === "token" ? { token: { token: secret } } : { password: { user, password: secret } }
    const wrong = await send({ do: "push", to: { url, login } })
    setSaid(wrong)
    if (wrong) return
    setUrl("")
    setUser("")
    setSecret("")
    setHow("none")
  }
  const input = (label: string, value: string, change: (v: string) => void, type = "text") => (
    <label className="flex flex-col gap-1 text-xs text-muted">{label}
      <input type={type} className={`${field} w-full`} value={value} spellCheck={false} autoComplete="off" onChange={e => change(e.target.value)} />
    </label>
  )
  return (
    <details className="border-t border-line py-1">
      <summary>Send to a phone</summary>
      <form className="flex flex-col gap-2 py-1" onSubmit={e => { e.preventDefault(); void set() }}>
        <p className="text-xs text-muted">Use a push service that takes plain text at an https address. The service sees the words of each announcement, with the satellite, the times and any partner's call.</p>
        {input("Address, https only", url, setUrl)}
        <label className="flex flex-col gap-1 text-xs text-muted">Service login
          <select className={field} value={how} onChange={e => { setHow(e.target.value as How); setSecret("") }}>
            <option value="none">Not needed</option><option value="password">Name and password</option><option value="token">Token</option>
          </select>
        </label>
        {how === "password" && input("Name at the service", user, setUser)}
        {how !== "none" && input(how === "token" ? "Service token" : "Service password", secret, setSecret, "password")}
        <div><Button size="sm" variant="outline" type="submit" disabled={!url.trim()}>Start sending</Button></div>
        {said && <p role="alert" className="text-xs text-amber">{said}</p>}
      </form>
    </details>
  )
}
