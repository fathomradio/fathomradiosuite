import { useEffect, useState } from 'react'
import { software, releases, releaseURL } from './software'
import { Dial } from './Dial'

function Clock() {
  const [time, setTime] = useState('')
  useEffect(() => {
    const update = () => setTime(new Date().toISOString().slice(11, 19))
    update()
    const timer = window.setInterval(update, 1000)
    return () => window.clearInterval(timer)
  }, [])
  return <span className="clock" aria-live="off" aria-hidden={!time}>
    <svg viewBox="0 0 24 24" width="17" height="17" aria-hidden="true"><circle cx="12" cy="12" r="9.5"/><ellipse cx="12" cy="12" rx="4.2" ry="9.5"/><path d="M3 12h18"/></svg>
    {time || "00:00:00"} UTC
  </span>
}

function Brand() {
  return <a href="#top" className="brand" aria-label="Fathom Radio home">
    <img src="/brand/radio.svg" alt="Fathom Radio" width="194" height="32" />
  </a>
}

function Arrow({up = false}: {up?: boolean}) {
  return <svg width="18" height="18" viewBox="0 0 20 20" aria-hidden="true">
    <path d={up ? 'M10 17V3m-6 6 6-6 6 6' : 'M10 3v14m-6-6 6 6 6-6'}/>
  </svg>
}

function ReleaseList() {
  if (!releases.length) return <p>There are no public downloads yet. Each release will include version details, release notes, and a GitHub download link.</p>
  return <ul>{releases.map(release => <li key={release.id}>
    <a href={releaseURL(release)}>{software.find(app => app.id === release.id)?.name} {release.version} — GitHub release ↗</a>
  </li>)}</ul>
}

export function App() {
  return <>
    <a className="skip" href="#main">Skip to content</a>
    <header id="top">
      <div className="wrap bar">
        <Brand />
        <nav aria-label="Main">
          <a href="#software">Software</a>
          <a href="#about">About</a>
          <a href="#releases">Releases</a>
        </nav>
        <Clock />
      </div>
    </header>
    <main id="main" tabIndex={-1}>
      <section className="hero" aria-labelledby="hero-title">
        <div className="wrap intro">
          <div className="status"><span />In development</div>
          <h1 id="hero-title">Fathom Radio</h1>
          <p>A suite of amateur radio software for decoding signals, logging contacts, and exploring the spectrum.</p>
          <div className="actions">
            <a href="#software" className="primary">Explore the suite <Arrow /></a>
            <a href="#releases" className="secondary">Release status</a>
          </div>
        </div>
        <Dial />
      </section>
      <section id="software" className="wrap software" aria-labelledby="software-title">
        <h2 id="software-title">The software suite</h2>
        <div className="cards">
          {software.map(app =>
            <details key={app.id} name="suite">
              <summary>
                <img src={'/brand/apps/' + app.id + '.svg'} alt="" width="36" height="36" loading="lazy" />
                <h3>{app.name}</h3>
                <span className="toggle" aria-hidden="true" />
                <span className="summary">{app.summary}</span>
              </summary>
              <p>{app.detail}</p>
            </details>
          )}
        </div>
      </section>
      <div className="wrap lower">
        <section id="about">
          <h2>About Fathom Radio</h2>
          <p>Fathom Radio builds tools for amateur radio operators at home and in the field. Use a single app for one task or combine apps to share station settings.</p>
        </section>
        <section id="releases">
          <h2>Releases</h2>
          <ReleaseList />
        </section>
      </div>
    </main>
    <footer><div className="wrap bar"><Brand /><a href="/licenses.txt">Licenses</a><a href="#top">Back to top <Arrow up /></a></div></footer>
  </>
}
