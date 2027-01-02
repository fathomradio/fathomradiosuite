import { useEffect, useRef, useState } from "react"

import type { Order, Sending, Turn } from "./api.ts"
import { Sequence, type Move, type Say } from "./sequence.ts"

type Written = { to: string; text: string }

/** What the window gives it, as it is now. */
type Window = {
  mode: string
  /** What this computer's clock lacks. */
  clockMs: number
  /** Why nothing can be carried through now, or null. */
  whyNot: string | null
  /** The operator's own call. */
  me: () => Promise<string>
  orderOf: (say: Say) => Order | null
  send: (order: Order) => Promise<void>
  stopSending: () => Promise<void>
  /** The usual answer, or a CQ. */
  write: (heard: { text: string; snrDb: number } | null) => Promise<Written>
  /** This is what goes out now. */
  onText: (say: Say) => void
  /** The contact is complete. */
  onDone: (call: string) => void
  onSaid: (text: string) => void
  onProblem: (why: string) => void
}

/** One press for a whole contact, and a repeated CQ. `web/sequence.ts` has the rules, and this does what they say. */
export function useCarry(now: Window) {
  const at = useRef(now)
  at.current = now
  const [on, setOn] = useState(false)
  const [repeat, setRepeat] = useState(false)
  const [words, setWords] = useState("")
  const run = useRef<Sequence | null>(null)
  /** A CQ goes on after this contact. */
  const calling = useRef(false)
  const turn = useRef<Turn>("next")
  /** What goes out at this computer. */
  const busy = useRef<"no" | "waiting" | "keyed">("no")
  /** Pressed while something else was on its way. */
  const next = useRef<{ say: Say; answersUs: boolean } | null>(null)

  const show = (say = run.current?.words() ?? "") => setWords(say)
  const stop = () => {
    const sending = run.current?.on && busy.current !== "no" && run.current.sending
    run.current?.stop()
    run.current = null
    calling.current = false
    next.current = null
    show("")
    if (sending) void at.current.stopSending().catch(() => {})
  }
  const callOn = () => {
    const same = run.current
    if (!calling.current || !same) return stop()
    at.current.write(null).then(
      ({ text }) => run.current === same && !same.on && calling.current && act(same.again({ to: "", text, turn: turn.current })),
      (e) => {
        stop()
        at.current.onProblem(String(e))
      },
    )
  }
  const act = (move: Move | null): void => {
    if (!move) return
    if (move.kind === "say") {
      const why = at.current.whyNot
      const order = why ? null : at.current.orderOf(move.say)
      if (!order) {
        stop()
        return at.current.onProblem(why ?? "You cannot transmit now")
      }
      turn.current = move.say.turn
      at.current.onText(move.say)
      show()
      busy.current = "waiting"
      at.current.send(order).catch((e) => {
        busy.current = "no"
        stop()
        at.current.onProblem(String(e))
      })
      return
    }
    if (move.kind === "answer") {
      const same = run.current
      turn.current = move.turn
      at.current.write(move).then(
        ({ to, text }) => run.current === same && same?.on && act(same.say({ to, text, turn: move.turn })),
        (e) => {
          stop()
          at.current.onProblem(String(e))
        },
      )
      return
    }
    if (move.kind === "pick") return show(`${move.calls.join(", ")} ${move.calls.length > 1 ? "answer" : "answers"} your CQ. Click a message to work that station`)
    if (move.kind === "done") {
      at.current.onSaid(`The contact with ${move.call} is complete`)
      at.current.onDone(move.call)
      return callOn()
    }
    if (move.why) at.current.onSaid(`${move.why}${calling.current && move.goOn ? "" : ". Nothing more is sent"}`)
    if (move.goOn) callOn()
    else stop()
  }
  /** The operator pressed. `answersUs`: the station answered our CQ, which goes on afterwards. */
  const begin = async (say: Say, answersUs = false): Promise<void> => {
    if (at.current.whyNot) return at.current.onProblem(at.current.whyNot)
    if (busy.current !== "no") {
      next.current = { say, answersUs }
      // What is on the air goes to its end. What waits makes room.
      if (busy.current === "waiting") await at.current.stopSending().catch(() => {})
      return
    }
    const me = await at.current.me()
    if (!me.trim()) return at.current.onProblem("Your callsign is not set. Enter it in Settings, under Station")
    calling.current = !say.to || (answersUs && calling.current)
    run.current = new Sequence(at.current.mode, me)
    act(run.current.press(say))
  }
  const news = (what: Sending) => {
    if (what.type === "waiting") {
      busy.current = "waiting"
      run.current?.waiting(what.starts_ms, at.current.clockMs)
      return
    }
    if (what.type === "started") {
      busy.current = "keyed"
      return
    }
    busy.current = "no"
    const move = run.current?.sent(what.outcome === "sent", Date.now()) ?? null
    const pressed = next.current
    next.current = null
    if (pressed) return void begin(pressed.say, pressed.answersUs)
    act(move)
    if (run.current?.on) turn.current = run.current.turn ?? turn.current
  }
  const period = (mode: string, startMs: number, messages: { text: string; snr_db: number }[], early: boolean) => {
    if (run.current?.on && mode === at.current.mode) act(run.current.period(startMs, messages, early, Date.now()))
  }
  useEffect(() => {
    if (!words) return
    const timer = setInterval(() => act(run.current?.tick(Date.now()) ?? null), 1000)
    const escape = (e: KeyboardEvent) => e.key === "Escape" && stop()
    window.addEventListener("keydown", escape)
    return () => {
      clearInterval(timer)
      window.removeEventListener("keydown", escape)
    }
  }, [words !== ""])
  return {
    on, repeat, words, begin, stop, news, period,
    /** Both are off at each start of the app. */
    setOn: (on: boolean) => {
      if (!on) stop()
      setOn(on)
      if (!on) setRepeat(false)
    },
    setRepeat: (repeat: boolean) => {
      if (!repeat) {
        calling.current = false
        if (run.current?.on && !run.current.with) stop()
      }
      setRepeat(repeat)
    },
  }
}
