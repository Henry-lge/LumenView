import { createRoot } from 'react-dom/client'
import type { api } from './api'
import { App } from './App'
import { look } from './appearance'
import { live } from './live'

/** Shows the interface. The language of the page is set by now. */
export async function begin(got: Awaited<ReturnType<typeof api.state>> | 'session' | 'gone') {
  if (typeof got === 'string') live.link.set(got)
  else {
    look.load(got.settings.appearance)
    live.state.set(got.state)
    live.connect()
  }
  // A canvas does not draw again by itself once its font is there.
  await document.fonts.load('12px Inter').catch(() => {})
  createRoot(document.getElementById('root')!).render(<App />)
}
