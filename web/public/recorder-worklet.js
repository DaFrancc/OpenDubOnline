// Records the microphone sample by sample, with the audio clock's frame
// number of each batch, so a take can be placed exactly against the clip.
class Recorder extends AudioWorkletProcessor {
  constructor() {
    super()
    this.recording = false
    this.batch = new Float32Array(2048)
    this.filled = 0
    this.batchFrame = 0
    this.port.onmessage = (event) => {
      if (event.data === 'start') {
        this.recording = true
        this.filled = 0
      } else if (event.data === 'stop') {
        this.flush()
        this.recording = false
        this.port.postMessage({ done: true })
      }
    }
  }

  flush() {
    if (this.filled > 0) {
      this.port.postMessage({ frame: this.batchFrame, samples: this.batch.slice(0, this.filled) })
      this.filled = 0
    }
  }

  process(inputs) {
    const input = inputs[0] && inputs[0][0]
    if (!this.recording || !input) return true
    if (this.filled === 0) this.batchFrame = currentFrame
    if (this.filled + input.length > this.batch.length) {
      this.flush()
      this.batchFrame = currentFrame
    }
    this.batch.set(input, this.filled)
    this.filled += input.length
    return true
  }
}

registerProcessor('recorder', Recorder)
