/**
 * Undo and redo for a document kept as JSON: a snapshot is taken after each
 * pause in editing (so typing a word is one step, not one per letter).
 */
export class History {
  private snapshots: string[] = []
  private pending: number | undefined
  /** Which snapshot the document is at. */
  at = $state(0)
  length = $state(0)

  canUndo = $derived(this.at > 0)
  canRedo = $derived(this.at < this.length - 1)

  /** Starts over from `json`, with nothing to undo. */
  reset(json: string) {
    this.snapshots = [json]
    this.at = 0
    this.length = 1
  }

  /** The document changed: keep it once editing pauses for a moment. */
  changed(json: string) {
    clearTimeout(this.pending)
    if (json === this.snapshots[this.at]) return
    this.pending = window.setTimeout(() => this.keep(json), 300)
  }

  /** The snapshot to go back to, or null. */
  undo(current: string): string | null {
    this.flush(current)
    return this.at > 0 ? this.snapshots[--this.at] : null
  }

  /** The snapshot to go forward to, or null. */
  redo(current: string): string | null {
    this.flush(current)
    return this.at < this.snapshots.length - 1 ? this.snapshots[++this.at] : null
  }

  /** Keeps a change that is still waiting for its pause. */
  private flush(current: string) {
    if (this.pending === undefined) return
    clearTimeout(this.pending)
    this.keep(current)
  }

  private keep(json: string) {
    this.pending = undefined
    if (json === this.snapshots[this.at]) return
    this.snapshots = this.snapshots.slice(0, this.at + 1)
    this.snapshots.push(json)
    if (this.snapshots.length > 300) this.snapshots.shift()
    this.at = this.snapshots.length - 1
    this.length = this.snapshots.length
  }
}
