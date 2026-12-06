/**
 * VARP wire format — TypeScript reference client codec.
 *
 * Mirrors `crates/varp`. Golden bytes live in
 * `crates/varp/tests/wire_format.rs`; if this file and that one disagree, the
 * Rust test is authoritative.
 */

import {
	asBigInt,
	asBool,
	asNumber,
	asString,
	asStringArray,
	decodeMap,
	encodeMap,
	optional,
	required,
	type CborValue
} from './cbor';
import {
	decodeRxAudio,
	decodeRxMixInfo,
	decodeRigState,
	decodeSpectrum,
	decodeTxMeter,
	IMPLEMENTED_TYPES,
	type RxAudio,
	type RxMixInfo,
	type RigState,
	type Spectrum,
	type TxMeter
} from './radio';

export const MAGIC = 0x56;
export const VERSION = 1;
export const HEADER_LEN = 24;
export const PROTO_MAJOR = 1;
export const PROTO_MINOR = 0;
export const PROTO_ID = 'varp/1.0';

/** Message type registry (mirrors `MsgType` in the Rust crate). */
export const MSG = {
	HELLO: 0x0101,
	WELCOME: 0x0102,
	AUTH: 0x0103,
	AUTH_RESULT: 0x0104,
	BYE: 0x0105,
	ERROR: 0x0106,
	PING: 0x0107,
	PONG: 0x0108,
	STATION_DEFINE: 0x0201,
	RIG_SET: 0x0202,
	RIG_STATE: 0x0203,
	PTT: 0x0204,
	BAND_JOIN: 0x0206,
	BAND_LEAVE: 0x0207,
	RX_AUDIO: 0x0301,
	TX_AUDIO: 0x0302,
	AUDIO_CONFIG: 0x0303,
	RX_MIX_INFO: 0x0304,
	TX_METER: 0x0305,
	SPECTRUM: 0x0401,
	SPOT: 0x0503,
	PROP_REPORT: 0x0701,
	TIME_SYNC: 0x0704
} as const;

const MSG_NAMES: Record<number, string> = {
	0x0101: 'HELLO',
	0x0102: 'WELCOME',
	0x0103: 'AUTH',
	0x0104: 'AUTH_RESULT',
	0x0105: 'BYE',
	0x0106: 'ERROR',
	0x0107: 'PING',
	0x0108: 'PONG',
	0x0201: 'STATION_DEFINE',
	0x0202: 'RIG_SET',
	0x0203: 'RIG_STATE',
	0x0204: 'PTT',
	0x0205: 'VFO_SELECT',
	0x0206: 'BAND_JOIN',
	0x0207: 'BAND_LEAVE',
	0x0208: 'BAND_PLAN',
	0x0301: 'RX_AUDIO',
	0x0302: 'TX_AUDIO',
	0x0303: 'AUDIO_CONFIG',
	0x0304: 'RX_MIX_INFO',
	0x0305: 'TX_METER',
	0x0306: 'SIDETONE',
	0x0307: 'RX_IQ',
	0x0401: 'SPECTRUM',
	0x0402: 'SPECTRUM_CONFIG',
	0x0501: 'STATION_JOINED',
	0x0502: 'STATION_LEFT',
	0x0503: 'SPOT',
	0x0504: 'QSO_EVENT',
	0x0505: 'REPEATER_INFO',
	0x0506: 'WARNING',
	0x0507: 'CHAT_TEXT',
	0x0510: 'SCENARIO',
	0x0701: 'PROP_REPORT',
	0x0702: 'BAND_CONDITIONS',
	0x0703: 'NOISE_FLOOR',
	0x0704: 'TIME_SYNC',
	0x0801: 'COACH_HINT',
	0x0802: 'SKILL_SCORE'
};

export function msgName(type: number): string {
	return MSG_NAMES[type] ?? `UNKNOWN(0x${type.toString(16).padStart(4, '0')})`;
}

/** Header flag bits. */
export const FLAG = {
	COMPRESSED: 0x0001,
	DISCONTINUITY: 0x0002,
	ACK_REQUIRED: 0x0004,
	FRAGMENT: 0x0008,
	LAST_FRAGMENT: 0x0010,
	IDEMPOTENT: 0x0020,
	MUST_UNDERSTAND: 0x0040,
	URGENT: 0x0080
} as const;

/** `HELLO` carries `MUST_UNDERSTAND` by convention, exactly as Rust does. */
export function defaultFlags(type: number): number {
	return type >= 0x0101 && type <= 0x0108 ? FLAG.MUST_UNDERSTAND : 0;
}

// ---------------------------------------------------------------------------
// Frames
// ---------------------------------------------------------------------------

export interface FrameHeader {
	version: number;
	type: number;
	flags: number;
	streamId: number;
	seq: number;
	simTimeUs: number;
	payloadLen: number;
}

export interface Frame {
	header: FrameHeader;
	payload: Uint8Array;
}

export interface OutboundHeader {
	type: number;
	flags?: number;
	streamId?: number;
	seq: number;
	simTimeUs: number;
}

const HEADER_BYTES = new Uint8Array(HEADER_LEN);

/** Encode a single frame. */
export function encodeFrame(
	header: OutboundHeader,
	payload: Uint8Array
): Uint8Array<ArrayBuffer> {
	const flags = header.flags ?? defaultFlags(header.type);
	const streamId = header.streamId ?? 0;

	if (payload.length > 0x100000) throw new Error('payload exceeds the 1 MiB VARP ceiling');

	const view = new DataView(HEADER_BYTES.buffer);
	view.setUint8(0, MAGIC);
	view.setUint8(1, VERSION);
	view.setUint16(2, header.type, true);
	view.setUint16(4, flags, true);
	view.setUint16(6, streamId, true);
	view.setUint32(8, header.seq >>> 0, true);
	view.setBigUint64(12, BigInt(Math.trunc(header.simTimeUs)), true);
	view.setUint32(20, payload.length, true);

	const out = new Uint8Array(HEADER_LEN + payload.length);
	out.set(HEADER_BYTES, 0);
	out.set(payload, HEADER_LEN);
	return out;
}

/**
 * Encode the WebSocket batch envelope: `u16 count` followed by that many
 * frames. WSS always uses this wrapper, which removes any ambiguity between
 * "frame count" and "magic byte".
 */
export function encodeBatch(frames: Uint8Array[]): Uint8Array<ArrayBuffer> {
	let total = 2;
	for (const frame of frames) total += frame.length;
	const out = new Uint8Array(total);
	new DataView(out.buffer).setUint16(0, frames.length, true);
	let offset = 2;
	for (const frame of frames) {
		out.set(frame, offset);
		offset += frame.length;
	}
	return out;
}

/** Decode a WebSocket batch envelope. Throws on any framing violation. */
export function decodeBatch(buffer: ArrayBuffer | Uint8Array): Frame[] {
	const bytes = buffer instanceof Uint8Array ? buffer : new Uint8Array(buffer);
	if (bytes.length < 2) throw new Error('batch is shorter than its 2-byte count prefix');

	const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
	const declared = view.getUint16(0, true);
	const frames: Frame[] = [];
	let offset = 2;

	while (frames.length < declared) {
		if (offset + HEADER_LEN > bytes.length) {
			throw new Error(
				`batch declares ${declared} frames but ended after ${frames.length}`
			);
		}
		if (bytes[offset] !== MAGIC) {
			throw new Error(`bad magic byte 0x${bytes[offset].toString(16)} at offset ${offset}`);
		}
		if (bytes[offset + 1] !== VERSION) {
			throw new Error(`unsupported protocol major version ${bytes[offset + 1]}`);
		}

		const payloadLen = view.getUint32(offset + 20, true);
		const start = offset + HEADER_LEN;
		const end = start + payloadLen;
		if (end > bytes.length) {
			throw new Error(`truncated payload at frame ${frames.length}`);
		}

		frames.push({
			header: {
				version: bytes[offset + 1],
				type: view.getUint16(offset + 2, true),
				flags: view.getUint16(offset + 4, true),
				streamId: view.getUint16(offset + 6, true),
				seq: view.getUint32(offset + 8, true),
				simTimeUs: Number(view.getBigUint64(offset + 12, true)),
				payloadLen
			},
			payload: bytes.subarray(start, end)
		});
		offset = end;
	}

	if (offset !== bytes.length) {
		throw new Error(`batch has ${bytes.length - offset} trailing bytes`);
	}
	return frames;
}

// ---------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------

export interface Limits {
	maxBandsPerSession: number;
	maxTxPowerW: number;
	audioBitrateMax: number;
	pttMinIntervalMs: number;
}

export interface HelloMsg {
	protoMajor: number;
	protoMinor: number;
	clientName: string;
	clientVersion: string;
	capabilities: bigint;
	transports: string[];
	profile: number;
	locale?: string;
}

export interface WelcomeMsg {
	serverId: string;
	serverVersion: string;
	protoMajor: number;
	protoMinor: number;
	capabilities: bigint;
	simEpochUs: number;
	simOffsetS: number;
	sessionId: number;
	limits: Limits;
}

export interface AuthResultMsg {
	ok: boolean;
	userId: string;
	callsign: string;
	callsignPolicy: string;
	detail?: string;
}

export interface ErrorMsg {
	code: number;
	message: string;
	recoverable: boolean;
	detail?: string;
}

export interface ByeMsg {
	reason: string;
}

export interface PingMsg {
	t0Us: number;
}

export interface PongMsg {
	t0Us: number;
	t1Us: number;
}

export type VarpMessage =
	| { kind: 'hello'; type: number; hello: HelloMsg }
	| { kind: 'welcome'; type: number; welcome: WelcomeMsg }
	| { kind: 'auth'; type: number; token: string }
	| { kind: 'auth-result'; type: number; result: AuthResultMsg }
	| { kind: 'bye'; type: number; bye: ByeMsg }
	| { kind: 'error'; type: number; error: ErrorMsg }
	| { kind: 'ping'; type: number; ping: PingMsg }
	| { kind: 'pong'; type: number; pong: PongMsg }
	| { kind: 'rig-state'; type: number; state: RigState }
	| { kind: 'rx-audio'; type: number; audio: RxAudio }
	| { kind: 'spectrum'; type: number; spectrum: Spectrum }
	| { kind: 'mix-info'; type: number; info: RxMixInfo }
	| { kind: 'meter'; type: number; meter: TxMeter }
	| { kind: 'unknown'; type: number; payload: Uint8Array };

export function encodeHello(hello: HelloMsg): Uint8Array {
	const map = new Map<number, CborValue>();
	map.set(1, hello.protoMajor);
	map.set(2, hello.protoMinor);
	map.set(3, hello.clientName);
	map.set(4, hello.clientVersion);
	map.set(5, hello.capabilities);
	map.set(6, hello.transports);
	map.set(7, hello.profile);
	if (hello.locale) map.set(8, hello.locale);
	return encodeMap(map);
}

export function encodeAuth(token: string): Uint8Array {
	const map = new Map<number, CborValue>();
	map.set(1, token);
	return encodeMap(map);
}

export function encodePing(t0Us: number): Uint8Array {
	const map = new Map<number, CborValue>();
	map.set(1, t0Us);
	return encodeMap(map);
}

export function encodeBye(reason: string): Uint8Array {
	const map = new Map<number, CborValue>();
	map.set(1, reason);
	return encodeMap(map);
}

/** Decode a payload according to its registered type. */
export function decodeMessage(type: number, payload: Uint8Array): VarpMessage {
	if (!IMPLEMENTED_TYPES.has(type)) {
		return { kind: 'unknown', type, payload };
	}

	const map = decodeMap(payload);

	switch (type) {
		case MSG.HELLO:
			return {
				kind: 'hello',
				type,
				hello: {
					protoMajor: asNumber(required(map, 1, 'proto_major'), 'proto_major'),
					protoMinor: asNumber(required(map, 2, 'proto_minor'), 'proto_minor'),
					clientName: asString(required(map, 3, 'client_name'), 'client_name'),
					clientVersion: asString(required(map, 4, 'client_version'), 'client_version'),
					capabilities: asBigInt(required(map, 5, 'capabilities'), 'capabilities'),
					transports: asStringArray(required(map, 6, 'transports'), 'transports'),
					profile: asNumber(required(map, 7, 'profile'), 'profile'),
					locale: optional(map, 8, (v) => asString(v, 'locale'))
				}
			};

		case MSG.WELCOME: {
			const limitsMap = required(map, 9, 'limits') as Map<number, CborValue>;
			return {
				kind: 'welcome',
				type,
				welcome: {
					serverId: asString(required(map, 1, 'server_id'), 'server_id'),
					serverVersion: asString(required(map, 2, 'server_version'), 'server_version'),
					protoMajor: asNumber(required(map, 3, 'proto_major'), 'proto_major'),
					protoMinor: asNumber(required(map, 4, 'proto_minor'), 'proto_minor'),
					capabilities: asBigInt(required(map, 5, 'capabilities'), 'capabilities'),
					simEpochUs: asNumber(required(map, 6, 'sim_epoch_us'), 'sim_epoch_us'),
					simOffsetS: asNumber(required(map, 7, 'sim_offset_s'), 'sim_offset_s'),
					sessionId: asNumber(required(map, 8, 'session_id'), 'session_id'),
					limits: {
						maxBandsPerSession: asNumber(
							required(limitsMap, 1, 'max_bands_per_session'),
							'max_bands_per_session'
						),
						maxTxPowerW: asNumber(required(limitsMap, 2, 'max_tx_power_w'), 'max_tx_power_w'),
						audioBitrateMax: asNumber(
							required(limitsMap, 3, 'audio_bitrate_max'),
							'audio_bitrate_max'
						),
						pttMinIntervalMs: asNumber(
							required(limitsMap, 4, 'ptt_min_interval_ms'),
							'ptt_min_interval_ms'
						)
					}
				}
			};
		}

		case MSG.AUTH:
			return { kind: 'auth', type, token: asString(required(map, 1, 'token'), 'token') };

		case MSG.AUTH_RESULT:
			return {
				kind: 'auth-result',
				type,
				result: {
					ok: asBool(required(map, 1, 'ok'), 'ok'),
					userId: asString(required(map, 2, 'user_id'), 'user_id'),
					callsign: asString(required(map, 3, 'callsign'), 'callsign'),
					callsignPolicy: asString(required(map, 4, 'callsign_policy'), 'callsign_policy'),
					detail: optional(map, 5, (v) => asString(v, 'detail'))
				}
			};

		case MSG.BYE:
			return {
				kind: 'bye',
				type,
				bye: { reason: asString(required(map, 1, 'reason'), 'reason') }
			};

		case MSG.ERROR:
			return {
				kind: 'error',
				type,
				error: {
					code: asNumber(required(map, 1, 'code'), 'code'),
					message: asString(required(map, 2, 'message'), 'message'),
					recoverable: asBool(required(map, 3, 'recoverable'), 'recoverable'),
					detail: optional(map, 4, (v) => asString(v, 'detail'))
				}
			};

		case MSG.PING:
			return {
				kind: 'ping',
				type,
				ping: { t0Us: asNumber(required(map, 1, 't0_us'), 't0_us') }
			};

		case MSG.PONG:
			return {
				kind: 'pong',
				type,
				pong: {
					t0Us: asNumber(required(map, 1, 't0_us'), 't0_us'),
					t1Us: asNumber(required(map, 2, 't1_us'), 't1_us')
				}
			};

		case MSG.RIG_STATE:
			return { kind: 'rig-state', type, state: decodeRigState(map) };

		case MSG.RX_AUDIO:
			return { kind: 'rx-audio', type, audio: decodeRxAudio(map) };

		case MSG.SPECTRUM:
			return { kind: 'spectrum', type, spectrum: decodeSpectrum(map) };

		case MSG.RX_MIX_INFO:
			return { kind: 'mix-info', type, info: decodeRxMixInfo(map) };

		case MSG.TX_METER:
			return { kind: 'meter', type, meter: decodeTxMeter(map) };

		default:
			return { kind: 'unknown', type, payload };
	}
}

// ---------------------------------------------------------------------------
// Capabilities
// ---------------------------------------------------------------------------

export interface Capability {
	bit: bigint;
	name: string;
	label: string;
}

/** The v0.1 capability table, in wire order. */
export const CAPABILITIES: Capability[] = [
	{ bit: 1n << 0n, name: 'OPUS', label: 'Opus 音频' },
	{ bit: 1n << 1n, name: 'PCM16', label: 'PCM16 音频' },
	{ bit: 1n << 2n, name: 'OPUS_FEC', label: 'Opus 带内 FEC' },
	{ bit: 1n << 3n, name: 'IQ_12K', label: '12 kHz 复基带' },
	{ bit: 1n << 4n, name: 'IQ_48K', label: '48 kHz 复基带' },
	{ bit: 1n << 5n, name: 'SPECTRUM', label: '频谱帧' },
	{ bit: 1n << 6n, name: 'MIX_INFO', label: '混音成分' },
	{ bit: 1n << 7n, name: 'PROP_REPORT', label: '链路诊断' },
	{ bit: 1n << 8n, name: 'FT8_SVC', label: '服务器 FT8 解码' },
	{ bit: 1n << 9n, name: 'TEXT_KEYER', label: '文本电键' },
	{ bit: 1n << 10n, name: 'COACH', label: '教练模式' },
	{ bit: 1n << 11n, name: 'EXAM', label: '考试模块' },
	{ bit: 1n << 12n, name: 'DUAL_VFO', label: '双 VFO' },
	{ bit: 1n << 13n, name: 'SATELLITE', label: '卫星模式' },
	{ bit: 1n << 14n, name: 'UDP_AUDIO', label: 'UDP 音频' },
	{ bit: 1n << 15n, name: 'REPLAY', label: '场景回放' },
	{ bit: 1n << 16n, name: 'RECORD', label: 'IQ 录制' },
	{ bit: 1n << 17n, name: 'WIDEBAND_SCOPE', label: '宽带频谱' }
];

export function capsOf(...names: string[]): bigint {
	let bits = 0n;
	for (const name of names) {
		const cap = CAPABILITIES.find((c) => c.name === name);
		if (!cap) throw new Error(`unknown capability ${name}`);
		bits |= cap.bit;
	}
	return bits;
}

export function describeCaps(bits: bigint): string {
	const names = CAPABILITIES.filter((c) => (bits & c.bit) !== 0n).map((c) => c.name);
	return names.length ? names.join(' | ') : '(none)';
}
