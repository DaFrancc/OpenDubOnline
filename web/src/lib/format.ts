/** Seconds as m:ss.s */
export function clock(seconds: number, decimals = 1): string {
  const s = Math.max(0, seconds)
  const m = Math.floor(s / 60)
  const rest = (s - m * 60).toFixed(decimals).padStart(decimals ? 3 + decimals : 2, '0')
  return `${m}:${rest}`
}

export function newId(): string {
  return crypto.randomUUID().replaceAll('-', '').slice(0, 10)
}

/** A colour's initial letter on a disc, for characters with no still. */
export function initials(name: string): string {
  return name.trim().charAt(0).toUpperCase() || '?'
}

const palette = ['#e0569b', '#3f8fe0', '#4fd18b', '#ffb547', '#a77bff', '#ff7a45', '#38c9d6', '#d6d23c']

export function nextColor(used: string[]): string {
  return palette.find((c) => !used.includes(c)) ?? palette[used.length % palette.length]
}

/** A friendly word for a take's timing match, out of 100. */
export function scoreLabel(score: number): { text: string; tone: 'good' | 'warn' | 'bad' } {
  if (score >= 85) return { text: 'Spot on!', tone: 'good' }
  if (score >= 70) return { text: 'Great timing', tone: 'good' }
  if (score >= 50) return { text: 'Close', tone: 'warn' }
  return { text: 'Off the beat', tone: 'bad' }
}
