/**
 * VARP client: one WebSocket, one handshake, one honest state machine.
 *
 * The client never assumes a request worked. Every state transition is driven
 * by a server message — `WELCOME` after `HELLO`, `AUTH_RESULT` after `AUTH` —
 * which is the same discipline the M1 audio path will need.
 */

import {
	decodeBatch,
	decodeMessage,
	encodeAuth,
	encodeBatch,
	encodeBye,
	encodeFrame,
	encodeHello,
	encodePing,
	MSG,
	msgName,
	type VarpMessage
} from './codec';
import {
	encodeBandJoin,
	encodePtt,
	encodeRigSet,
	encodeStationDefine,
	encodeTxAudio,
	type RigSet,
	type RigState,
	type RxMixInfo,
	type Spectrum,
	type TxMeter
} from './radio';

export type ConnState = 'idle' | 'connecting' | 'handshaking' | 'ready' | 'closed' | 'failed';

export interface LogEntry {
	at: number;
	dir: 'tx' | 'rx';
	type: number;
	name: string;
	seq: number;
	bytes: number;
	simTimeUs: number;
	preview: string;
}

export interface RttSample {
	rttMs: number;
	offsetMs: number | null;
	at: number;
}

export interface ClientHooks {
	onState: (state: ConnState, detail?: string) => void;
	onMessage: (message: VarpMessage) => void;
	onLog: (entry: LogEntry) => void;
	onRtt: (sample: RttSample) => void;
	/** Demodulated audio, 16 kHz mono. */
	onAudio?: (samples: Int16Array, txOrigin: number) => void;
	/** Band scope, ~10 frames a second. */
	onSpectrum?: (spectrum: Spectrum) => void;
	/** Who is inside the passband, ~10 times a second. */
	onMixInfo?: (info: RxMixInfo) => void;
	/** Transmitter meters, only while keyed. */
	onMeter?: (meter: TxMeter) => void;
	/** Authoritative radio state after every request. */
	onRigState?: (state: RigState) => void;
}

export interface ClientConfig {
	capabilities: bigint;
	profile: number;
	locale: string;
	clientName: string;
	clientVersion: string;
}

const PING_INTERVAL_MS = 2000;

export class VarpClient {
	private socket: WebSocket | null = null;
	private seq = 0;
	private pending = new Map<number, number>();
	private timer: ReturnType<typeof setInterval> | null = null;

	constructor(
		private readonly hooks: ClientHooks,
		public config: ClientConfig
	) {}

	get connected(): boolean {
		return this.socket?.readyState === WebSocket.OPEN;
	}

	/** Open a connection and run the handshake automatically. */
	connect(url: string): void {
		this.teardown();
		this.hooks.onState('connecting', url);

		let socket: WebSocket;
		try {
			socket = new WebSocket(url);
		} catch (err) {
			this.hooks.onState('failed', `无法创建连接：${(err as Error).message}`);
			return;
		}
		socket.binaryType = 'arraybuffer';
		this.socket = socket;

		socket.onopen = () => {
			this.hooks.onState('handshaking', 'transport open, sending HELLO');
			this.sendHello();
		};

		socket.onmessage = (event: MessageEvent) => this.handleMessage(event);

		socket.onerror = () => {
			// The browser gives us no detail here on purpose; the close handler
			// that follows is the one that carries a code.
			this.hooks.onState('failed', 'WebSocket 传输错误');
		};

		socket.onclose = (event: CloseEvent) => {
			this.stopPinging();
			const detail = event.code === 1000 ? '正常关闭' : `code ${event.code}`;
			this.hooks.onState('closed', event.reason ? `${detail} · ${event.reason}` : detail);
		};
	}

	/** Send BYE and close deliberately. */
	disconnect(reason = 'client-quit'): void {
		if (this.connected) {
			this.send(MSG.BYE, encodeBye(reason));
		}
		this.teardown();
		this.hooks.onState('idle');
	}

	sendHello(): void {
		this.send(
			MSG.HELLO,
			encodeHello({
				protoMajor: 1,
				protoMinor: 0,
				clientName: this.config.clientName,
				clientVersion: this.config.clientVersion,
				capabilities: this.config.capabilities,
				transports: ['wss'],
				profile: this.config.profile,
				locale: this.config.locale
			})
		);
	}

	sendAuth(token: string): void {
		this.send(MSG.AUTH, encodeAuth(token));
	}

	/** Send one PING and remember when it left. */
	ping(): void {
		if (!this.connected) return;
		const t0Us = Math.round(performance.now() * 1000);
		this.pending.set(t0Us, performance.now());
		this.send(MSG.PING, encodePing(t0Us));
	}

	private handleMessage(event: MessageEvent): void {
		const data = event.data;
		if (!(data instanceof ArrayBuffer)) {
			this.hooks.onState('failed', '服务器发来了非二进制帧');
			return;
		}

		let frames;
		try {
			frames = decodeBatch(data);
		} catch (err) {
			this.hooks.onState('failed', `分帧错误：${(err as Error).message}`);
			return;
		}

		for (const frame of frames) {
			this.log('rx', frame.header.type, frame.header.seq, frame.header.simTimeUs, frame.payload);

			let message: VarpMessage;
			try {
				message = decodeMessage(frame.header.type, frame.payload);
			} catch (err) {
				this.hooks.onState('failed', `消息解码失败：${(err as Error).message}`);
				continue;
			}

			this.hooks.onMessage(message);
			this.react(message);
		}
	}

	/** Drive the state machine from what the server actually said. */
	private react(message: VarpMessage): void {
		switch (message.kind) {
			case 'welcome':
				this.hooks.onState('handshaking', 'WELCOME received, authenticating');
				// M0: guest session. Identity arrives with the station milestone.
				this.sendAuth('');
				break;

			case 'auth-result':
				if (message.result.ok) {
					this.hooks.onState('ready', `ready as ${message.result.callsign}`);
					this.startPinging();
				} else {
					this.hooks.onState('failed', message.result.detail ?? '认证失败');
				}
				break;

			case 'pong': {
				const sentAt = this.pending.get(message.pong.t0Us);
				if (sentAt === undefined) return;
				this.pending.delete(message.pong.t0Us);
				const rttMs = performance.now() - sentAt;
				const offsetMs = message.pong.t1Us / 1000 - (Date.now() - rttMs / 2);
				this.hooks.onRtt({ rttMs, offsetMs, at: Date.now() });
				break;
			}

			case 'error':
				this.hooks.onState(
					message.error.recoverable ? 'handshaking' : 'failed',
					`${message.error.code} ${message.error.message}${
						message.error.detail ? ` — ${message.error.detail}` : ''
					}`
				);
				break;

			case 'bye':
				this.hooks.onState('closed', `服务器断开：${message.bye.reason}`);
				this.stopPinging();
				break;

			case 'rig-state':
				this.hooks.onRigState?.(message.state);
				break;

			case 'rx-audio':
				this.hooks.onAudio?.(message.audio.samples, message.audio.txOrigin);
				break;

			case 'spectrum':
				this.hooks.onSpectrum?.(message.spectrum);
				break;

			case 'mix-info':
				this.hooks.onMixInfo?.(message.info);
				break;

			case 'meter':
				this.hooks.onMeter?.(message.meter);
				break;

			default:
				break;
		}
	}

	/** Ask the server to change radio settings; it answers with `RIG_STATE`. */
	setRig(set: RigSet): void {
		this.send(MSG.RIG_SET, encodeRigSet(set));
	}

	/** Key or unkey the transmitter. */
	ptt(on: boolean): void {
		this.send(MSG.PTT, encodePtt(on, 0));
	}

	/** Push one 20 ms block of microphone audio. */
	sendAudio(samples: Int16Array): void {
		if (!this.connected) return;
		this.send(MSG.TX_AUDIO, encodeTxAudio(samples));
	}

	/** Announce callsign, position and antenna. */
	defineStation(callsign: string, lat: number, lon: number, antenna = 'dipole'): void {
		this.send(MSG.STATION_DEFINE, encodeStationDefine(callsign, lat, lon, antenna));
	}

	/** Tell the server which band the operator is looking at. */
	joinBand(band: string): void {
		this.send(MSG.BAND_JOIN, encodeBandJoin(band));
	}

	private startPinging(): void {
		this.stopPinging();
		this.ping();
		this.timer = setInterval(() => this.ping(), PING_INTERVAL_MS);
	}

	private stopPinging(): void {
		if (this.timer !== null) {
			clearInterval(this.timer);
			this.timer = null;
		}
	}

	private teardown(): void {
		this.stopPinging();
		const socket = this.socket;
		this.socket = null;
		this.pending.clear();
		if (socket) {
			socket.onopen = null;
			socket.onmessage = null;
			socket.onerror = null;
			socket.onclose = null;
			try {
				socket.close(1000, 'client-quit');
			} catch {
				// Already closing; nothing to do.
			}
		}
	}

	private send(type: number, payload: Uint8Array): void {
		if (!this.connected || !this.socket) return;
		this.seq = (this.seq + 1) >>> 0;
		const simTimeUs = Date.now() * 1000;
		const frame = encodeFrame({ type, seq: this.seq, simTimeUs }, payload);
		this.socket.send(encodeBatch([frame]));
		this.log('tx', type, this.seq, simTimeUs, payload);
	}

	private log(
		dir: 'tx' | 'rx',
		type: number,
		seq: number,
		simTimeUs: number,
		payload: Uint8Array
	): void {
		this.hooks.onLog({
			at: Date.now(),
			dir,
			type,
			name: msgName(type),
			seq,
			bytes: payload.length + 24,
			simTimeUs,
			preview: previewHex(payload)
		});
	}
}

function previewHex(bytes: Uint8Array): string {
	const shown = bytes.subarray(0, 40);
	const hex = Array.from(shown, (b) => b.toString(16).padStart(2, '0')).join(' ');
	return bytes.length > shown.length ? `${hex} …` : hex;
}
