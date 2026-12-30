import type { Notice } from './store'

let audio: AudioContext | null = null

function allowSound() {
  audio ??= new AudioContext()
  void audio.resume()
}

/** Alerts can be on from last time, but browsers allow sound only after a click or key. */
export function soundFromFirstUse() {
  const stop = new AbortController()
  const start = () => {
    stop.abort()
    allowSound()
  }
  for (const event of ['pointerdown', 'keydown']) addEventListener(event, start, { signal: stop.signal })
}

/** Asks for what alerts need. */
export function allowAlerts() {
  allowSound()
  if ('Notification' in window && Notification.permission === 'default') void Notification.requestPermission()
}

/** What comes at the same time makes one sound. */
let rang = 0

export function ring(notice: Notice, { sound, show }: { sound: boolean; show: boolean } = { sound: true, show: true }) {
  if (sound && Date.now() - rang > 500 && audio?.state === 'running') {
    const [tone, gain, at] = [audio.createOscillator(), audio.createGain(), audio.currentTime]
    tone.frequency.setValueAtTime(880, at)
    tone.frequency.setValueAtTime(1175, at + 0.12)
    gain.gain.setValueAtTime(0.12, at)
    gain.gain.exponentialRampToValueAtTime(0.001, at + 0.45)
    tone.connect(gain).connect(audio.destination)
    rang = Date.now()
    tone.start(at)
    tone.stop(at + 0.45)
  }
  if (show && document.hidden && 'Notification' in window && Notification.permission === 'granted') {
    new Notification([notice.symbol, notice.from].filter(Boolean).join(': '), { body: notice.text })
  }
}
