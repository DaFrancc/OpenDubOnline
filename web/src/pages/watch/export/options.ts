/**
 * The download's options (see `ExportOptions` in the protocol): their
 * defaults, and keeping the person's choices in this browser. The look of the
 * extras is kept for every clip; the title and names only for the clip they
 * were typed for.
 */
import type { ExportOptions } from '../../../protocol/ExportOptions'

/** A character in the dub, as the names section shows it. */
export type Role = { id: string; name: string; color: string; players: string }

const LOOK_KEY = 'opendub.export'
const namesKey = (clipId: string) => `opendub.export.names.${clipId}`

export const defaults: ExportOptions = {
  title: '',
  cast: {},
  subtitles: false,
  captions: { names: 'character', colour_names: true, look: 'box', size: 1, position: 'bottom', motion: 'rise', only_dubbed: false },
  intro: false,
  intro_tagline: '',
  intro_background: 'clip',
  intro_seconds: 5,
  intro_transition: 'separate',
  intro_crossfade: 1,
  intro_site_credit: true,
  credits: false,
  credits_above: '',
  credits_below: '',
  credits_speed: 1,
  credits_site_credit: true,
}

function read(key: string): Record<string, any> {
  try {
    return JSON.parse(localStorage.getItem(key) ?? '{}') ?? {}
  } catch {
    return {}
  }
}

/** The options last used, over the defaults. */
export function load(clipId: string): ExportOptions {
  const look = read(LOOK_KEY)
  const names = read(namesKey(clipId))
  return {
    ...defaults,
    ...look,
    captions: { ...defaults.captions, ...(look.captions ?? {}) },
    title: typeof names.title === 'string' ? names.title : '',
    cast: names.cast && typeof names.cast === 'object' ? names.cast : {},
  }
}

/** Keeps `options` for next time. */
export function store(clipId: string, options: ExportOptions) {
  const { title, cast, ...look } = options
  localStorage.setItem(LOOK_KEY, JSON.stringify(look))
  localStorage.setItem(namesKey(clipId), JSON.stringify({ title, cast }))
}

/** Whether any name or the title differs from the dub's own. */
export function renamed(options: ExportOptions): boolean {
  return options.title.trim() !== '' || Object.values(options.cast).some((c) => c.name.trim() || c.players.trim())
}
