import { createRoot, hydrateRoot } from 'react-dom/client'
import '@fontsource/ibm-plex-sans/latin-400.css'
import '@fontsource/ibm-plex-sans/latin-500.css'
import '@fontsource/ibm-plex-sans/latin-600.css'
import '@fontsource/ibm-plex-sans/latin-700.css'
import '@fontsource/ibm-plex-mono/latin-500.css'
import './site.css'
import { App } from './App'

const container = document.getElementById('root')!
if (container.firstElementChild) hydrateRoot(container, <App />)
else createRoot(container).render(<App />)
