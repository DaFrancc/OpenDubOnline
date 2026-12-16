// The connection to the host program: the shared game state, who we are, and
// the host's clock.

import type { ClientMessage } from '../protocol/ClientMessage'
import type { GameState } from '../protocol/GameState'
import type { Manifest } from '../protocol/Manifest'
import type { ServerMessage } from '../protocol/ServerMessage'

function stored(key: string, make: () => string): string {
  let value = localStorage.getItem(key)
  if (!value) {
    value = make()
    localStorage.setItem(key, value)
  }
  return value
}

class Net {
  state = $state<GameState | null>(null)
  me = $state<string | null>(null)
  host = $state(false)
  status = $state<'idle' | 'connecting' | 'open' | 'closed'>('idle')
  error = $state<string | null>(null)
  /** The manifest of the chosen clip. */
  manifest = $state<Manifest | null>(null)

  /** This browser's secret, so a reload comes back as the same player. */
  readonly token = stored('opendub.token', () => crypto.randomUUID())
  name = $state(localStorage.getItem('opendub.name') ?? '')

  /** Host clock minus ours, in milliseconds. */
  private offset = 0
  private bestRoundTrip = Infinity
  private ws: WebSocket | null = null
  private pinger: number | undefined
  private retry = 500
  private errorTimer: number | undefined
  private manifestKey = ''

  join(name: string) {
    this.name = name.trim()
    localStorage.setItem('opendub.name', this.name)
    this.connect()
  }

  private connect() {
    this.status = 'connecting'
    const ws = new WebSocket(`wss://${location.host}/ws`)
    this.ws = ws
    ws.onopen = () => {
      this.status = 'open'
      this.retry = 500
      this.bestRoundTrip = Infinity
      this.send({ type: 'join', token: this.token, name: this.name })
      // Clock sync: a burst of pings now, then one every few seconds.
      for (let i = 0; i < 5; i++) setTimeout(() => this.ping(), i * 150)
      clearInterval(this.pinger)
      this.pinger = window.setInterval(() => this.ping(), 4000)
    }
    ws.onmessage = (event) => this.receive(JSON.parse(event.data) as ServerMessage)
    ws.onclose = () => {
      clearInterval(this.pinger)
      if (this.ws !== ws) return
      this.status = 'closed'
      setTimeout(() => this.connect(), this.retry)
      this.retry = Math.min(this.retry * 2, 8000)
    }
  }

  private receive(message: ServerMessage) {
    switch (message.type) {
      case 'welcome':
        this.me = message.player
        this.host = message.host
        break
      case 'state':
        this.state = message.state
        this.loadManifest()
        break
      case 'pong': {
        const now = performance.timeOrigin + performance.now()
        const roundTrip = now - message.client
        // Keep the estimate from the quickest round trip: it has the least
        // room for error. Let it age a little so a changed network is noticed.
        this.bestRoundTrip += 5
        if (roundTrip <= this.bestRoundTrip) {
          this.bestRoundTrip = roundTrip
          this.offset = message.server - (message.client + roundTrip / 2)
        }
        break
      }
      case 'error':
        this.showError(message.message)
        break
    }
  }

  showError(text: string) {
    this.error = text
    clearTimeout(this.errorTimer)
    this.errorTimer = window.setTimeout(() => (this.error = null), 6000)
  }

  private ping() {
    this.send({ type: 'ping', client: performance.timeOrigin + performance.now() })
  }

  send(message: ClientMessage) {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(message))
  }

  /** The host's clock now, in milliseconds since 1970. */
  serverNow(): number {
    return performance.timeOrigin + performance.now() + this.offset
  }

  /** The chosen clip's summary. */
  get clip() {
    const s = this.state
    return s?.clip ? (s.clips.find((c) => c.id === s.clip) ?? null) : null
  }

  private async loadManifest() {
    const clip = this.clip
    const key = clip ? `${clip.id}:${clip.revision}` : ''
    if (key === this.manifestKey) return
    this.manifestKey = key
    if (!clip) {
      this.manifest = null
      return
    }
    const manifest = await fetchManifest(clip.id, clip.revision)
    if (this.manifestKey === key) this.manifest = manifest
  }
}

export async function fetchManifest(id: string, revision: number): Promise<Manifest> {
  const response = await fetch(`/clips/${id}/manifest.json?r=${revision}`, { cache: 'no-store' })
  return response.json()
}

export const net = new Net()

/** URL of a file in a clip's folder, changing with the clip's revision. */
export function clipFile(id: string, file: string, revision = 0): string {
  return `/clips/${id}/${file}?r=${revision}`
}

export function me() {
  return net.state?.players.find((p) => p.id === net.me) ?? null
}

export function playerName(id: string | undefined | null): string {
  return net.state?.players.find((p) => p.id === id)?.name ?? 'Nobody'
}
