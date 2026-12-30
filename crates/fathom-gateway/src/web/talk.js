// SPDX-License-Identifier: GPL-2.0-or-later
// Hands the microphone's sound to the page. It runs in the audio thread.

class Tap extends AudioWorkletProcessor {
  process([input]) {
    if (input[0]) this.port.postMessage(input[0].slice());
    return true;
  }
}
registerProcessor("tap", Tap);
