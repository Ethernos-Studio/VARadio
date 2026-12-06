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
		// Accumulated across process() calls: a 320-sample frame spans two or
		// three 128-sample render quanta, and a peak measured within one of them
		// is not the frame's peak.
		this.peak = 0;
		this.position = 0;
		this.muted = false;
		this.targetRate = options?.processorOptions?.targetRate ?? 16000;

		// The protocol speaks 16 kHz. Browsers are asked to open the context at
		// that rate, but a context that refuses would otherwise send 48 kHz
		// audio labelled as 16 kHz — which plays back three times too slow and
		// an octave low. Decimate instead of lying.
		this.ratio = sampleRate / this.targetRate;
		this.decimPos = 0;
		this.lowpass = { z1: 0, z2: 0 };
		// A one-pole low-pass at a third of the output rate tames aliasing
		// before decimation. Only engaged when decimation is actually needed.
		this.lpCoeff = this.ratio > 1.01 ? 1 - Math.exp((-2 * Math.PI * (this.targetRate / 2.5)) / sampleRate) : 0;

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
			// The meter reads the real input even while muted, so "is the
			// microphone delivering anything at all" can be answered without
			// transmitting — and without trusting getUserMedia, which succeeds
			// just as happily on a device that is delivering silence.
			const raw = channel[i];
			const rawAbs = raw < 0 ? -raw : raw;
			if (rawAbs > this.peak) this.peak = rawAbs;

			// While not transmitting we still drain the buffer, so the first
			// syllable after key-down is not stale audio from ten seconds ago.
			let value = this.muted ? 0 : raw;

			if (this.ratio > 1.01) {
				this.lowpass.z1 += this.lpCoeff * (value - this.lowpass.z1);
				value = this.lowpass.z1;
				this.decimPos += 1;
				if (this.decimPos < this.ratio) continue;
				this.decimPos -= this.ratio;
			}

			this.frame[this.position] = value;
			this.position += 1;
			if (this.position === this.frame.length) {
				const out = new Int16Array(this.frame.length);
				for (let k = 0; k < out.length; k += 1) {
					const clamped = Math.max(-1, Math.min(1, this.frame[k]));
					out[k] = Math.round(clamped * 32767);
				}
				this.port.postMessage({ samples: out, peak: this.peak }, [out.buffer]);
				this.position = 0;
				this.peak = 0;
			}
		}
		return true;
	}
}

registerProcessor('mic-capture', MicCapture);
