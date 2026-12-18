/**
 * The editor's keyboard shortcuts, laid out like a video editor's (J K L,
 * I O, Ctrl B), and the list of them the shortcuts panel shows. Keep the two
 * in step when adding a key.
 */

import { FRAME, type EditorSession } from './session.svelte'

/** Shortcut groups for the help panel: [group, [[keys, what they do]]]. */
export const SHORTCUTS: [string, [string, string][]][] = [
  [
    'Playback',
    [
      ['Space', 'Play / pause'],
      ['J K L', 'Back 2 s / stop / play (again: faster)'],
      ['← →', 'One frame (Shift: 1 s)'],
      ['↑ ↓', 'Previous / next line'],
      ['Home End', 'Start / end of the clip'],
      ['P', 'Play the selected line'],
    ],
  ],
  [
    'Lines',
    [
      ['A', 'Add a line at the playhead'],
      ['S  Ctrl B', 'Split the line at the playhead'],
      ['M', 'Merge with the next line'],
      ['[ ]', 'Set start / end to the playhead'],
      ['1–9', 'Give the line to character 1–9'],
      ['Delete', 'Delete the line'],
    ],
  ],
  [
    'Clip',
    [
      ['C', 'Mark a scene cut'],
      ['I O', 'Mark in / out'],
      ['X', 'Clear in / out'],
      ['+ − \\', 'Zoom in / out / fit'],
      ['T', 'Bigger or smaller timeline'],
      ['Ctrl Z  Ctrl Y', 'Undo / redo'],
      ['Ctrl S', 'Save'],
    ],
  ],
]

/** Does what a key press asks, if it is a shortcut. Typing in a box is left alone. */
export function onKey(e: KeyboardEvent, s: EditorSession) {
  const ctrl = e.ctrlKey || e.metaKey
  const key = e.key.toLowerCase()
  if (ctrl && key === 's') {
    e.preventDefault()
    s.save()
    return
  }
  if ((e.target as HTMLElement).closest('input, textarea, select')) return
  if (ctrl) {
    if (key === 'z') {
      e.preventDefault()
      if (e.shiftKey) s.redo()
      else s.undo()
    } else if (key === 'y') {
      e.preventDefault()
      s.redo()
    } else if (key === 'b' || key === 'k') {
      // Blade, as in Resolve and Premiere.
      e.preventDefault()
      s.splitAtPlayhead()
    }
    return
  }
  if (e.altKey) return
  if (plainKey(key, e.shiftKey, s)) e.preventDefault()
}

/** A key without Ctrl or Alt. Returns whether it was a shortcut. */
function plainKey(key: string, shift: boolean, s: EditorSession): boolean {
  const line = s.selectedLine
  switch (key) {
    case ' ':
      s.togglePlay()
      return true
    case 'l':
      s.shuttle()
      return true
    case 'k':
      s.pause()
      return true
    case 'j':
      s.seek(s.now - 2)
      return true
    case 'arrowleft':
      s.seek(s.now - (shift ? 1 : FRAME))
      return true
    case 'arrowright':
      s.seek(s.now + (shift ? 1 : FRAME))
      return true
    case 'arrowup':
      s.nextLine(-1)
      return true
    case 'arrowdown':
      s.nextLine(1)
      return true
    case 'home':
      s.seek(0)
      return true
    case 'end':
      s.seek(s.duration)
      return true
    case 'a':
      s.addLine()
      return true
    case 's':
      s.splitAtPlayhead()
      return true
    case 'm':
      if (line) s.mergeWithNext(line)
      return true
    case 'c':
      s.addCut()
      return true
    case 'i':
      s.markIn()
      return true
    case 'o':
      s.markOut()
      return true
    case 'x':
      s.clearRange()
      return true
    case 'p':
      if (line) s.playLine(line)
      return true
    case '[':
      s.setEdge('start')
      return true
    case ']':
      s.setEdge('end')
      return true
    case 'delete':
    case 'backspace':
      if (line) s.removeLine(line.id)
      return true
    case '+':
    case '=':
      s.timeline?.zoomBy(1.5)
      return true
    case '-':
      s.timeline?.zoomBy(1 / 1.5)
      return true
    case '\\':
      s.timeline?.zoomFit()
      return true
    case '?':
      s.showKeys = !s.showKeys
      return true
    case 't':
      s.big = !s.big
      return true
    case 'escape':
      s.selected = null
      s.words = null
      s.showKeys = false
      return true
  }
  if (/^[1-9]$/.test(key) && line) {
    s.giveTo(Number(key))
    return true
  }
  return false
}
