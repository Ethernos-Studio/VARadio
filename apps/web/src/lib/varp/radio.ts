/**
 * VARP sample-plane codec — TypeScript side.
 *
 * Mirrors `crates/varp/src/msg/rig.rs` and `msg/audio.rs`. Field numbers are the
 * wire contract; see `proto/varp.cddl`.
 */

import {
	asBool,
	asNumber,
	asString,
	encodeMap,
	optional,
	required,
	type CborValue
} from './cbor';

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/** Emission modes, matching `varp::Mode`. */
export const MODE = {
	CW: 0,
	USB: 1,
	LSB: 2,
	AM: 3,
	FM: 4,
	FMN: 5,
	RTTY: 6,
	PSK31: 7,
	FT8: 8,
	FT4: 9,
	APRS: 10,
	DV: 11
} as const;

export const MODE_NAMES: Record<number, string> = {
	0: 'CW',
	1: 'USB',
	2: 'LSB',
	3: 'AM',
	4: 'FM',
	5: 'FMN',
	6: 'RTTY',
	7: 'PSK31',
	8: 'FT8',
	9: 'FT4',
	10: 'APRS',
	11: 'DV'
};

export function modeName(mode: number): string {
	return MODE_NAMES[mode] ?? `M${mode}`;
}

/** Partial radio settings. Absent means "leave it alone". */
export interface RigSet {
	rxFreqHz?: number;
	txFreqHz?: number;
	mode?: number;
	filterBwHz?: number;
	agc?: number;
	ritHz?: number;
	xitHz?: number;
	powerW?: number;
	split?: boolean;
	attDb?: number;
	preamp?: boolean;
	nbLevel?: number;
	nrLevel?: number;
	notchHz?: number[];
	squelchPct?: number;
	/** Centre of the band scope in hertz; 0 follows the dial. */
	spectrumCenterHz?: number;
}

/** Authoritative state after the server clamped the request. */
export interface RigState {
	settings: RigSet;
	sMeterDbm: number;
	snrDbX10: number;
	rejection?: string;
	/** F2 layer critical frequency over the operator, hertz. */
	foF2Hz: number;
	/** Highest usable frequency for a 1500 km path, hertz. */
	muf1500Hz: number;
}

export interface Spectrum {
	freqStartHz: number;
	binWidthHz: number;
	binCount: number;
	baseDbm: number;
	/** One decibel per step above `baseDbm`. */
	bins: Uint8Array;
}

export interface Contributor {
	stationId: number;
	callsign: string;
	offsetHz: number;
	levelDbm: number;
	snrDbX10: number;
	mode: number;
	/** Great-circle distance from this station, kilometres. 0 means unknown. */
	distanceKm: number;
}

export interface RxMixInfo {
	contributors: Contributor[];
}

export interface TxMeter {
	pepWX10: number;
	avgWX10: number;
	swrX100: number;
	alcPct: number;
}

export interface RxAudio {
	codec: number;
	sampleRate: number;
	txOrigin: number;
	samples: Int16Array;
}

// ---------------------------------------------------------------------------
// Encoders
// ---------------------------------------------------------------------------

export function encodeRigSet(set: RigSet): Uint8Array {
	const map = new Map<number, CborValue>();
	if (set.rxFreqHz !== undefined) map.set(1, set.rxFreqHz);
	if (set.txFreqHz !== undefined) map.set(2, set.txFreqHz);
	if (set.mode !== undefined) map.set(3, set.mode);
	if (set.filterBwHz !== undefined) map.set(4, set.filterBwHz);
	if (set.agc !== undefined) map.set(5, set.agc);
	if (set.ritHz !== undefined) map.set(6, set.ritHz);
	if (set.xitHz !== undefined) map.set(7, set.xitHz);
	if (set.powerW !== undefined) map.set(8, set.powerW);
	if (set.split !== undefined) map.set(9, set.split);
	if (set.attDb !== undefined) map.set(10, set.attDb);
	if (set.preamp !== undefined) map.set(11, set.preamp);
	if (set.nbLevel !== undefined) map.set(12, set.nbLevel);
	if (set.nrLevel !== undefined) map.set(13, set.nrLevel);
	if (set.notchHz !== undefined) map.set(14, set.notchHz);
	if (set.squelchPct !== undefined) map.set(16, set.squelchPct);
	if (set.spectrumCenterHz !== undefined) map.set(15, set.spectrumCenterHz);
	return encodeMap(map);
}

export function encodePtt(on: boolean, source = 0): Uint8Array {
	const map = new Map<number, CborValue>();
	map.set(1, on);
	map.set(2, source);
	return encodeMap(map);
}

export function encodeStationDefine(
	callsign: string,
	lat: number,
	lon: number,
	antennaId: string
): Uint8Array {
	const map = new Map<number, CborValue>();
	map.set(1, callsign);
	map.set(2, 'general');
	map.set(3, 'IARU-R3');
	map.set(4, Math.round(lat * 10000));
	map.set(5, Math.round(lon * 10000));
	map.set(6, antennaId);
	map.set(7, 100);
	return encodeMap(map);
}

export function encodeBandJoin(band: string): Uint8Array {
	const map = new Map<number, CborValue>();
	map.set(1, band);
	return encodeMap(map);
}

export function encodeTxAudio(samples: Int16Array): Uint8Array {
	const bytes = new Uint8Array(samples.length * 2);
	const view = new DataView(bytes.buffer);
	for (let i = 0; i < samples.length; i += 1) {
		view.setInt16(i * 2, samples[i] ?? 0, true);
	}
	const map = new Map<number, CborValue>();
	map.set(1, 0); // PCM16
	map.set(2, 1); // mono
	map.set(3, 16000);
	map.set(4, samples.length);
	map.set(5, bytes);
	return encodeMap(map);
}

// ---------------------------------------------------------------------------
// Decoders
// ---------------------------------------------------------------------------

function readRigSet(map: Map<number, CborValue>): RigSet {
	const set: RigSet = {};
	const n = (key: number) => {
		const value = map.get(key);
		return value === undefined || value === null ? undefined : asNumber(value, String(key));
	};
	const b = (key: number) => {
		const value = map.get(key);
		return value === undefined || value === null ? undefined : asBool(value, String(key));
	};
	set.rxFreqHz = n(1);
	set.txFreqHz = n(2);
	set.mode = n(3);
	set.filterBwHz = n(4);
	set.agc = n(5);
	set.ritHz = n(6);
	set.xitHz = n(7);
	set.powerW = n(8);
	set.split = b(9);
	set.attDb = n(10);
	set.preamp = b(11);
	set.spectrumCenterHz = typeof map.get(15) === 'number' ? (map.get(15) as number) : undefined;
	set.nbLevel = n(12);
	set.nrLevel = n(13);
	set.squelchPct = n(16);
	return set;
}

export function decodeRigState(map: Map<number, CborValue>): RigState {
	return {
		settings: readRigSet(map),
		sMeterDbm: asNumber(required(map, 100, 's_meter_dbm'), 's_meter_dbm'),
		snrDbX10: asNumber(required(map, 101, 'snr_db_x10'), 'snr_db_x10'),
		rejection: optional(map, 102, (v) => asString(v, 'rejection')),
		foF2Hz: optional(map, 103, (v) => asNumber(v, 'fo_f2_hz')) ?? 0,
		muf1500Hz: optional(map, 104, (v) => asNumber(v, 'muf_1500_hz')) ?? 0
	};
}

export function decodeRxAudio(map: Map<number, CborValue>): RxAudio {
	const data = required(map, 6, 'data') as Uint8Array;
	const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
	const samples = new Int16Array(data.byteLength / 2);
	for (let i = 0; i < samples.length; i += 1) {
		samples[i] = view.getInt16(i * 2, true);
	}
	return {
		codec: asNumber(required(map, 1, 'codec'), 'codec'),
		sampleRate: asNumber(required(map, 3, 'sample_rate'), 'sample_rate'),
		txOrigin: asNumber(required(map, 5, 'tx_origin'), 'tx_origin'),
		samples
	};
}

export function decodeSpectrum(map: Map<number, CborValue>): Spectrum {
	return {
		freqStartHz: asNumber(required(map, 1, 'freq_start_hz'), 'freq_start_hz'),
		binWidthHz: asNumber(required(map, 2, 'bin_width_hz'), 'bin_width_hz'),
		binCount: asNumber(required(map, 3, 'bin_count'), 'bin_count'),
		baseDbm: asNumber(required(map, 4, 'base_dbm'), 'base_dbm'),
		bins: required(map, 5, 'bins') as Uint8Array
	};
}

export function decodeRxMixInfo(map: Map<number, CborValue>): RxMixInfo {
	const raw = map.get(1);
	const contributors: Contributor[] = [];
	if (Array.isArray(raw)) {
		for (const item of raw) {
			const m = item as Map<number, CborValue>;
			contributors.push({
				stationId: asNumber(required(m, 1, 'station_id'), 'station_id'),
				callsign: asString(required(m, 2, 'callsign'), 'callsign'),
				offsetHz: asNumber(required(m, 3, 'offset_hz'), 'offset_hz'),
				levelDbm: asNumber(required(m, 4, 'level_dbm'), 'level_dbm'),
				snrDbX10: asNumber(required(m, 5, 'snr_db_x10'), 'snr_db_x10'),
				mode: asNumber(required(m, 6, 'mode'), 'mode'),
				distanceKm: optional(m, 7, (v) => asNumber(v, 'distance_km')) ?? 0
			});
		}
	}
	return { contributors };
}

export function decodeTxMeter(map: Map<number, CborValue>): TxMeter {
	return {
		pepWX10: asNumber(required(map, 1, 'pep_w_x10'), 'pep_w_x10'),
		avgWX10: asNumber(required(map, 2, 'avg_w_x10'), 'avg_w_x10'),
		swrX100: asNumber(required(map, 3, 'swr_x100'), 'swr_x100'),
		alcPct: asNumber(required(map, 4, 'alc_pct'), 'alc_pct')
	};
}

/** Message types this build has a structured codec for. */
export const IMPLEMENTED_TYPES = new Set<number>([
	0x0101, 0x0102, 0x0103, 0x0104, 0x0105, 0x0106, 0x0107, 0x0108, 0x0201, 0x0202, 0x0203, 0x0204,
	0x0206, 0x0207, 0x0301, 0x0302, 0x0304, 0x0305, 0x0401
]);

/** S-meter rendering, on the IARU scale (S9 = −73 dBm below 30 MHz). */
export function formatSMeter(dbm: number, s9Dbm = -73): string {
	if (!Number.isFinite(dbm) || dbm < s9Dbm - 48) return 'S0';
	const units = 9 + (dbm - s9Dbm) / 6;
	if (units <= 1) return 'S1';
	if (units < 9) return `S${Math.floor(units)}`;
	const over = (units - 9) * 6;
	return over < 1 ? 'S9' : `S9+${Math.round(over)}`;
}
