import { useEffect, useState } from "react"

/** UTC, the time on every spot and in every log. */
export function UtcClock({ seconds }: { seconds: boolean }) {
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    const timer = window.setInterval(() => setNow(new Date()), seconds ? 1000 : 5000)
    return () => window.clearInterval(timer)
  }, [seconds])
  const pad = (value: number) => String(value).padStart(2, "0")
  const text = `${pad(now.getUTCHours())}:${pad(now.getUTCMinutes())}${seconds ? `:${pad(now.getUTCSeconds())}` : ""}`
  return (
    <span className="font-mono text-sm text-ink" title={now.toUTCString()} aria-label="UTC time">
      {text}
      <span className="ml-1 text-[10px] text-muted">UTC</span>
    </span>
  )
}
