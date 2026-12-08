/**
 * A CW decoder, so that hearing a signal becomes reading it.
 *
 * Morse is the one mode where the machine can check your work: the signal is
 * either on or off, and the spacing is the message. This watches the
 * demodulated audio, decides when a carrier is present, measures how long it
 * lasted relative to the current dot length, and prints the letter.
 *
 * It is deliberately not clever. There is no band-pass filter and no automatic
 * threshold learning beyond a running noise floor, because a decoder that
 * guesses hides exactly the mistakes an operator needs to see.
 */

const MORSE: Record<string, string> = {
	dotdash: 'A',
	'-dotdotdot': 'B',
	'-dot-dot': 'C',
	'-dotdot': 'D',
	dot: 'E',
	dotdotdashdot: 'F',
	'dashdashdot': 'G',
	'dotdotdotdot': 'H',
	dotdot: 'I',
	dotdashdashdash: 'J',
	dashdotdash: 'K',
	dotdashdotdot: 'L',
	dashdash: 'M',
	dashdot: 'N',
	dashdashdash: 'O',
	dotdashdashdot: 'P',
	dashdashdotdash: 'Q',
	dotdashdot: 'R',
	dotdotdot: 'S',
	dash: 'T',
	dotdotdash: 'U',
	dotdotdotdash: 'V',
	dotdashdash: 'W',
	dashdotdotdash: 'X',
	dashdotdashdash: 'Y',
	dashdashdotdot: 'Z',
	dashdashdashdashdash: '0',
	dotdashdashdashdash: '1',
	dotdotdashdashdash: '2',
	dotdotdotdashdash: '3',
	dotdotdotdotdash: '4',
	dotdotdotdotdot: '5',
	dashdotdotdotdot: '6',
	dashdashdotdotdot: '7',
	dashdashdashdotdot: '8',
	dashdashdashdashdot: '9',
	dotdashdotdashdotdot: '?',
	dashdotdotdashdot: '/',
	dashdotdashdashdotdash: '(',
	dashdotdashdotdash: ')'
};

/** Samples per second in the audio path. */
const RATE = 16_000;

/**
 * Audio frequencies the decoder listens to.
 *
 * The operator's offset decides the pitch of the note, so the decoder sweeps the
 * range a CW filter can pass rather than assuming one value.
 */
const BINS = Array.from({ length: 13 }, (_, i) => 350 + i * 50);

export class CwDecoder {
	/** Decoded text, newest last. */
	text = '';
	/** Current dot length in samples, adapted from what is being heard. */
	private dot = RATE / 12;
	private level = 0;
	private noise = 0;
	private keyed = false;
	private runStart = 0;
	private samples = 0;
	private marks = '';
	private flushed = true;

	/** Forget everything, e.g. on a retune. */
	reset(): void {
		this.text = '';
		this.marks = '';
		this.keyed = false;
		this.runStart = 0;
		this.dot = RATE / 12;
	}

	/** Feed one block of demodulated audio. */
	push(block: Int16Array): void {
		// Measure the energy *in the note*, not across the band.
		//
		// Broadband RMS cannot tell a CW carrier from speech: a voice has plenty
		// of energy at any given audio frequency, it just is not steady there.
		// Feeding the beacon to a broadband detector produced marks at random.
		//
		// The note is wherever the operator's offset puts it, not wherever this
		// code would like it to be — a fixed bin at seven hundred hertz missed
		// every signal tuned to a different pitch. So the band the receiver can
		// pass is swept and the strongest steady tone is taken.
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

		// The noise floor follows the quiet, and only the quiet.
		//
		// It used to learn from every block that was not keyed, which is a trap:
		// once the threshold is a little too high the detector never keys, so
		// every block counts as "quiet", so the signal itself is learned as
		// noise, so the threshold rises further. That loop ends with a strong
		// tone on the meter and nothing on the screen. A noise floor is the
		// *minimum* of what has been heard, never the average.
		this.noise =
			tone < this.noise
				? this.noise * 0.7 + tone * 0.3
				: this.noise * 0.9995 + tone * 0.0005;
		// A signal has to stand clear of that floor to be a mark.
		const threshold = Math.max(this.noise * 3.0, 500);
		const on = tone > threshold;

		this.samples += block.length;
		if (on !== this.keyed) {
			if (this.keyed) {
				this.endMark(this.samples - this.runStart);
				this.flushed = false;
			}
			this.runStart = this.samples;
			this.keyed = on;
		}

		// A character is finished by silence, not by the next character.*
		// Waiting for the next mark means the last thing anybody sends is
		// never printed, which reads exactly like a decoder that does nothing.
		if (!this.keyed && !this.flushed) {
			const silent = this.samples - this.runStart;
			if (silent > this.dot * 1.8) {
				this.flush();
				this.flushed = true;
				if (silent > this.dot * 6 && !this.text.endsWith(' ')) this.text += ' ';
			}
		}
		this.level = tone;
	}

	/** Signal level, 0..1, for a meter. */
	get strength(): number {
		return Math.min(1, this.level / 6000);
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
		// Shorter than a dot and a half is a dot; longer is a dash. The dot
		// length tracks what is actually being sent, so a slow fist still reads.
		const dot = length <= this.dot * 2 ? '.' : '-';
		if (dot === '.') this.dot = this.dot * 0.9 + length * 0.1;
		else this.dot = this.dot * 0.98 + (length / 3) * 0.02;
		this.marks += dot;
	}

	private endGapUnused(length: number): void {
		// A gap of three dots is the space between letters; seven is a word.
		if (length > this.dot * 6) {
			this.flush();
			this.text += ' ';
		} else if (length > this.dot * 1.8) {
			// Slightly under three units: a real fist at speed is rarely dead
			// on the standard, and waiting for a textbook gap loses characters.
			this.flush();
		}

	}

	private flush(): void {
		if (!this.marks) return;
		// Take the longest valid prefix and keep the remainder.
		//
		// Holding a paddle sends a continuous stream of marks separated by one
		// unit — which is *inside* a character, by definition, so no character
		// boundary ever arrives and nothing is ever printed. Dropping the whole
		// buffer when it grew past seven marks made that permanent silence. The
		// longest prefix that is a real character is emitted and the rest is
		// carried forward.
		let take = Math.min(this.marks.length, 7);
		while (take > 0 && !MORSE[this.marks.slice(0, take)]) take -= 1;
		if (take === 0) {
			this.marks = this.marks.slice(1);
			return;
		}
		this.text += MORSE[this.marks.slice(0, take)];
		this.marks = this.marks.slice(take);
	}
}
