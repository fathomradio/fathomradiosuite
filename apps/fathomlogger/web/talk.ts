// Talking while a key or a pedal is held. The voice sender keys the radio, and
// lets go one second after this was last told, so a page that hangs does not
// leave the operator on the air.

/** The key that is held to talk. Most pedals can be set to type one. */
export const TALK_KEY = "fathomlogger.talk.key"
/** How often a held key is told again. */
export const TALK_AGAIN_MS = 250

/** Why a key cannot be the talk key, or null when it can. F1 to F8 send messages. */
export function talkKeyProblem(e: { code: string; key: string }): string | null {
  if (!e.code) return "That key has no name the window can go by"
  if (e.key.length === 1) return "That key types a character. Set the pedal to another one, such as F13"
  if (/^F[1-8]$/.test(e.code)) return "F1 to F8 send your messages"
  if (/^(Enter|NumpadEnter|Escape|Tab|Backspace|Delete|Arrow.*|Home|End|Page.*|Shift.*|Alt.*|Control.*|Meta.*)$/.test(e.code)) return "That key has another use here"
  return null
}

/**
 * Tells the sender that the key is held, again and again, and then that it was
 * let go. One call waits for the one before, so letting go is always the last
 * thing the sender hears.
 */
export function talker(send: (talk: boolean) => Promise<unknown>, fail: (why: unknown) => void) {
  let held = false
  let busy = false
  let wake = () => {}
  const run = async () => {
    busy = true
    do {
      try {
        while (held) {
          await send(true)
          if (held) await new Promise<void>((done) => {
            const timer = setTimeout(done, TALK_AGAIN_MS)
            wake = () => {
              clearTimeout(timer)
              done()
            }
          })
        }
      } catch (why) {
        // The operator presses again. It does not resume by itself.
        held = false
        fail(why)
      }
      await send(false).catch(fail)
    } while (held)
    busy = false
  }
  return {
    hold() {
      if (held) return
      held = true
      if (!busy) void run()
    },
    release() {
      held = false
      wake()
    },
  }
}
