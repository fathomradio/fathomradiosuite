// Decorative 20 m scale. All marks are static and independent of radio hardware.
const ticks = Array.from({length: 161}, (_, i) => i)

export function Dial() {
  return <div className="dial" aria-hidden="true">
    <div className="scale">
      {ticks.map(i => <span key={i} className={i % 10 === 0 ? 'major' : i % 5 === 0 ? 'half' : ''}>
        {i % 10 === 0 && <span>{(14 + i / 1000).toFixed(3)}</span>}
      </span>)}
      <div className="needle" />
    </div>
  </div>
}
