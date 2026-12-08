/**
 * A CW decoder, so that hearing a signal becomes reading it.
 *
 * Morse is the one mode where the machine can check your work: the signal is
 * either on or off, and the spacing is the message. This watches the
 * demodulated audio, decides when a carrier is present, and measures how long
 * each mark lasted relative to the dot length it has learned.
 *
 * It is deliberately not clever. There is no band-pass filter, no guessing at
 * an unreadable mark, and no character is printed unless it is in the table.
 */

/** Marks and gaps, keyed by what they actually are: dots and dashes. */
const MORSE: Record<string, string> = {
	'.-': 'A', '-...': 'B', '-.-.': 'C', '-..': 'D', '.': 'E', '..-.': 'F',
	'--.': 'G', '....': 'H', '..': 'I', '.---': 'J', '-.-': 'K', '.-..': 'L',
	'--': 'M', '-.': 'N', '---': 'O', '.--.': 'P', '--.-': 'Q', '.-.': 'R',
	'...': 'S', '-': 'T', '..-': 'U', '...-': 'V', '.--': 'W', '-..-': 'X',
	'-.--': 'Y', '--..': 'Z',
	'-----': '0', '.----': '1', '..---': '2', '...--': '3', '....-': '4',
	'.....': '5', '-....': '6', '--...': '7', '---..': '8', '----.': '9',
	'..--..': '?', '-..-.': '/', '-.--.': '(', '-.--.-': ')'
};

/** Samples per second in the audio path. */
const RATE = 16_000;

/**
 * Audio frequencies the decoder listens to.
 *
 * The pitch of the note is whatever the operator's offset makes it, so the
 * decoder sweeps the range a CW filter passes rather than assuming one value.
 */
const BINS = Array.from({ length: 13 }, (_, i) => 350 + i * 50);

export class CwDecoder {
	/** Decoded text, oldest first. Kept until the operator clears it. */
	text = '';

	/** Length of one unit in samples, learned from what is being heard. */
	private dot = RATE / 12;
	/** Lengths of the marks in the character being assembled. */
	private runs: number[] = [];
	private level = 0;
	private noise = 0;
	private keyed = false;
	private runStart = 0;
	private samples = 0;
	private flushed = true;

	/** Forget everything. */
	reset(): void {
		this.text = '';
		this.runs = [];
		this.keyed = false;
		this.runStart = 0;
		this.dot = RATE / 12;
		this.flushed = true;
	}

	/** Feed one block of demodulated audio. */
	push(block: Int16Array): void {
		// Measure the energy *in the note*, not across the band: a voice has
		// plenty of energy at any audio frequency, it is simply not steady there.
		let tone = 0;
		for (let i = 0; i < BINS.length; i += 1) {
			const omega = (2 * Math.PI * BINS[i]!) / RATE;
			const coeff = 2 * Math.cos(omega);
			let s1 = 0;
			let s2 = 0;
			for (let k = 0; k < block.length; k += 1) {
				const s0 = block[k]! + coeff * s1 - s2;
				s2 = s1;
				s1 = s0;
			}
			const power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
			const level = (2 * Math.sqrt(Math.max(0, power))) / Math.max(1, block.length);
			if (level > tone) tone = level;
		}

		// A noise floor is the minimum of what has been heard, never the average:
		// learning from the average means the signal is learned as noise, the
		// threshold rises above it, and the decoder goes permanently deaf.
		this.noise =
			tone < this.noise ? this.noise * 0.7 + tone * 0.3 : this.noise * 0.9995 + tone * 0.0005;
		const on = tone > Math.max(this.noise * 3.0, 500);

		this.samples += block.length;
		if (on !== this.keyed) {
			const run = this.samples - this.runStart;
			if (this.keyed) {
				this.endMark(run);
				this.flushed = false;
			} else if (run > this.dot * 0.2 && run < this.dot * 4) {
				// The shortest gap is one unit, and that is where the unit has to
				// come from. Learning it from marks alone cannot work: at five
				// words a minute the shortest mark is several times the initial
				// guess, and every element is then read as a whole character.
				// Converge in both directions, capped at three units so a letter
				// gap cannot drag the estimate. A one-way minimum never learns a
				// slower fist at all, because the guess starts too short.
				this.dot = this.dot * 0.6 + Math.min(run, this.dot * 3) * 0.4;
			}
			this.runStart = this.samples;
			this.keyed = on;
		}

		// A character is finished by silence, not by the next character. Waiting
		// for the next mark means the last thing anybody sends is never printed.
		if (!this.keyed && !this.flushed) {
			const silent = this.samples - this.runStart;
			// Two elements are needed before a short gap means "the character
			// ended": during the first element the unit estimate is still wrong,
			// and flushing on that first gap breaks C into T. A long silence
			// still ends a single-letter character.
			const confident = this.runs.length >= 2;
			if (silent > (confident ? this.dot * 1.8 : this.dot * 4)) {
				this.flush();
				this.flushed = true;
			}
		}

		// A word space is decided after the character is closed, so it cannot be
		// gated on "not yet flushed" — by the time the silence is long enough,
		// the character has already gone out.
		if (!this.keyed && this.flushed && this.text.length > 0 && !this.text.endsWith(' ')) {
			if (this.samples - this.runStart > this.dot * 6) this.text += ' ';
		}

		this.level = tone;
	}

	/** Level of the strongest tone in the last block, in audio units. */
	get tone(): number {
		return this.level;
	}

	/** Everything decoded since the last reset. */
	get decoded(): string {
		return this.text;
	}

	private endMark(length: number): void {
		// A blip shorter than half a dot is a click, not a mark.
		if (length < this.dot * 0.4) return;
		// Store the length, not the symbol. The dot length is still being
		// learned during the first few elements, and a symbol decided then
		// cannot be taken back; a length can be read again once it is known.
		this.runs.push(length);
	}

	private flush(): void {
		if (this.runs.length === 0) return;
		const symbols = this.runs
			.map((length) => (length <= this.dot * 2 ? '.' : '-'))
			.join('');
		this.runs = [];

		// Take the longest valid prefix and keep the remainder. Holding a paddle
		// sends marks separated by one unit, which is inside a character by
		// definition, so no boundary arrives and nothing would ever print.
		let remaining = symbols;
		while (remaining.length > 0) {
			let take = Math.min(remaining.length, 7);
			while (take > 0 && !MORSE[remaining.slice(0, take)]) take -= 1;
			if (take === 0) {
				remaining = remaining.slice(1);
				continue;
			}
			this.text += MORSE[remaining.slice(0, take)];
			remaining = remaining.slice(take);
		}
	}
}

/** Reverse of the table, for sending rather than copying. */
const TO_MORSE: Record<string, string> = Object.fromEntries(
	Object.entries(MORSE).map(([code, letter]) => [letter, code])
);

/**
 * Turn text into a keying pattern, one entry per element.
 *
 * Units, not milliseconds: the caller decides how long a unit is, because the
 * speed belongs to the operator and the proportions belong to Morse.
 */
export function encodeMorse(text: string): { units: number; keyed: boolean }[] {
	const out: { units: number; keyed: boolean }[] = [];
	for (const raw of text.toUpperCase()) {
		if (raw === ' ') {
			out.push({ units: 7, keyed: false });
			continue;
		}
		const code = TO_MORSE[raw];
		if (!code) continue;
		for (let i = 0; i < code.length; i += 1) {
			out.push({ units: code[i] === '.' ? 1 : 3, keyed: true });
			out.push({ units: 1, keyed: false });
		}
		// The last gap of a character is three units, not one.
		out[out.length - 1] = { units: 3, keyed: false };
	}
	return out;
}