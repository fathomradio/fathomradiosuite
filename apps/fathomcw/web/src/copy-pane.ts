import type { Channel } from "./types"

export const COPY_CAP = 4000

export type CopyEntry = {
  id: number
  text: string
  locked: boolean
  frequencyHz: number
  wpm: number
  snrDb: number
}

export function capText(text: string) {
  return text.length <= COPY_CAP ? text : text.slice(text.length - COPY_CAP)
}

/** Follow new copy unless the pane is paused or that channel is locked. */
export function followChannels(previous: CopyEntry[], channels: Channel[], paused: boolean): CopyEntry[] {
  if (paused) return previous
  return channels.map((channel) => {
    const prior = previous.find((entry) => entry.id === channel.id)
    if (prior?.locked) {
      return { ...prior, frequencyHz: channel.frequencyHz, wpm: channel.wpm, snrDb: channel.snrDb }
    }
    return {
      id: channel.id,
      text: capText(channel.text),
      locked: false,
      frequencyHz: channel.frequencyHz,
      wpm: channel.wpm,
      snrDb: channel.snrDb,
    }
  })
}

export function clearCopy(previous: CopyEntry[]): CopyEntry[] {
  return previous.map((entry) => ({ ...entry, text: "" }))
}

export function toggleLock(previous: CopyEntry[], id: number): CopyEntry[] {
  return previous.map((entry) => (entry.id === id ? { ...entry, locked: !entry.locked } : entry))
}
