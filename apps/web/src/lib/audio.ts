/**
 * Browser audio for the radio: microphone capture at 16 kHz and a jitter-
 * buffered playback queue.
 *
 * One `AudioContext` at 16 kHz serves both directions, so nothing is resampled
 * in JavaScript: the server's PCM16 frames go straight into `AudioBuffer`s at
 * the same rate the context runs at.
 */

const SAMPLE_RATE = 16_000;

/** How far ahead of the clock playback is scheduled. */
const TARGET_LEAD_S = 0.08;

/** If the queue drifts further behind than this, snap forward instead. */
const MAX_LEAD_S = 0.25;

export class RadioAudio {
	private context: AudioContext | null = null;
	private micNode: AudioWorkletNode | null = null;
	private micStream: MediaStream | null = null;
	private gain: GainNode | null = null;
	private nextStart = 0;
	private sources = new Set<AudioBufferSourceNode>();

	/** Called with each 20 ms block while transmitting. */
	onFrame: ((samples: Int16Array) => void) | null = null;
	/** Called when capture cannot start, with a message for the operator. */
	onError: ((message: string) => void) | null = null;

	get running(): boolean {
		return this.context !== null;
	}

	/** Whether the microphone is open and being captured. */
	get capturing(): boolean {
		return this.micNode !== null;
	}

	/** Open the audio device. Safe to call more than once. */
	async start(): Promise<void> {
		if (this.context) return;

		const context = new AudioContext({ sampleRate: SAMPLE_RATE, latencyHint: 'interactive' });
		await context.resume();
		await context.audioWorklet.addModule('/mic-worklet.js');

		const gain = context.createGain();
		gain.gain.value = 0.9;
		gain.connect(context.destination);

		this.context = context;
		this.gain = gain;
		this.nextStart = context.currentTime;
	}

	/** Open the microphone, if the operator allowed it. */
	async startCapture(): Promise<void> {
		await this.start();
		if (!this.context || this.micNode) return;

		try {
			const stream = await navigator.mediaDevices.getUserMedia({
				audio: {
					channelCount: 1,
					echoCancellation: true,
					noiseSuppression: true,
					// The AGC in the simulation is the interesting one.
					autoGainControl: false
				}
			});
			this.micStream = stream;
			const source = this.context.createMediaStreamSource(stream);
			const node = new AudioWorkletNode(this.context, 'mic-capture', {
				processorOptions: { frameSize: 320 }
			});
			node.port.onmessage = (event: MessageEvent<Int16Array>) => {
				this.onFrame?.(event.data);
			};
			source.connect(node);
			// A worklet with no destination is still pulled, but connecting to a
			// silent gain node keeps every browser happy.
			const sink = this.context.createGain();
			sink.gain.value = 0;
			node.connect(sink);
			sink.connect(this.context.destination);
			this.micNode = node;
		} catch (error) {
			this.onError?.(`无法打开麦克风：${(error as Error).message}`);
		}
	}

	/** Tell the worklet whether to forward microphone audio. */
	setTransmitting(on: boolean): void {
		this.micNode?.port.postMessage(on ? 'unmute' : 'mute');
	}

	/** Queue one block of received audio. */
	play(samples: Int16Array): void {
		const context = this.context;
		const gain = this.gain;
		if (!context || !gain || samples.length === 0) return;

		const buffer = context.createBuffer(1, samples.length, SAMPLE_RATE);
		const channel = buffer.getChannelData(0);
		for (let i = 0; i < samples.length; i += 1) {
			channel[i] = (samples[i] ?? 0) / 32768;
		}

		const source = context.createBufferSource();
		source.buffer = buffer;
		source.connect(gain);
		source.onended = () => this.sources.delete(source);
		this.sources.add(source);

		const now = context.currentTime;
		// Re-arm when the queue has starved or drifted too far ahead.
		if (this.nextStart < now + TARGET_LEAD_S * 0.5 || this.nextStart > now + MAX_LEAD_S) {
			this.nextStart = now + TARGET_LEAD_S;
		}
		source.start(this.nextStart);
		this.nextStart += samples.length / SAMPLE_RATE;
	}

	/** Output volume, 0..1. */
	setVolume(value: number): void {
		if (this.gain) this.gain.gain.value = Math.max(0, Math.min(1, value));
	}

	/** Close the microphone and the audio device. */
	async stop(): Promise<void> {
		for (const source of this.sources) {
			try {
				source.stop();
			} catch {
				// already finished
			}
		}
		this.sources.clear();
		this.micNode?.port.close();
		this.micNode = null;
		this.micStream?.getTracks().forEach((track) => track.stop());
		this.micStream = null;
		const context = this.context;
		this.context = null;
		this.gain = null;
		if (context) await context.close();
	}
}
