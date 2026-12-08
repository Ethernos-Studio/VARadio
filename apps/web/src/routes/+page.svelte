<script lang="ts">
	import { onMount } from 'svelte';
	import FrameLog from '../lib/components/FrameLog.svelte';
	import Scope from '../lib/components/Scope.svelte';
	import { CwDecoder } from '../lib/cw';
	import { RadioAudio } from '../lib/audio';
	import {
		CAPABILITIES,
		MODE,
		MODE_NAMES,
		PROTO_ID,
		VarpClient,
		capsOf,
		formatSMeter,
		modeName,
		type AuthResultMsg,
		type ConnState,
		type Contributor,
		type ErrorMsg,
		type LogEntry,
		type RigSet,
		type RigState,
		type Spectrum,
		type TxMeter,
		type VarpMessage,
		type WelcomeMsg
	} from '../lib/varp/index';

	interface Band {
		id: string;
		label: string;
		low: number;
		high: number;
		dial: number;
		mode: number;
	}

	const BANDS: Band[] = [
		{ id: '160m', label: '160m', low: 1_800_000, high: 2_000_000, dial: 1_840_000, mode: MODE.LSB },
		{ id: '80m', label: '80m', low: 3_500_000, high: 4_000_000, dial: 3_700_000, mode: MODE.LSB },
		{ id: '40m', label: '40m', low: 7_000_000, high: 7_300_000, dial: 7_050_000, mode: MODE.LSB },
		{ id: '30m', label: '30m', low: 10_100_000, high: 10_150_000, dial: 10_120_000, mode: MODE.USB },
		{ id: '20m', label: '20m', low: 14_000_000, high: 14_350_000, dial: 14_200_000, mode: MODE.USB },
		{ id: '17m', label: '17m', low: 18_068_000, high: 18_168_000, dial: 18_100_000, mode: MODE.USB },
		{ id: '15m', label: '15m', low: 21_000_000, high: 21_450_000, dial: 21_250_000, mode: MODE.USB },
		{ id: '12m', label: '12m', low: 24_890_000, high: 24_990_000, dial: 24_940_000, mode: MODE.USB },
		{ id: '10m', label: '10m', low: 28_000_000, high: 29_700_000, dial: 28_400_000, mode: MODE.USB }
	];

	const QTHS = [
		{ name: '上海', lat: 31.23, lon: 121.47 },
		{ name: '成都', lat: 30.57, lon: 104.07 },
		{ name: '北京', lat: 39.9, lon: 116.41 },
		{ name: '广州', lat: 23.13, lon: 113.26 },
		{ name: '台北', lat: 25.03, lon: 121.57 },
		{ name: '东京', lat: 35.68, lon: 139.69 },
		{ name: '首尔', lat: 37.57, lon: 126.98 },
		{ name: '新加坡', lat: 1.35, lon: 103.82 }
	];

	/** Client capabilities offered at handshake. */
	const CLIENT_CAPS = capsOf('PCM16', 'SPECTRUM', 'MIX_INFO');

	function defaultUrl(): string {
		if (typeof location === 'undefined' || !location.host) return 'ws://127.0.0.1:8080/ws';
		return `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws`;
	}

	let connState = $state<ConnState>('idle');
	let stateDetail = $state('尚未连接');
	let url = $state(defaultUrl());
	let welcome = $state<WelcomeMsg | null>(null);
	let authResult = $state<AuthResultMsg | null>(null);
	let lastError = $state<ErrorMsg | null>(null);
	let rig = $state<RigState | null>(null);
	let spectrum = $state<Spectrum | null>(null);
	let contributors = $state<Contributor[]>([]);
	let meter = $state<TxMeter | null>(null);
	let entries = $state<LogEntry[]>([]);
	let transmitting = $state(false);
	let micPeak = $state(0);
	/** Squelch threshold, 0 = open (off). */
	let squelch = $state(0);
	/** Whether the squelch is currently letting audio through. */
	let squelchOpen = $state(true);
	let lastSignalAt = 0;
	/** True once the microphone has ever delivered audio in this page. */
	let micHeard = $state(false);
	/** The warning, shown only after five seconds of silence. */
	let micWarn = $state(false);
	let rttMs = $state(0);
	let utcClock = $state('--:--:--');
	/** Centre of the band scope. Zero means "follow the dial". */
	let viewCenter = $state(0);
	const cw = new CwDecoder();
	let cwText = $state('');
	let cwLevel = $state(0);
	let cwStrip = $state<HTMLElement | null>(null);
	let playbackReady = $state(false);
	let micReady = $state(false);
	let micNote = $state('');
	let qthLat = $state(31.2304);
	let qthLon = $state(121.4737);
	let qthPreset = $state(0);
	let volume = $state(0.85);
	let client: VarpClient | null = null;
	let radioAudio = $state<RadioAudio | null>(null);

	const band = $derived(
		BANDS.find(
			(b) =>
				(rig?.settings.rxFreqHz ?? 0) >= b.low && (rig?.settings.rxFreqHz ?? 0) <= b.high
		) ?? BANDS[2]!
	);
	/**
	 * IARU Region 3 band plan, approximated.
	 *
	 * Every regulator publishes one and every operator is expected to know it;
	 * transmitting on the CW end of forty metres with a 2.4 kHz SSB signal is a
	 * real mistake, and one this simulates faithfully. The boundaries here are
	 * close but not authoritative — the point is that the radio shows you where
	 * you are.
	 */
	const BAND_PLANS: Record<string, { low: number; high: number; kind: string; label: string }[]> =
		{
			'160m': [
				{ low: 1_800_000, high: 1_840_000, kind: 'cw', label: 'CW' },
				{ low: 1_840_000, high: 2_000_000, kind: 'ssb', label: 'SSB' }
			],
			'80m': [
				{ low: 3_500_000, high: 3_570_000, kind: 'cw', label: 'CW' },
				{ low: 3_570_000, high: 3_600_000, kind: 'data', label: 'DIG' },
				{ low: 3_600_000, high: 3_900_000, kind: 'ssb', label: 'SSB' }
			],
			'40m': [
				{ low: 7_000_000, high: 7_030_000, kind: 'cw', label: 'CW' },
				{ low: 7_030_000, high: 7_040_000, kind: 'data', label: 'DIG' },
				{ low: 7_040_000, high: 7_300_000, kind: 'ssb', label: 'SSB' }
			],
			'30m': [
				{ low: 10_100_000, high: 10_130_000, kind: 'cw', label: 'CW' },
				{ low: 10_130_000, high: 10_150_000, kind: 'data', label: 'DIG' }
			],
			'20m': [
				{ low: 14_000_000, high: 14_070_000, kind: 'cw', label: 'CW' },
				{ low: 14_070_000, high: 14_112_000, kind: 'data', label: 'DIG' },
				{ low: 14_112_000, high: 14_350_000, kind: 'ssb', label: 'SSB' }
			],
			'17m': [
				{ low: 18_068_000, high: 18_095_000, kind: 'cw', label: 'CW' },
				{ low: 18_095_000, high: 18_110_000, kind: 'data', label: 'DIG' },
				{ low: 18_110_000, high: 18_168_000, kind: 'ssb', label: 'SSB' }
			],
			'15m': [
				{ low: 21_000_000, high: 21_070_000, kind: 'cw', label: 'CW' },
				{ low: 21_070_000, high: 21_150_000, kind: 'data', label: 'DIG' },
				{ low: 21_150_000, high: 21_450_000, kind: 'ssb', label: 'SSB' }
			],
			'12m': [
				{ low: 24_890_000, high: 24_915_000, kind: 'cw', label: 'CW' },
				{ low: 24_915_000, high: 24_930_000, kind: 'data', label: 'DIG' },
				{ low: 24_930_000, high: 24_990_000, kind: 'ssb', label: 'SSB' }
			],
			'10m': [
				{ low: 28_000_000, high: 28_070_000, kind: 'cw', label: 'CW' },
				{ low: 28_070_000, high: 28_190_000, kind: 'data', label: 'DIG' },
				{ low: 28_190_000, high: 29_700_000, kind: 'ssb', label: 'SSB' }
			]
		};

	const bandPlan = $derived(BAND_PLANS[band.id] ?? []);

	/** The segment the dial is sitting in, which is the thing being practised. */
	const currentSegment = $derived(
		bandPlan.find((s) => freq >= s.low && freq < s.high)?.label ?? '—'
	);

	const freq = $derived(rig?.settings.rxFreqHz ?? 7_030_000);
	const MIN_FREQ_HZ = 1_800_000;
	/** Tuning step while dragging, in hertz. */
	const DRAG_STEP_HZ = 500;
	const MAX_FREQ_HZ = 1_300_000_000;	const mode = $derived(rig?.settings.mode ?? MODE.LSB);
	const bandwidth = $derived(rig?.settings.filterBwHz ?? 2400);
	const power = $derived(rig?.settings.powerW ?? 100);
	const sMeter = $derived(rig ? formatSMeter(rig.sMeterDbm) : '—');
	const sBars = $derived(
		rig ? Math.max(0, Math.min(1, (rig.sMeterDbm + 121) / 48)) : 0
	);

	const stateLabel: Record<ConnState, string> = {
		idle: '未连接',
		connecting: '连接中',
		handshaking: '握手中',
		ready: '在线',
		closed: '已断开',
		failed: '错误'
	};

	function handleState(state: ConnState, detail?: string) {
		connState = state;
		stateDetail = detail ?? '';
		if (state === 'closed' || state === 'failed') {
			transmitting = false;
			radioAudio?.setTransmitting(false);
		}
	}

	/**
	 * What the status pill says.
	 *
	 * Derived, not assigned: the audio state changes after the connection state
	 * does, and a pill that keeps telling you to click after audio is already
	 * running is a lie the operator cannot see through.
	 */
	const statusDetail = $derived.by(() => {
		if (connState !== 'ready') return stateDetail;
		if (micReady) return '就绪 · 麦克风已开启';
		if (playbackReady) return '就绪 · 仅接收（麦克风未开）';
		return '就绪 · 点一下页面开启音频';
	});

	function handleMessage(message: VarpMessage) {
		if (message.kind === 'welcome') {
			welcome = message.welcome;
		} else if (message.kind === 'auth-result') {
			authResult = message.result;
			announceStation();
		} else if (message.kind === 'rig-state') {
			rig = message.state;
			if (message.state.rejection) {
				lastError = {
					code: 2002,
					message: '设置被部分拒绝',
					recoverable: true,
					detail: message.state.rejection
				};
			}
		} else if (message.kind === 'spectrum') {
			spectrum = message.spectrum;
		} else if (message.kind === 'mix-info') {
			contributors = message.info.contributors;
			if (contributors.length === 0) meter = meter;
		} else if (message.kind === 'meter') {
			meter = message.meter;
		} else if (message.kind === 'error') {
			lastError = message.error;
		}
	}

	function handleLog(entry: LogEntry) {
		entries = [entry, ...entries].slice(0, 60);
	}

	/** Clamp to a real place on Earth and remember it across reloads. */
	function applyQth() {
		qthLat = Math.max(-90, Math.min(90, Number(qthLat) || 0));
		qthLon = Math.max(-180, Math.min(180, Number(qthLon) || 0));
		try {
			localStorage.setItem('varadio.qth', JSON.stringify({ lat: qthLat, lon: qthLon }));
		} catch {
			// Private browsing; the position just will not persist.
		}
		client?.defineStation(authResult?.callsign ?? 'Q0XXX', qthLat, qthLon, 'dipole');
	}

	/** Fill the coordinates from a preset and apply them. */
	function pickPreset(index: number) {
		qthPreset = index;
		const here = QTHS[index];
		if (!here) return;
		qthLat = here.lat;
		qthLon = here.lon;
		applyQth();
	}

	function announceStation() {
		client?.defineStation(authResult?.callsign ?? 'Q0XXX', qthLat, qthLon, 'dipole');
		client?.joinBand(band.id);
		// Joining a band means landing on its calling frequency, the way an
		// operator does. The dial should not inherit whatever the last station
		// happened to leave in the server's default.
		pushRig({ rxFreqHz: band.dial, txFreqHz: band.dial, mode: band.mode });
		setViewCenter(band.dial);
	}

	function connect() {
		entries = [];
		spectrum = null;
		contributors = [];
		rig = null;
		meter = null;
		playbackReady = false;
		micReady = false;
		micNote = '';

		client?.disconnect();
		radioAudio = new RadioAudio();
		radioAudio.setVolume(volume);
		radioAudio.onFrame = (samples) => {
			const peak = radioAudio?.micPeak ?? 0;
			micPeak = peak;
			// Once the microphone has been heard from, it is not silent, and no
			// later gap should bring the warning back before a refresh.
			if (peak >= 0.002) {
				micHeard = true;
				micWarn = false;
			}
			// In CW the key carries the information, not the microphone.
			if (transmitting && mode !== MODE.CW) client?.sendAudio(samples);
		};
		radioAudio.onError = (message) => {
			micNote = message;
		};

		client = new VarpClient(
			{
				onState: handleState,
				onMessage: handleMessage,
				onLog: handleLog,
				onRtt: (sample) => {
					rttMs = Math.round(sample.rttMs);
				},
				onAudio: (samples) => {
					radioAudio?.play(samples);
					// Decode what this operator hears, not what they send: the point
					// is to read somebody else's fist.
					if (mode === MODE.CW && !transmitting) {
						cw.push(samples);
						cwText = cw.decoded;
						if (cwStrip) cwStrip.scrollLeft = cwStrip.scrollWidth;
						cwLevel = Math.round(cw.tone);
					}
				},
				onSpectrum: (value) => {
					spectrum = value;
				},
				onMixInfo: (info) => {
					contributors = info.contributors;
				},
				onMeter: (value) => {
					meter = value;
				},
				onRigState: (state) => {
					rig = state;
					// Pin the display the first time we learn where the dial is, so
					// that tuning from here on moves the marker and not the band.
					if (viewCenter === 0 && (state.settings.rxFreqHz ?? 0) > 0) {
						setViewCenter(state.settings.rxFreqHz ?? 0);
					}
					// Squelch reads the receiver's own signal meter, with a short
					// hang so the gaps between words do not chop the audio.
					if (squelch > 0) {
						const threshold = -121 + squelch * 0.55;
						if (state.sMeterDbm > threshold) {
							lastSignalAt = performance.now();
							squelchOpen = true;
						} else if (performance.now() - lastSignalAt > 300) {
							squelchOpen = false;
						}
					} else {
						squelchOpen = true;
					}
				}
			},
			{
				capabilities: CLIENT_CAPS,
				profile: 1,
				locale: typeof navigator === 'undefined' ? 'zh-CN' : navigator.language,
				clientName: 'varadio-web',
				clientVersion: '0.2.0'
			}
		);
		client.connect(url);
	}

	/**
	 * Open audio on the first user gesture.
	 *
	 * Playback and the microphone have different requirements: playback only
	 * needs the gesture, while the microphone needs a *secure context*. An
	 * iPhone on `http://192.168.x.x` can therefore listen but not speak, and
	 * saying so beats a generic permission error.
	 */
	async function beginAudio() {
		if (!radioAudio) return;
		try {
			if (!playbackReady) {
				await radioAudio.start();
				playbackReady = true;
			}
			if (micReady) return;

			if (typeof window !== 'undefined' && !window.isSecureContext) {
				micNote =
					'这个地址不是安全上下文：手机浏览器要求 HTTPS 才能用麦克风，所以现在只能收听。';
				return;
			}
			await radioAudio.startCapture();
			micReady = radioAudio.capturing;
			if (!micReady && !micNote) micNote = '麦克风未开启';
			// Give the operator five seconds to say something before suggesting
			// the microphone is broken. Nobody talks the instant a page loads,
			// and a warning that appears immediately appears every single time.
			setTimeout(() => {
				if (!micHeard) micWarn = true;
			}, 5000);
		} catch (error) {
			// A failed AudioContext used to leave the UI asking for a click
			// forever, with the reason only in the console.
			micNote = `音频启动失败：${(error as Error).message}`;
		}
	}

	/** Start audio on the first user gesture; browsers require one. */
	function ensureAudio() {
		if (!playbackReady && radioAudio && connState === 'ready') void beginAudio();
	}

	function disconnect() {
		transmitting = false;
		client?.disconnect();
		client = null;
		void radioAudio?.stop();
		radioAudio = null;
		playbackReady = false;
		micReady = false;
		micNote = '';
	}

	function pushRig(set: RigSet) {
		client?.setRig(set);
		// Optimistic: the server's periodic RIG_STATE will correct us.
		if (rig) {
			rig = {
				...rig,
				settings: {
					...rig.settings,
					...set
				}
			};
		}
	}

	/** Move the dial without touching the display. */
	function setDial(hz: number) {
		const clamped = Math.max(MIN_FREQ_HZ, Math.min(MAX_FREQ_HZ, Math.round(hz)));
		pushRig({ rxFreqHz: clamped, txFreqHz: clamped });
	}

	function viewSpan(): number {
		return spectrum ? spectrum.binCount * spectrum.binWidthHz : 60_000;
	}

	function tune(hz: number) {
		const clamped = Math.max(MIN_FREQ_HZ, Math.min(MAX_FREQ_HZ, Math.round(hz)));
		// A click inside the display lands inside the display, so the view stays
		// put — that is the whole point of a marker. But a nudge of the 1 MHz
		// digit, or a jump from a preset, lands somewhere the operator is not
		// looking, and a display that refuses to follow leaves them staring at a
		// band they are no longer listening to.
		const centre = viewCenter || freq;
		setDial(clamped);
		// Half a span, exactly: a click inside the display can never be further
		// than that from its centre, so clicking never moves the band, while a
		// nudge that lands outside it always does.
		if (Math.abs(clamped - centre) > viewSpan() * 0.5) setViewCenter(clamped);
	}

	/**
	 * Wheel the dial, and move the display only when the marker is about to
	 * leave it.
	 *
	 * One notch is 100 Hz — Shift 1 kHz, Alt 10 Hz — and the display jumps a
	 * whole screen when the marker passes 80% of the half-width. A drift would
	 * mean the frequency you are looking at is never the frequency you tuned.
	 */
	function stepBy(deltaHz: number) {
		const next = Math.max(MIN_FREQ_HZ, Math.min(MAX_FREQ_HZ, freq + deltaHz));
		const centre = viewCenter || freq;
		setDial(next);
		if (Math.abs(next - centre) > viewSpan() * 0.4) setViewCenter(next);
	}

	/**
	 * Drag tuning: the marker follows the pointer one-to-one while the button is
	 * held, and stops at the edge of the display.
	 *
	 * Not "the display follows the marker". A panadapter whose band slides while
	 * you drag cannot be aimed with: the signal you grabbed moves out from under
	 * the pointer. The dial is bounded by what is on screen, which is what SDR++
	 * does and what the rule for this display has been from the start.
	 */
	function tuneDrag(hz: number) {
		const centre = viewCenter || freq;
		const span = viewSpan();
		const low = centre - span / 2;
		const high = centre + span / 2;
		// Snap to 500 Hz. A drag that lands on 7.079.952 is not a frequency
		// anybody sets a radio to: real tuning steps are 100 Hz at the finest and
		// usually 500 or 1 k, and unsnapped dragging spends the whole gesture
		// hunting for a number that never looks like a dial.
		const snapped = Math.round(hz / DRAG_STEP_HZ) * DRAG_STEP_HZ;
		setDial(Math.max(low, Math.min(high, snapped)));
	}

	function setViewCenter(hz: number) {
		viewCenter = hz;
		pushRig({ spectrumCenterHz: hz });
	}

	/**
	 * The receiver is live only when the transmitter is not keyed and the
	 * squelch is open — which is every transceiver ever made.
	 */
	$effect(() => {
		radioAudio?.setMonitor(!transmitting && (squelch === 0 || squelchOpen));
	});

	$effect(() => {
		// A decode strip belongs to one signal on one frequency. Retuning or
		// changing mode starts a new one rather than appending to the last, which
		// is what made it grow without end.
		void freq;
		void mode;
		cw.reset();
		cwText = '';
	});

	function resetDecode() {
		cw.reset();
		cwText = '';
		cwLevel = 0;
	}

	function setMode2(next: number) {
		resetDecode();
		pushRig({ mode: next });
	}

	function setBand(next: Band) {
		pushRig({ rxFreqHz: next.dial, txFreqHz: next.dial, mode: next.mode });
		// A band change is a change of scene, not a nudge of the dial, so the
		// display follows it.
		setViewCenter(next.dial);
		client?.joinBand(next.id);
	}

	function setMode(next: number) {
		pushRig({ mode: next });
	}

	function setBandwidth(next: number) {
		pushRig({ filterBwHz: next });
	}

	function setPower(next: number) {
		pushRig({ powerW: next });
	}

	/** CW speed in words per minute. */
	let wpm = $state(15);
	let keyTimer: ReturnType<typeof setTimeout> | null = null;

	/** One dit, in milliseconds. The Paris standard: 1200/WPM. */
	function unitMs(): number {
		return 1200 / Math.max(5, wpm);
	}

	/**
	 * Key a paddle.
	 *
	 * The automatic keyer every operator actually uses: hold the dot paddle and
	 * it sends a string of dots at the set speed, hold the dash paddle and it
	 * sends dashes. The timing belongs to the keyer and not to the thumb, which
	 * is the entire reason it exists — no hand keeps twenty words a minute, and
	 * the characters have to be evenly spaced or nobody can copy them.
	 */
	function startKeying(kind: 'dit' | 'dah') {
		stopKeying();
		pttDown();
		// One block is 20 ms, which is one audio frame at 16 kHz.
		const unit = Math.max(1, Math.round(unitMs() / 20));
		const onBlocks = kind === 'dit' ? unit : unit * 3;
		let keyed = true;
		let remaining = onBlocks;
		radioAudio?.setSidetone(true);
		// The envelope is generated here, sample by sample, and sent to the
		// transmitter as audio — not as a string of PTT toggles over the network.
		// A round trip costs tens of milliseconds and one unit at twenty words a
		// minute is sixty, so toggling per element puts the jitter straight into
		// the dots and dashes. Generating the envelope makes the timing as exact
		// as the sidetone the operator hears.
		keyTimer = setInterval(() => {
			const block = new Int16Array(320);
			if (keyed) block.fill(20_000);
			client?.sendAudio(block);
			remaining -= 1;
			if (remaining <= 0) {
				keyed = !keyed;
				remaining = keyed ? onBlocks : unit;
				radioAudio?.setSidetone(keyed);
			}
		}, 20);
	}

	function stopKeying() {
		if (keyTimer !== null) {
			clearInterval(keyTimer as ReturnType<typeof setInterval>);
			keyTimer = null;
		}
		radioAudio?.setSidetone(false);
		// Drop the carrier now rather than when the queued envelope runs out.
		client?.sendAudio(new Int16Array(320));
		pttUp();
	}

	// A test hook: lets a probe push synthetic CW into the decoder, so the
	// algorithm can be checked without a second radio and a second person.
	if (typeof window !== 'undefined') {
		(window as unknown as Record<string, unknown>).__cwTest = (block: Int16Array) => {
			cw.push(block);
			cwText = cw.decoded;
			return { text: cw.decoded, level: Math.round(cw.tone) };
		};
	}

	function pttDown() {
		if (connState !== 'ready' || transmitting) return;
		transmitting = true;
		radioAudio?.setTransmitting(true);
		// CW has no microphone: the key *is* the signal, and the operator has to
		// hear their own timing or they are sending blind.
		if (mode === MODE.CW) radioAudio?.setSidetone(true);
		client?.ptt(true);
	}

	function pttUp() {
		if (!transmitting) return;
		transmitting = false;
		radioAudio?.setTransmitting(false);
		radioAudio?.setSidetone(false);
		client?.ptt(false);
	}

	function onKeyDown(event: KeyboardEvent) {
		if (event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement)
			return;
		if (event.code === 'Space') {
			event.preventDefault();
			if (!event.repeat) pttDown();
			return;
		}
		const step = event.shiftKey ? 10_000 : event.altKey ? 10 : 100;
		if (event.code === 'ArrowLeft') {
			event.preventDefault();
			tune(freq - step);
		} else if (event.code === 'ArrowRight') {
			event.preventDefault();
			tune(freq + step);
		}
	}

	function onKeyUp(event: KeyboardEvent) {
		if (event.code === 'Space') {
			event.preventDefault();
			pttUp();
		}
	}

	/**
	 * The dial, split into digits that can each be nudged on their own.
	 *
	 * This is how every radio with a knob and every panadapter with a mouse
	 * tunes: you point at the digit you mean. Clicking the top half adds one of
	 * that place, the bottom half takes one away — 1 Hz at the right, 1 MHz at
	 * the left.
	 */
	const DIGITS = $derived.by(() => {
		const text = formatHz(freq);
		const cells: { ch: string; place: number }[] = [];
		let place = 1;
		for (let i = text.length - 1; i >= 0; i -= 1) {
			const ch = text[i]!;
			if (ch >= '0' && ch <= '9') {
				cells.unshift({ ch, place });
				place *= 10;
			} else {
				cells.unshift({ ch, place: 0 });
			}
		}
		return cells;
	});

	function nudgeDigit(place: number, sign: number) {
		tune(freq + sign * place);
	}

	function formatHz(hz: number): string {
		const mhz = Math.floor(hz / 1_000_000);
		const khz = Math.floor((hz % 1_000_000) / 1000);
		const rest = hz % 1000;
		return `${mhz}.${String(khz).padStart(3, '0')}.${String(rest).padStart(3, '0')}`;
	}

	onMount(() => {
		// Every operating position has a clock, and this one costs a line.
		const tick = setInterval(() => {
			utcClock = new Date().toISOString().slice(11, 19);
		}, 1000);
		utcClock = new Date().toISOString().slice(11, 19);
		return () => clearInterval(tick);
	});

	onMount(() => {
		// Restore the operator's position, or pick a random preset so two tabs
		// do not land on top of each other.
		let restored = false;
		try {
			const saved = localStorage.getItem('varadio.qth');
			if (saved) {
				const parsed = JSON.parse(saved) as { lat?: unknown; lon?: unknown };
				if (typeof parsed.lat === 'number' && typeof parsed.lon === 'number') {
					qthLat = parsed.lat;
					qthLon = parsed.lon;
					qthPreset = -1;
					restored = true;
				}
			}
		} catch {
			// No storage, no problem: fall through to a preset.
		}
		if (!restored) {
			const index = Math.floor(Math.random() * QTHS.length);
			const here = QTHS[index]!;
			qthPreset = index;
			qthLat = here.lat;
			qthLon = here.lon;
		}

		// Connect immediately: receiving needs no permission, so the band is
		// audible as soon as the operator touches the page.
		connect();
		return () => {
			client?.disconnect('page-unload');
			void radioAudio?.stop();
		};
	});
</script>

<svelte:window onkeydown={onKeyDown} onkeyup={onKeyUp} onpointerdown={ensureAudio} />

<header class="top">
	<div class="brand">
		<span class="badge">V</span>
		<div>
			<h1>VARadio</h1>
			<p>虚拟无线电空间 · M2</p>
		</div>
	</div>

	<div class="dial">
		<span class="freq">
			{#each DIGITS as cell}
				{#if cell.place > 0}
					<span class="digit">
						<span class="glyph">{cell.ch}</span>
						<span
							class="zone plus"
							role="button"
							tabindex="-1"
							aria-label={`增加 ${cell.place} 赫兹`}
							onpointerdown={() => nudgeDigit(cell.place, 1)}
						></span>
						<span
							class="zone minus"
							role="button"
							tabindex="-1"
							aria-label={`减少 ${cell.place} 赫兹`}
							onpointerdown={() => nudgeDigit(cell.place, -1)}
						></span>
					</span>
				{:else}
					<span class="sep">{cell.ch}</span>
				{/if}
			{/each}
		</span>
		<span class="unit">MHz</span>
		<span class="mode">{modeName(mode)}</span>
		<span class="bw">{bandwidth} Hz</span>
		<span class="seg" class:outside={currentSegment === '—'}>{currentSegment}</span>
	</div>

	<div class="smeter" title={rig ? `${rig.sMeterDbm} dBm` : ''}>
		<span class="label">S</span>
		<span class="value">{sMeter}</span>
		<span class="bars"><span class="fill" style="width: {sBars * 100}%"></span></span>
	</div>

	<div class="readouts">
		<span><i>UTC</i>{utcClock}</span>
		<span><i>RTT</i>{rttMs > 0 ? `${rttMs} ms` : '—'}</span>
		<span><i>SR</i>{playbackReady && radioAudio ? `${(radioAudio.sampleRate / 1000).toFixed(1)} kHz` : '—'}</span>
	</div>

	<div
		class="status"
		class:ok={connState === 'ready'}
		class:bad={connState === 'failed'}
		class:tx={transmitting}
	>
		<span class="dot"></span>
		<strong>{transmitting ? '发射中' : stateLabel[connState]}</strong>
		<span class="detail">{transmitting ? authResult?.callsign ?? '' : statusDetail}</span>
	</div>
</header>

<main class="layout">
	<section class="stage">
		<Scope
			{spectrum}
			freqHz={freq}
			bandwidthHz={bandwidth}
			ontune={tune}
			ontunedrag={tuneDrag}
			onstep={stepBy}
			onbandwidth={setBandwidth}
			{bandPlan}
		/>

		{#if mode === MODE.CW}
			<div class="passband">
				<span class="caption">抄收</span>
				<span class="cw-text" bind:this={cwStrip}>{cwText || '等待信号…'}</span>
				<span class="mono cw-level">{cwLevel}</span>
			</div>
		{/if}

		<div class="passband">
			<span class="caption">传播</span>
			{#if rig && rig.muf1500Hz > 0}
				<span class="mono prop">
					foF2 {(rig.foF2Hz / 1e6).toFixed(1)}
					<em>MHz</em>
				</span>
				<span class="mono prop">
					MUF(1500 km) {(rig.muf1500Hz / 1e6).toFixed(1)}
					<em>MHz</em>
				</span>
				<span class="chip" class:muted={freq > rig.muf1500Hz}>
					<b>{band.label}</b>
					{freq > rig.muf1500Hz ? '超出 MUF · 通不了' : '低于 MUF · 可通'}
				</span>
			{:else}
				<span class="quiet">等待电波环境…</span>
			{/if}
		</div>

		<div class="passband">
			<span class="caption">通带内</span>
			{#if contributors.length === 0}
				<span class="quiet">只有噪声</span>
			{:else}
				{#each contributors as contributor (contributor.stationId)}
					{@const inPassband = Math.abs(contributor.offsetHz) * 2 <= bandwidth}
					<span class="chip" class:muted={!inPassband}>
						<b>{contributor.callsign}</b>
						{modeName(contributor.mode)}
						<span class="offset"
							>{contributor.offsetHz >= 0 ? '+' : ''}{contributor.offsetHz} Hz</span
						>
						{#if inPassband}
							<span class="level">{contributor.levelDbm} dBm</span>
							<span class="snr">SNR {(contributor.snrDbX10 / 10).toFixed(0)} dB</span>
						{:else}
							<span class="snr">带外 · 调到 {(freq + contributor.offsetHz) / 1e6 > 0
								? ((freq + contributor.offsetHz) / 1e6).toFixed(4)
								: '—'}</span>
						{/if}
						{#if contributor.distanceKm > 0}
							<span class="snr">{contributor.distanceKm} km</span>
						{/if}
					</span>
				{/each}
			{/if}
		</div>

		<details class="log">
			<summary>协议日志 · {entries.length} 帧</summary>
			<FrameLog {entries} />
		</details>
	</section>

	<section class="console">
		<div class="panel">
			<div class="row bands">
				{#each BANDS as b (b.id)}
					<button class="chip-btn" class:active={b.id === band.id} onclick={() => setBand(b)}>
						{b.label}
					</button>
				{/each}
			</div>

			<div class="row">
				<span class="caption">模式</span>
				<div class="segmented">
					<button class:active={mode === MODE.LSB} onclick={() => setMode(MODE.LSB)}>LSB</button>
					<button class:active={mode === MODE.USB} onclick={() => setMode(MODE.USB)}>USB</button>
					<button class:active={mode === MODE.CW} onclick={() => setMode(MODE.CW)}>CW</button>
					<button class="disabled" disabled title="M3">FM</button>
				</div>
			</div>

			<div class="row">
				<span class="caption">带宽</span>
				<div class="segmented">
					{#each (mode === MODE.CW ? [500, 800, 1200] : [1800, 2400, 3000]) as bw (bw)}
						<button class:active={bandwidth === bw} onclick={() => setBandwidth(bw)}>
							{bw / 1000}k
						</button>
					{/each}
				</div>
			</div>

			<div class="row">
				<span class="caption">功率</span>
				<input
					class="slider"
					type="range"
					min="5"
					max="100"
					step="5"
					value={power}
					oninput={(e) => setPower(Number(e.currentTarget.value))}
				/>
				<span class="mono value">{power} W</span>
			</div>

			<div class="row">
				<span class="caption">QTH</span>
				<div class="coords">
					<label>
						<span>纬度</span>
						<input
							type="number"
							step="0.0001"
							min="-90"
							max="90"
							bind:value={qthLat}
							onchange={() => {
								qthPreset = -1;
								applyQth();
							}}
						/>
					</label>
					<label>
						<span>经度</span>
						<input
							type="number"
							step="0.0001"
							min="-180"
							max="180"
							bind:value={qthLon}
							onchange={() => {
								qthPreset = -1;
								applyQth();
							}}
						/>
					</label>
				</div>
			</div>

			<div class="row">
				<span class="caption">预设</span>
				<select
					value={qthPreset}
					onchange={(e) => pickPreset(Number(e.currentTarget.value))}
				>
					<option value={-1}>自定义</option>
					{#each QTHS as here, index (here.name)}
						<option value={index}>{here.name}</option>
					{/each}
				</select>
				<span class="mono value">{authResult?.callsign ?? '—'}</span>
			</div>

			{#if mode === MODE.CW}
				<div class="paddles">
					<button
						class="paddle"
						class:live={transmitting}
						onpointerdown={(e) => {
							e.preventDefault();
							startKeying('dit');
						}}
						onpointerup={stopKeying}
						onpointerleave={stopKeying}
						disabled={connState !== 'ready'}
					>
						<b>·</b><small>点</small>
					</button>
					<button
						class="paddle"
						class:live={transmitting}
						onpointerdown={(e) => {
							e.preventDefault();
							startKeying('dah');
						}}
						onpointerup={stopKeying}
						onpointerleave={stopKeying}
						disabled={connState !== 'ready'}
					>
						<b>—</b><small>划</small>
					</button>
				</div>
				<div class="row">
					<span class="caption">速度</span>
					<input
						class="slider"
						type="range"
						min="5"
						max="30"
						value={wpm}
						oninput={(e) => (wpm = Number(e.currentTarget.value))}
					/>
					<span class="mono value">{wpm} WPM</span>
				</div>
			{:else}
				<button
					class="ptt"
					class:live={transmitting}
					onpointerdown={(e) => {
						e.preventDefault();
						pttDown();
					}}
					onpointerup={pttUp}
					onpointerleave={pttUp}
					disabled={connState !== 'ready'}
				>
					{transmitting ? '发射中' : '按住发射'}
					<small>空格</small>
				</button>
			{/if}

			<div class="meters">
				<div class="meter">
					<span class="caption">Po</span>
					<span class="mono">{meter ? (meter.pepWX10 / 10).toFixed(0) : '0'} W</span>
				</div>
				<div class="meter">
					<span class="caption">SWR</span>
					<span class="mono">{meter ? (meter.swrX100 / 100).toFixed(2) : '—'}</span>
				</div>
				<div class="meter">
					<span class="caption">ALC</span>
					<span class="mono">{meter ? `${meter.alcPct}%` : '—'}</span>
				</div>
				<div class="meter">
					<span class="caption">MIC</span>
					<span class="mic-bar" class:silent={micReady && micPeak < 0.002}>
						{#each [0.02, 0.08, 0.2, 0.4, 0.7] as threshold}
							<i class:on={micPeak >= threshold}></i>
						{/each}
					</span>
				</div>
			</div>
			{#if micWarn && !micHeard}
				<p class="notice">
					麦克风已打开，但没有收到任何声音。先检查系统里的麦克风权限和输入设备——这一条和服务器无关。
				</p>
			{/if}

			<div class="row">
				<span class="caption">音量</span>
				<input
					class="slider"
					type="range"
					min="0"
					max="100"
					value={volume * 100}
					oninput={(e) => {
						volume = Number(e.currentTarget.value) / 100;
						radioAudio?.setVolume(volume);
					}}
				/>
				<span class="mono value">{Math.round(volume * 100)}%</span>
			</div>

			<div class="row">
				<span class="caption">静噪</span>
				<input
					class="slider"
					type="range"
					min="0"
					max="100"
					step="5"
					value={squelch}
					oninput={(e) => {
						squelch = Number(e.currentTarget.value);
					}}
				/>
				<span class="mono value">{squelch === 0 ? '关' : `${squelch}%`}</span>
			</div>
		</div>

		<div class="panel small">
			<div class="row">
				<span class="caption">端点</span>
				<input bind:value={url} spellcheck="false" autocomplete="off" />
			</div>
			<div class="actions">
				<button class="primary" onclick={connect} disabled={connState === 'connecting'}>
					连接
				</button>
				<button onclick={disconnect} disabled={connState === 'idle'}>断开</button>
			</div>
			<p class="hint">
				服务端 <code>{welcome?.serverId ?? '—'}</code> · 音频
				{playbackReady && radioAudio ? `${(radioAudio.sampleRate / 1000).toFixed(1)} kHz` : '未开启'} ·
				麦克风 {micReady ? '已就绪' : '未开启'}{#if (radioAudio?.underruns ?? 0) > 0}
					· 播放欠载 {radioAudio?.underruns} 次{/if}
			</p>
			{#if micNote}
				<p class="notice">{micNote}</p>
			{/if}
			{#if lastError}
				<p class="error"><b>{lastError.code}</b> {lastError.message}</p>
			{/if}
		</div>
	</section>
</main>

<footer>
	<span>VARadio M2 · {PROTO_ID}</span>
	<span>SSB · 16 kHz · {CAPABILITIES.length} 项能力已注册</span>
</footer>

<style>
	:global(body) {
		display: flex;
		flex-direction: column;
		min-height: 100vh;
	}

	.layout {
		flex: 1;
	}

	.top {
		display: flex;
		align-items: center;
		gap: 22px;
		flex-wrap: wrap;
		padding: 14px 24px;
		border-bottom: 1px solid var(--line);
		background: rgba(8, 10, 14, 0.85);
		backdrop-filter: blur(10px);
		position: sticky;
		top: 0;
		z-index: 10;
	}

	.brand {
		display: flex;
		align-items: center;
		gap: 12px;
	}

	.badge {
		width: 32px;
		height: 32px;
		display: grid;
		place-items: center;
		border-radius: 3px;
		font-weight: 700;
		color: #1a1206;
		background: linear-gradient(160deg, var(--accent), #c47c07);
	}

	h1 {
		font-size: 16px;
		letter-spacing: 0.06em;
	}

	.brand p {
		margin: 0;
		font-size: 11px;
		color: var(--text-faint);
	}

	.dial {
		display: flex;
		align-items: baseline;
		gap: 8px;
		margin-left: 8px;
	}

	.freq {
		display: inline-flex;
		align-items: baseline;
		font-family: var(--mono);
		font-size: 30px;
		letter-spacing: 0.03em;
		color: var(--accent);
		text-shadow: 0 0 22px rgba(255, 176, 32, 0.28);
		font-variant-numeric: tabular-nums;
	}

	/* Each digit is its own control: the top half counts up, the bottom half
	   counts down, and the colour says which before you commit. */
	.digit {
		position: relative;
		display: inline-block;
	}

	.digit .glyph {
		position: relative;
		z-index: 1;
		pointer-events: none;
	}

	.digit .zone {
		position: absolute;
		left: -1px;
		right: -1px;
		height: 50%;
		cursor: ns-resize;
		z-index: 2;
	}

	.digit .zone.plus {
		top: 0;
	}

	.digit .zone.minus {
		bottom: 0;
	}

	.digit .zone.plus:hover {
		background: rgba(214, 64, 54, 0.38);
	}

	.digit .zone.minus:hover {
		background: rgba(64, 104, 214, 0.48);
	}

	.sep {
		opacity: 0.7;
	}

	.unit,
	.bw {
		font-family: var(--mono);
		font-size: 11px;
		color: var(--text-faint);
	}

	.mode {
		font-family: var(--mono);
		font-size: 13px;
		color: var(--text);
		border: 1px solid var(--line-bright);
		border-radius: 2px;
		padding: 1px 7px;
	}

	.smeter {
		display: flex;
		align-items: center;
		gap: 8px;
		margin-left: auto;
	}

	.readouts {
		display: flex;
		gap: 14px;
		font-family: var(--mono);
		font-size: 11px;
		color: var(--text-dim);
		font-variant-numeric: tabular-nums;
	}

	.readouts span {
		display: flex;
		align-items: baseline;
		gap: 4px;
	}

	.readouts i {
		font-style: normal;
		font-size: 9px;
		letter-spacing: 0.08em;
		color: var(--text-faint);
	}

	.smeter .label {
		font-family: var(--mono);
		font-size: 11px;
		color: var(--text-faint);
	}

	.smeter .value {
		font-family: var(--mono);
		font-size: 16px;
		color: var(--text);
		min-width: 62px;
	}

	.bars {
		width: 90px;
		height: 8px;
		border-radius: 2px;
		background: #14181f;
		border: 1px solid var(--line);
		overflow: hidden;
	}

	.bars .fill {
		display: block;
		height: 100%;
		background: linear-gradient(90deg, #35d07f, #ffb020 70%, #ff5a5a);
		transition: width 90ms linear;
	}

	.status {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 12px;
		color: var(--text-dim);
		padding: 5px 13px 5px 10px;
		border: 1px solid var(--line);
		border-radius: 999px;
		max-width: 340px;
	}

	.status strong {
		color: var(--text);
		white-space: nowrap;
	}

	.status .detail {
		font-family: var(--mono);
		font-size: 10.5px;
		color: var(--text-faint);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.dot {
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--text-faint);
	}

	.status.ok .dot {
		background: var(--ok);
		box-shadow: 0 0 10px var(--ok);
	}

	.status.bad .dot {
		background: var(--bad);
	}

	.status.tx {
		border-color: var(--bad);
		background: rgba(255, 90, 90, 0.08);
	}

	.status.tx .dot {
		background: var(--bad);
		box-shadow: 0 0 12px var(--bad);
		animation: blink 0.9s ease-in-out infinite;
	}

	@keyframes blink {
		50% {
			opacity: 0.3;
		}
	}

	.layout {
		display: grid;
		grid-template-columns: minmax(420px, 1fr) 380px;
		gap: 16px;
		padding: 18px 24px 24px;
		max-width: 1500px;
		margin: 0 auto;
		align-items: start;
	}

	.stage,
	.console {
		display: flex;
		flex-direction: column;
		gap: 14px;
		min-width: 0;
	}

	.passband {
		display: flex;
		align-items: center;
		gap: 8px;
		flex-wrap: wrap;
		padding: 10px 12px;
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: 3px;
		min-height: 42px;
	}

	.caption {
		font-size: 10px;
		letter-spacing: 0.11em;
		text-transform: uppercase;
		color: var(--text-faint);
		flex: none;
	}

	.quiet {
		font-size: 12px;
		color: var(--text-faint);
	}

	.chip {
		display: inline-flex;
		align-items: baseline;
		gap: 7px;
		font-family: var(--mono);
		font-size: 11.5px;
		padding: 3px 9px;
		border-radius: 2px;
		border: 1px solid var(--line-bright);
		color: var(--text-dim);
	}

	.chip b {
		color: var(--accent);
	}

	.chip.muted {
		opacity: 0.6;
	}

	.chip .level {
		color: var(--text);
	}

	.chip .snr {
		color: var(--text-faint);
		font-size: 10.5px;
	}

	.panel {
		display: flex;
		flex-direction: column;
		gap: 12px;
		padding: 14px;
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: 3px;
	}

	.panel.small {
		gap: 8px;
		padding: 12px 14px;
	}

	.row {
		display: flex;
		align-items: center;
		gap: 10px;
	}

	.row input:not(.slider) {
		flex: 1;
	}

	.bands {
		flex-wrap: wrap;
		gap: 5px;
	}

	.chip-btn {
		padding: 4px 9px;
		font-family: var(--mono);
		font-size: 11.5px;
		border-radius: 2px;
		background: #10141a;
		border: 1px solid var(--line);
		color: var(--text-dim);
	}

	.chip-btn.active {
		border-color: var(--accent-dim);
		color: var(--accent);
		background: rgba(255, 176, 32, 0.08);
	}

	.segmented {
		display: flex;
		gap: 4px;
		flex: 1;
	}

	.segmented button {
		flex: 1;
		padding: 5px 0;
		font-family: var(--mono);
		font-size: 12px;
		border-radius: 2px;
		background: #10141a;
		border: 1px solid var(--line);
		color: var(--text-dim);
	}

	.segmented button.active {
		border-color: var(--accent-dim);
		color: var(--accent);
		background: rgba(255, 176, 32, 0.08);
	}

	.segmented button.disabled {
		opacity: 0.35;
		cursor: not-allowed;
	}

	.slider {
		flex: 1;
		accent-color: var(--accent);
		background: transparent;
		border: none;
		padding: 0;
		width: auto;
	}

	.value {
		font-size: 12px;
		color: var(--text);
		min-width: 56px;
		text-align: right;
	}

	.ptt {
		margin-top: 4px;
		padding: 16px;
		font-size: 15px;
		font-weight: 600;
		letter-spacing: 0.08em;
		border-radius: 3px;
		border: 1px solid var(--bad-dim);
		background: linear-gradient(180deg, #241014, #170a0d);
		color: #ff8b8b;
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 10px;
		touch-action: none;
		user-select: none;
	}

	.ptt small {
		font-family: var(--mono);
		font-size: 10px;
		font-weight: 400;
		color: var(--text-faint);
		border: 1px solid var(--line-bright);
		border-radius: 2px;
		padding: 1px 5px;
	}

	.ptt:hover:not(:disabled) {
		border-color: var(--bad);
	}

	.ptt.live {
		background: linear-gradient(180deg, #ff5a5a, #b32222);
		color: #1a0505;
		box-shadow: 0 0 26px rgba(255, 90, 90, 0.35);
	}

	.ptt:disabled {
		opacity: 0.4;
		cursor: not-allowed;
	}

	.meters {
		display: grid;
		grid-template-columns: repeat(4, 1fr);
		gap: 8px;
		padding-top: 4px;
		border-top: 1px solid var(--line);
	}

	.meter {
		display: flex;
		flex-direction: column;
		gap: 1px;
	}

	.meter .mono {
		font-size: 14px;
		color: var(--text);
	}

	.actions {
		display: flex;
		gap: 8px;
	}

	.actions button {
		flex: 1;
	}

	.hint {
		margin: 0;
		font-size: 11px;
		color: var(--text-faint);
		line-height: 1.6;
	}

	.hint code {
		font-family: var(--mono);
		color: var(--text-dim);
	}

	.notice {
		margin: 6px 0 0;
		padding: 7px 9px;
		border-radius: 2px;
		border-left: 2px solid var(--accent-dim);
		background: rgba(255, 176, 32, 0.05);
		font-size: 11px;
		line-height: 1.6;
		color: #c79a4a;
	}

	.cw-level {
		margin-left: auto;
		font-size: 10px;
		color: var(--text-faint);
	}

	.cw-text {
		flex: 1;
		min-width: 0;
		overflow-x: auto;
		overflow-y: hidden;
		white-space: nowrap;
		padding-bottom: 2px;
		font-family: var(--mono);
		font-size: 13px;
		letter-spacing: 0.1em;
		color: var(--accent);
		white-space: pre-wrap;
	}

	.prop {
		color: var(--text);
		font-size: 11px;
	}

	.prop em {
		font-style: normal;
		color: var(--text-faint);
		font-size: 9.5px;
	}

	.coords {
		display: flex;
		gap: 10px;
		flex: 1;
	}

	.coords label {
		display: flex;
		align-items: center;
		gap: 6px;
		flex: 1;
		min-width: 0;
	}

	.coords label span {
		font-size: 10.5px;
		color: var(--text-faint);
		flex: none;
	}

	.coords input {
		font-family: var(--mono);
		font-size: 12px;
		padding: 5px 7px;
		min-width: 0;
	}

	.paddles {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 8px;
	}

	.paddle {
		display: flex;
		align-items: baseline;
		justify-content: center;
		gap: 8px;
		padding: 18px;
		font-family: var(--mono);
		font-size: 22px;
		color: var(--accent);
		background: var(--panel-2);
		border: 1px solid var(--line-bright);
		border-radius: 3px;
		cursor: pointer;
		touch-action: none;
		user-select: none;
	}

	.paddle small {
		font-size: 10px;
		color: var(--text-faint);
	}

	.paddle.live {
		background: var(--bad-dim);
		border-color: var(--bad);
	}

	.mic-bar {
		display: inline-flex;
		gap: 2px;
		align-items: flex-end;
		height: 12px;
	}

	.mic-bar i {
		display: block;
		width: 5px;
		height: 100%;
		border-radius: 1px;
		background: #1d2126;
		transition: background 60ms linear;
	}

	.mic-bar i.on {
		background: var(--accent);
	}

	.mic-bar i:nth-child(5).on {
		background: #e0533d;
	}

	.mic-bar.silent i:first-child {
		background: #3a2018;
	}

	.error {
		margin: 0;
		font-size: 11.5px;
		color: #ff8b8b;
		font-family: var(--mono);
	}

	.error b {
		color: var(--bad);
	}

	.log summary {
		cursor: pointer;
		font-size: 11px;
		letter-spacing: 0.09em;
		text-transform: uppercase;
		color: var(--text-faint);
		padding: 8px 12px;
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: 3px;
		list-style: none;
	}

	.log[open] summary {
		border-bottom-left-radius: 0;
		border-bottom-right-radius: 0;
	}

	.log :global(.wrap) {
		background: var(--panel);
		border: 1px solid var(--line);
		border-top: none;
		border-bottom-left-radius: 8px;
		border-bottom-right-radius: 8px;
		padding: 8px 12px;
	}

	footer {
		display: flex;
		justify-content: space-between;
		gap: 14px;
		flex-wrap: wrap;
		padding: 14px 24px 22px;
		border-top: 1px solid var(--line);
		font-family: var(--mono);
		font-size: 11px;
		color: var(--text-faint);
	}

	@media (max-width: 1100px) {
		.layout {
			grid-template-columns: 1fr;
			padding: 14px;
		}

		.top {
			padding: 12px 14px;
		}

		.freq {
			font-size: 22px;
		}
	}

	@media (max-width: 720px) {
		.top {
			gap: 10px;
			padding: 10px 12px;
		}

		.dial {
			gap: 5px;
			margin-left: 0;
		}

		.freq {
			font-size: 21px;
		}

		.smeter {
			margin-left: 0;
		}

		.status {
			width: 100%;
			max-width: none;
		}

		.layout {
			padding: 10px;
			gap: 10px;
		}

		.panel {
			padding: 12px;
			gap: 10px;
		}

		.segmented button {
			padding: 10px 0;
			font-size: 13px;
		}

		.chip-btn {
			padding: 8px 11px;
			font-size: 12px;
		}

		.ptt {
			padding: 22px;
			font-size: 17px;
		}

		.row select,
		.row input:not(.slider) {
			font-size: 13px;
			padding: 8px 9px;
		}

		.coords label span {
			display: none;
		}

		footer {
			padding: 12px 14px calc(16px + env(safe-area-inset-bottom, 0px));
		}
	}
</style>
