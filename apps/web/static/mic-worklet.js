/**
 * Microphone capture worklet.
 *
 * Collects the input into fixed 20 ms blocks and posts them to the main thread
 * as `Int16Array`. Everything runs at 16 kHz because the AudioContext is
 * created at 16 kHz, so the browser does the rate conversion once, natively,
 * instead of us doing it in JavaScript on every sample.
 */
class MicCapture extends AudioWorkletProcessor {
	constructor(options) {
		super();
		const frameSize = options?.processorOptions?.frameSize ?? 320;
		this.frame = new Float32Array(frameSize);
		this.position = 0;
		this.muted = false;
		this.port.onmessage = (event) => {
			if (event.data === 'mute') this.muted = true;
			if (event.data === 'unmute') this.muted = false;
		};
	}

	process(inputs) {
		const input = inputs[0];
		if (!input || input.length === 0) return true;
		const channel = input[0];
		if (!channel) return true;

		for (let i = 0; i < channel.length; i += 1) {
			// While not transmitting we still drain the buffer, so the first
			// syllable after key-down is not stale audio from ten seconds ago.
			this.frame[this.position] = this.muted ? 0 : channel[i];
			this.position += 1;
			if (this.position === this.frame.length) {
				const out = new Int16Array(this.frame.length);
				for (let k = 0; k < out.length; k += 1) {
					const clamped = Math.max(-1, Math.min(1, this.frame[k]));
					out[k] = Math.round(clamped * 32767);
				}
				this.port.postMessage(out, [out.buffer]);
				this.position = 0;
			}
		}
		return true;
	}
}

registerProcessor('mic-capture', MicCapture);
