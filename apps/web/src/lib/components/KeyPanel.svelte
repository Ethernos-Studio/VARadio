<script lang="ts">
	import { encodeMorse } from '../cw';

	/**
	 * The CW key: three ways to send, one panel.
	 *
	 * Manual is a straight key — the carrier follows the button. Paddle is an
	 * automatic keyer: one press sends one whole element, which is what a press
	 * means on a real paddle, and holding repeats it. Automatic takes text and
	 * sends it, for when copying while sending is too much at once.
	 *
	 * The keying is generated here as an envelope and handed out one 20 ms block
	 * at a time, so the timing is decided locally at the sample level rather than
	 * by how the network delivers a stream of key-up and key-down.
	 */
	let {
		enabled,
		transmitting,
		send,
		sidetone,
		keyOn,
		keyOff,
		sendText: sendTextFrame
	}: {
		enabled: boolean;
		transmitting: boolean;
		/** Hand one 20 ms block of envelope to the transmitter. */
		send: (block: Int16Array) => void;
		/** The operator's own note, in their own ears. */
		sidetone: (on: boolean) => void;
		keyOn: () => void;
		keyOff: () => void;
		sendText: (text: string) => void;
	} = $props();

	type Mode = 'manual' | 'paddle' | 'text';
	let mode = $state<Mode>('paddle');
	let wpm = $state(15);
	let out = $state('');
	let timer: ReturnType<typeof setInterval> | null = null;
	/** Elements waiting to be sent, in units, alternating keyed and open. */
	let queue: { units: number; keyed: boolean }[] = [];
	let remaining = 0;
	let keyed = false;

	/** One unit, in 20 ms blocks. */
	function unitBlocks(): number {
		// 1200/WPM milliseconds per unit; 20 ms per block.
		return Math.max(1, Math.round(1200 / Math.max(5, wpm) / 20));
	}

	/** Start emitting the queue, one block every 20 ms. */
	function run() {
		if (timer !== null) return;
		keyOn();
		radio(true);
		timer = setInterval(() => {
			const block = new Int16Array(320);
			if (keyed) block.fill(20_000);
			send(block);

			remaining -= 1;
			if (remaining > 0) return;
			if (queue.length === 0) {
				stop();
				return;
			}
			const next = queue.shift()!;
			keyed = next.keyed;
			remaining = next.units * unitBlocks();
			radio(keyed);
		}, 20);
	}

	function stop() {
		if (timer !== null) {
			clearInterval(timer);
			timer = null;
		}
		queue = [];
		keyed = false;
		radio(false);
		// Tell the transmitter the key is open now, not when the queue drains.
		send(new Int16Array(320));
		keyOff();
	}

	function radio(on: boolean) {
		sidetone(on);
	}

	/** One whole element: a press is a dot, a hold is a dash. */
	function press(kind: 'dit' | 'dah') {
		if (!enabled || mode !== 'paddle') return;
		if (timer === null) {
			// Nothing in flight: this press is one element and its gap.
			keyed = true;
			remaining = (kind === 'dit' ? 1 : 3) * unitBlocks();
			queue = [];
			run();
			// Repeat while held.
			queue = [
				{ units: 1, keyed: false },
				{ units: kind === 'dit' ? 1 : 3, keyed: true }
			];
			return;
		}
		// Already sending: append the opposite element, as a paddle does.
		queue.push({ units: 1, keyed: false }, { units: kind === 'dit' ? 1 : 3, keyed: true });
	}

	function manual(down: boolean) {
		if (!enabled || mode !== 'manual') return;
		if (down) {
			if (timer !== null) return;
			keyed = true;
			remaining = 1e9;
			queue = [];
			run();
		} else {
			stop();
		}
	}

	function sendTyped() {
		if (!enabled || mode !== 'text' || out.trim() === '') return;
		const pattern = encodeMorse(out.trim());
		if (pattern.length === 0) return;
		queue = pattern.slice(1);
		keyed = pattern[0]!.keyed;
		remaining = pattern[0]!.units * unitBlocks();
		sendTextFrame(out.trim());
		out = '';
		run();
	}

	function onKey(event: KeyboardEvent) {
		if (!enabled || event.repeat) return;
		if (event.target instanceof HTMLInputElement) return;
		if (event.code === 'Space') {
			event.preventDefault();
			manual(true);
		} else if (event.key === '.') {
			event.preventDefault();
			press('dit');
		} else if (event.key === '-') {
			event.preventDefault();
			press('dah');
		}
	}

	function onKeyUpEvent(event: KeyboardEvent) {
		if (event.code === 'Space') manual(false);
	}
</script>

<svelte:window onkeydown={onKey} onkeyup={onKeyUpEvent} />

<div class="modes">
	{#each [['manual', '手动'], ['paddle', '双键'], ['text', '自动']] as [id, label] (id)}
		<button class:active={mode === id} onclick={() => (mode = id as Mode)}>{label}</button>
	{/each}
</div>

{#if mode === 'manual'}
	<button
		class="key"
		class:live={transmitting}
		onpointerdown={(e) => {
			e.preventDefault();
			manual(true);
		}}
		onpointerup={() => manual(false)}
		onpointerleave={() => manual(false)}
		disabled={!enabled}
	>
		{transmitting ? '发报中' : '按住发报'}<small>空格</small>
	</button>
{:else if mode === 'paddle'}
	<div class="paddles">
		<button
			class="paddle"
			class:live={transmitting}
			onpointerdown={(e) => {
				e.preventDefault();
				press('dit');
			}}
			onpointerup={() => {}}
			onpointerleave={() => {}}
			disabled={!enabled}
		>
			<b>·</b><small>点 · <kbd>.</kbd></small>
		</button>
		<button
			class="paddle"
			class:live={transmitting}
			onpointerdown={(e) => {
				e.preventDefault();
				press('dah');
			}}
			onpointerup={() => {}}
			onpointerleave={() => {}}
			disabled={!enabled}
		>
			<b>—</b><small>划 · <kbd>-</kbd></small>
		</button>
	</div>
{:else}
	<div class="text">
		<input
			type="text"
			placeholder="报文，回车发送"
			bind:value={out}
			onkeydown={(e) => {
				if (e.key === 'Enter') {
					e.preventDefault();
					sendTyped();
				}
			}}
		/>
		<button onclick={sendTyped} disabled={!enabled}>发送</button>
	</div>
{/if}

<div class="speed">
	<span>速度</span>
	<input type="range" min="5" max="30" value={wpm} oninput={(e) => (wpm = Number(e.currentTarget.value))} />
	<span class="num">{wpm}</span>
	<span class="unit">WPM</span>
</div>

<style>
	/* Flat, dense, no decoration. The panel is a tool, and a tool that glows is
	   a toy. */
	.modes {
		display: grid;
		grid-template-columns: repeat(3, 1fr);
		gap: 1px;
		background: var(--line);
		border: 1px solid var(--line);
	}

	.modes button {
		padding: 6px 0;
		font-size: var(--text-md);
		color: var(--text-dim);
		background: var(--panel);
		border: 0;
		cursor: pointer;
	}

	.modes button.active {
		color: var(--bg);
		background: var(--accent);
	}

	.paddles {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 1px;
		background: var(--line);
		border: 1px solid var(--line);
	}

	.paddle,
	.key {
		display: flex;
		align-items: baseline;
		justify-content: center;
		gap: 8px;
		padding: 14px;
		font-family: var(--mono);
		font-size: var(--text-xl);
		color: var(--accent);
		background: var(--panel);
		border: 0;
		cursor: pointer;
		touch-action: none;
		user-select: none;
	}

	.key {
		width: 100%;
		font-size: var(--text-md);
		color: var(--text);
	}

	.paddle small,
	.key small {
		font-family: var(--sans);
		font-size: var(--text-xs);
		color: var(--text-faint);
	}

	.paddle.live,
	.key.live {
		color: var(--bad);
		background: var(--panel-2);
	}

	.text {
		display: flex;
		gap: 6px;
	}

	.text input {
		flex: 1;
		min-width: 0;
		padding: 7px 8px;
		font-family: var(--mono);
		font-size: var(--text-md);
		color: var(--text);
		background: var(--bg);
		border: 1px solid var(--line);
	}

	.text button {
		padding: 0 12px;
		font-size: var(--text-md);
		color: var(--text);
		background: var(--panel-2);
		border: 1px solid var(--line-bright);
		cursor: pointer;
	}

	.speed {
		display: flex;
		align-items: center;
		gap: 6px;
		font-size: var(--text-sm);
		color: var(--text-faint);
	}

	.speed input {
		flex: 1;
		min-width: 0;
	}

	.speed .num {
		font-family: var(--mono);
		color: var(--text);
	}

	.speed .unit {
		font-size: var(--text-xs);
	}

	kbd {
		font-family: var(--mono);
		font-size: var(--text-xs);
		padding: 0 2px;
		border: 1px solid var(--line-bright);
	}
</style>
