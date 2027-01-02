import { keyingRows, kinds, ROW_S, styleText } from "../keying"
import type { Keying } from "../types"

/** The key-downs of the last seconds, and how even they are. */
export function KeyingView({ keying }: { keying: Keying }) {
  return (
    <section aria-label="Keying" className="flex flex-col gap-2 rounded-md border border-line bg-panel p-3">
      <div className="flex flex-col gap-1" aria-hidden>
        {keyingRows(keying.marks).map((bars, row) => (
          <svg key={row} viewBox={`0 0 ${ROW_S} 1`} preserveAspectRatio="none" className="h-4 w-full bg-abyss">
            {bars.map(([at, length]) => <rect key={at} x={at} y={0.15} width={length} height={0.7} className="fill-amber" />)}
          </svg>
        ))}
      </div>
      <p className="text-sm">{styleText(keying)}</p>
      <table className="text-left text-xs">
        <thead className="text-muted"><tr><th className="pr-4">Length in dits</th><th className="pr-4">By the book</th><th className="pr-4">Average</th><th className="pr-4">Spread</th><th>Count</th></tr></thead>
        <tbody className="font-mono">
          {kinds(keying).map(({ name, book, heard }) => (
            <tr key={name}><th className="pr-4 font-sans font-normal">{name}</th><td className="pr-4">{book}</td><td className="pr-4">{heard.mean.toFixed(2)}</td><td className="pr-4">{heard.spread.toFixed(2)}</td><td>{heard.count}</td></tr>
          ))}
        </tbody>
      </table>
      <p className="text-xs text-muted">One dit is {Math.round(keying.ditS * 1000)} ms. The bars are the last seconds of this audio, {ROW_S} seconds in a row. Soft edges make every mark look a little short, and noise and fading widen the spread. The way of sending is a guess from these numbers. Two stations on one frequency spoil it.</p>
    </section>
  )
}
