/**
 * Browser audio for the radio: microphone capture at 16 kHz and a jitter-
 * buffered playback queue.
 *
 * One `AudioContext` at 16 kHz serves both directions, so nothing is resampled
 * in JavaScript: the server's PCM16 frames go straight into `AudioBuffer`s at
 * the same rate the context runs at.
 */

const SAMPLE_RATE = 16_000;

/**
 * How far ahead of the audio clock playback is scheduled.
 *
 * This is the entire jitter buffer. Too small and any scheduling hiccup is an
 * audible gap; too large and the operator talks over people. 120 ms is the
 * same order as the end-to-end budget and survives a browser's 4 ms timer
 * clamp with room to spare.
 */
const TARGET_LEAD_S = 0.12;

/** Beyond this the queue is drifting away from real time and must be cut. */
const MAX_LEAD_S = 0.4;

export class RadioAudio {
	private context: AudioContext | null = null;
	private micNode: AudioWorkletNode | null = null;
	private micStream: MediaStream | null = null;
	private gain: GainNode | null = null;
	private sidetoneGain: GainNode | null = null;
	private volume = 0.85;
	/** Microphone gain, applied before the samples leave for the transmitter. */
	private micGain = 1;
	private monitor = true;
	private nextStart = 0;
	private sources = new Set<AudioBufferSourceNode>();
	private visibilityHandler: (() => void) | null = null;

	/**
	 * How many times playback ran dry.
	 *
	 * Surfaced in the UI because "it sounds choppy" has two very different
	 * causes — a slow server and a starved client — and this number tells them
	 * apart in one glance.
	 */
	underruns = 0;

	/**
	 * Peak of the last captured block, 0…1.
	 *
	 * Measured on the raw input, before the transmit mute, so it answers "is the
	 * microphone delivering anything" without keying up. `getUserMedia` resolves
	 * just as happily on a device that is handing back silence.
	 */
	micPeak = 0;

	/** Called with each 20 ms block while transmitting. */
	onFrame: ((samples: Int16Array) => void) | null = null;
	/** Called when capture cannot start, with a message for the operator. */
	onError: ((message: string) => void) | null = null;

	get running(): boolean {
		return this.context !== null;
	}

	/**
	 * The rate the browser actually opened, in hertz.
	 *
	 * Asked for 16 kHz because that is what the protocol speaks; if the browser
	 * refused, WebAudio resamples every buffer and the operator should be able
	 * to see that rather than wonder why it sounds odd.
	 */
	get sampleRate(): number {
		return this.context?.sampleRate ?? 0;
	}

	/** Whether the microphone is open and being captured. */
	get capturing(): boolean {
		return this.micNode !== null;
	}

	/**
	 * Open the audio device for playback.
	 *
	 * No AudioWorklet here on purpose. A worklet is only needed to capture the
	 * microphone, and `AudioContext.audioWorklet` does not exist outside a
	 * secure context — so loading it here meant that opening the page over
	 * `http://192.168.x.x` broke *playback* as well as the microphone.
	 */
	async start(): Promise<void> {
		if (this.context) return;

		const context = new AudioContext({ sampleRate: SAMPLE_RATE, latencyHint: 'interactive' });
		await context.resume();

		const gain = context.createGain();
		gain.gain.value = this.volume;
		gain.connect(context.destination);

		// A 700 Hz note is the usual CW sidetone pitch.
		const sidetone = context.createOscillator();
		sidetone.type = 'sine';
		sidetone.frequency.value = 700;
		const sidetoneGain = context.createGain();
		sidetoneGain.gain.value = 0;
		sidetone.connect(sidetoneGain);
		sidetoneGain.connect(context.destination);
		sidetone.start();
		this.sidetoneGain = sidetoneGain;

		this.context = context;
		this.gain = gain;
		this.nextStart = context.currentTime;

		// iOS suspends the audio graph when the page is backgrounded or a call
		// comes in, and it does not always resume on its own.
		if (typeof document !== 'undefined') {
			this.visibilityHandler = () => {
				if (document.visibilityState === 'visible' && this.context?.state === 'suspended') {
					void this.context.resume();
				}
			};
			document.addEventListener('visibilitychange', this.visibilityHandler);
		}
	}

	/** Open the microphone, if the operator allowed it. */
	async startCapture(): Promise<void> {
		await this.start();
		if (!this.context || this.micNode) return;

		if (!('audioWorklet' in this.context) || !this.context.audioWorklet) {
			this.onError?.(
				'这个地址不能使用麦克风：AudioWorklet 只在 HTTPS 或 localhost 下存在。收听不受影响。'
			);
			return;
		}

		try {
			await this.context.audioWorklet.addModule('/mic-worklet.js');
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
				processorOptions: { frameSize: 320, targetRate: SAMPLE_RATE }
			});
			node.port.onmessage = (
				event: MessageEvent<{ samples: Int16Array; peak: number }>
			) => {
				this.micPeak = event.data.peak;
				this.onFrame?.(this.applyMicGain(event.data.samples));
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

		// Only re-arm when the buffer has actually run dry. Re-arming whenever
		// the queue merely got *short* punches a silence gap into the audio
		// every time the scheduler hiccups, and a link that keeps hiccuping
		// turns into a crackle that no amount of DSP can fix.
		if (this.nextStart < now) {
			this.underruns += 1;
			this.nextStart = now + TARGET_LEAD_S;
		} else if (this.nextStart > now + MAX_LEAD_S) {
			// The tab was throttled or frames arrived in a burst: drop the
			// backlog rather than drift further behind real time.
			this.nextStart = now + TARGET_LEAD_S;
		}

		source.start(this.nextStart);
		this.nextStart += samples.length / SAMPLE_RATE;
	}

	/** Output volume, 0..1. */
	/**
	 * Mute or unmute the receiver.
	 *
	 * A transceiver is half duplex: while the transmitter is keyed the receiver
	 * is either muted or deafened by its own carrier. An operator who can still
	 * hear the other station while pressing the key has no way to know whether
	 * they are transmitting at all, and no way to take turns.
	 */
	setMonitor(on: boolean): void {
		this.monitor = on;
		this.applyGain();
	}

	/**
	 * The operator's own keying, in their own ears.
	 *
	 * A transmitter makes no sound. Every rig has a sidetone generator for
	 * exactly this reason: without hearing the key you are sending blind, and
	 * timing is the whole of CW. It is generated locally, not sent anywhere,
	 * because that is what a sidetone is.
	 */
	setSidetone(on: boolean): void {
		if (!this.sidetoneGain || !this.context) return;
		this.sidetoneGain.gain.setTargetAtTime(on ? 0.12 : 0, this.context.currentTime, 0.004);
	}

	setVolume(value: number): void {
		this.volume = Math.max(0, Math.min(1, value));
		this.applyGain();
	}

	/**
	 * Set the microphone gain.
	 *
	 * Applied here rather than in the worklet so the peak meter and the
	 * transmitter see the same signal: a meter that reads one level while
	 * another goes on the air is a meter that lies.
	 */
	setMicGain(value: number): void {
		this.micGain = Math.max(0, Math.min(4, value));
	}

	private applyMicGain(samples: Int16Array): Int16Array {
		if (this.micGain === 1) return samples;
		for (let i = 0; i < samples.length; i += 1) {
			const scaled = Math.round((samples[i] ?? 0) * this.micGain);
			samples[i] = Math.max(-32768, Math.min(32767, scaled));
		}
		return samples;
	}

	private applyGain(): void {
		if (this.gain) this.gain.gain.value = this.monitor ? this.volume : 0;
	}

	/** Close the microphone and the audio device. */
	async stop(): Promise<void> {
		if (typeof document !== 'undefined' && this.visibilityHandler) {
			document.removeEventListener('visibilitychange', this.visibilityHandler);
			this.visibilityHandler = null;
		}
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
