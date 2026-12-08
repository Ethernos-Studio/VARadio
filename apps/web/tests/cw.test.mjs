/**
 * Tests for the CW encoder and decoder.
 *
 * Run with the bundled Node:
 *
 *     node --experimental-strip-types apps/web/tests/cw.test.mjs
 *
 * No test framework on purpose. The web app has no runner configured and adding
 * one to check two pure functions is a dependency, a config file and a build
 * step; this is a script that exits non-zero when something is wrong, which is
 * all a test runner is. It runs in CI the same way.
 */

import { CwDecoder, encodeMorse } from '../src/lib/cw.ts';

const RATE = 16_000;
let failures = 0;

function check(name, ok, detail) {
	if (ok) {
		console.log(`  ok   ${name}`);
	} else {
		failures += 1;
		console.log(`  FAIL ${name}${detail ? ` — ${detail}` : ''}`);
	}
}

/** Feed a keying pattern to a decoder at a given speed and return the text. */
function decode(pattern, wpm) {
	const unit = Math.round((1200 / wpm) * (RATE / 1000) / 320) * 320;
	const blocks = (samples) => Math.max(1, Math.round(samples / 320));
	let phase = 0;
	const silent = () => new Int16Array(320);
	const tone = () => {
		const block = new Int16Array(320);
		for (let k = 0; k < 320; k += 1) {
			block[k] = Math.round(8000 * Math.sin(phase));
			phase += (2 * Math.PI * 700) / RATE;
		}
		return block;
	};

	const decoder = new CwDecoder();
	for (let i = 0; i < 40; i += 1) decoder.push(silent());
	for (const step of pattern) {
		const n = blocks(step.units * unit);
		for (let i = 0; i < n; i += 1) decoder.push(step.keyed ? tone() : silent());
	}
	for (let i = 0; i < 40; i += 1) decoder.push(silent());
	return decoder.decoded.trim();
}

console.log('encodeMorse');

const empty = encodeMorse('');
check('empty text produces no elements', empty.length === 0);

const e = encodeMorse('E');
check('E is one keyed unit and one gap', e.length === 2 && e[0].units === 1 && e[0].keyed);

const t = encodeMorse('T');
check('T is three keyed units', t[0].units === 3 && t[0].keyed);

const c = encodeMorse('C');
check(
	'C is dash dot dash dot',
	c
		.filter((s) => s.keyed)
		.map((s) => s.units)
		.join(',') === '3,1,3,1',
	c.map((s) => `${s.keyed ? '#' : '.'}${s.units}`).join(' ')
);

const cq = encodeMorse('CQ');
const letters = cq.filter((s, i) => i > 0 && !cq[i - 1].keyed).length;
check('CQ contains two characters', letters >= 2);

const space = encodeMorse('A B');
check('a space becomes a seven unit gap', space.some((s) => !s.keyed && s.units === 7));

const lower = encodeMorse('cq');
check('lower case encodes the same as upper', JSON.stringify(lower) === JSON.stringify(cq));

check('punctuation is encoded', encodeMorse('?').length > 0);
check('unknown characters are dropped', encodeMorse('~').length === 0);

console.log('round trip at three speeds');

for (const wpm of [5, 12, 20]) {
	const text = decode(encodeMorse('CQ'), wpm);
	check(`CQ at ${wpm} wpm decodes`, text === 'CQ', `got ${JSON.stringify(text)}`);
}

for (const wpm of [8, 15]) {
	const text = decode(encodeMorse('E T'), wpm);
	check(`"E T" at ${wpm} wpm decodes`, text.replace(/\s+/g, ' ').trim() === 'E T', `got ${JSON.stringify(text)}`);
}

console.log('the decoder stays quiet when there is nothing to decode');

{
	// Silence.
	const decoder = new CwDecoder();
	for (let i = 0; i < 200; i += 1) decoder.push(new Int16Array(320));
	check('silence decodes to nothing', decoder.decoded === '');
	check('silence measures no tone', decoder.tone < 500, `tone ${decoder.tone}`);
}

{
	// Noise at full scale: no steady note, so no characters.
	const decoder = new CwDecoder();
	for (let i = 0; i < 400; i += 1) {
		const block = new Int16Array(320);
		for (let k = 0; k < 320; k += 1) block[k] = Math.round((Math.random() * 2 - 1) * 12000);
		decoder.push(block);
	}
	check('noise decodes to nothing', decoder.decoded === '', `got ${JSON.stringify(decoder.decoded)}`);
}

{
	// A voice: a tone that wanders, which is what speech does at any one bin.
	const decoder = new CwDecoder();
	for (let i = 0; i < 400; i += 1) {
		const block = new Int16Array(320);
		const hz = 400 + Math.floor(Math.random() * 500);
		for (let k = 0; k < 320; k += 1) {
			block[k] = Math.round(9000 * Math.sin((2 * Math.PI * hz * (i * 320 + k)) / 16000));
		}
		decoder.push(block);
	}
	check('a wandering tone produces few or no characters', decoder.decoded.length <= 2, `got ${JSON.stringify(decoder.decoded)}`);
}

console.log('the decoder keeps what it decoded');

{
	const decoder = new CwDecoder();
	const pattern = encodeMorse('CQ CQ');
	const unit = Math.round((1200 / 12) * (RATE / 1000) / 320) * 320;
	let phase = 0;
	const silent = () => new Int16Array(320);
	const tone = () => {
		const block = new Int16Array(320);
		for (let k = 0; k < 320; k += 1) {
			block[k] = Math.round(8000 * Math.sin(phase));
			phase += (2 * Math.PI * 700) / RATE;
		}
		return block;
	};
	for (let i = 0; i < 40; i += 1) decoder.push(silent());
	for (const step of pattern) {
		const n = Math.max(1, Math.round((step.units * unit) / 320));
		for (let i = 0; i < n; i += 1) decoder.push(step.keyed ? tone() : silent());
	}
	for (let i = 0; i < 40; i += 1) decoder.push(silent());
	check('a long over is not truncated', decoder.decoded.trim().length >= 4, `got ${JSON.stringify(decoder.decoded)}`);
	decoder.reset();
	check('reset clears it', decoder.decoded === '');
}

console.log('');
if (failures > 0) {
	console.log(`${failures} failure${failures === 1 ? '' : 's'}`);
	process.exit(1);
}
console.log('all CW tests passed');
