// Runs beside the page, where sound arrives without a pause, and hands on what the microphone hears in pieces of 32 ms.
registerProcessor(
  "pieces",
  class extends AudioWorkletProcessor {
    piece = new Float32Array(512);
    size = 0;
    process([[sound = []]]) {
      for (const x of sound) {
        this.piece[this.size++] = x;
        if (this.size < this.piece.length) continue;
        this.port.postMessage(this.piece);
        this.piece = new Float32Array(this.piece.length);
        this.size = 0;
      }
      return true;
    }
  },
);
