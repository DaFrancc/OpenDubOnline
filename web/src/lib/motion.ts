// Motion that respects the device's "reduce motion" setting.

import { cubicOut } from 'svelte/easing'

const query = typeof matchMedia === 'function' ? matchMedia('(prefers-reduced-motion: reduce)') : null

/** A duration in milliseconds, or none when the person asked for less motion. */
export function ms(duration: number): number {
  return query?.matches ? 0 : duration
}

/** Settings for an element rising into place. */
export function rise(y = 12, duration = 280, delay = 0) {
  return { y, duration: ms(duration), delay: ms(delay), easing: cubicOut, opacity: 0 }
}
