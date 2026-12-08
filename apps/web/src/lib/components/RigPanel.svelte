<script lang="ts">
	import { MODE } from '../varp/index';

	interface Band {
		id: string;
		label: string;
		low: number;
		high: number;
		dial: number;
		mode: number;
	}

	interface Place {
		name: string;
		lat: number;
		lon: number;
	}

	/**
	 * The rig: band, mode, bandwidth, power, and where the operator is standing.
	 *
	 * Everything here is a control, which is why it survived the split last: it
	 * has more callbacks than the other three panels together. The QTH box keeps
	 * its own text state and reports a position only when it changes, so typing
	 * a coordinate does not send a message per keystroke.
	 */
	let {
		bands,
		band,
		mode,
		bandwidth,
		power,
		places,
		preset,
		lat,
		lon,
		callsign,
		onBand,
		onMode,
		onBandwidth,
		onPower,
		onPreset,
		onPosition
	}: {
		bands: Band[];
		band: Band;
		mode: number;
		bandwidth: number;
		power: number;
		places: Place[];
		preset: number;
		lat: number;
		lon: number;
		callsign: string;
		onBand: (band: Band) => void;
		onMode: (mode: number) => void;
		onBandwidth: (hz: number) => void;
		onPower: (watts: number) => void;
		onPreset: (index: number) => void;
		onPosition: (lat: number, lon: number) => void;
	} = $props();

	// The fields hold a draft while the operator is typing and show the
	// server's value the rest of the time. Initialising state from a prop
	// captures only the first render — which is why Svelte warns about it, and
	// why a retune that changed the position would never reach the box.
	let draftLat = $state<string | null>(null);
	let draftLon = $state<string | null>(null);
	const latText = $derived(draftLat ?? String(lat));
	const lonText = $derived(draftLon ?? String(lon));

	function commitPosition() {
		const nextLat = Math.max(-90, Math.min(90, Number(latText) || 0));
		const nextLon = Math.max(-180, Math.min(180, Number(lonText) || 0));
		draftLat = null;
		draftLon = null;
		onPosition(nextLat, nextLon);
	}
</script>

<div class="row bands">
	{#each bands as b (b.id)}
		<button class="chip-btn" class:active={b.id === band.id} onclick={() => onBand(b)}>
			{b.label}
		</button>
	{/each}
</div>

<div class="row">
	<span class="caption">模式</span>
	<div class="segmented">
		<button class:active={mode === MODE.LSB} onclick={() => onMode(MODE.LSB)}>LSB</button>
		<button class:active={mode === MODE.USB} onclick={() => onMode(MODE.USB)}>USB</button>
		<button class:active={mode === MODE.CW} onclick={() => onMode(MODE.CW)}>CW</button>
		<button class="disabled" disabled title="M3">FM</button>
	</div>
</div>

<div class="row">
	<span class="caption">带宽</span>
	<div class="segmented">
		{#each mode === MODE.CW ? [500, 800, 1200] : [1800, 2400, 3000] as bw (bw)}
			<button class:active={bandwidth === bw} onclick={() => onBandwidth(bw)}>{bw / 1000}k</button>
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
		oninput={(e) => onPower(Number(e.currentTarget.value))}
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
				value={latText}
				oninput={(e) => (draftLat = e.currentTarget.value)}
				onchange={commitPosition}
			/>
		</label>
		<label>
			<span>经度</span>
			<input
				type="number"
				step="0.0001"
				min="-180"
				max="180"
				value={lonText}
				oninput={(e) => (draftLon = e.currentTarget.value)}
				onchange={commitPosition}
			/>
		</label>
	</div>
</div>

<div class="row">
	<span class="caption">预设</span>
	<select value={preset} onchange={(e) => onPreset(Number(e.currentTarget.value))}>
		<option value={-1}>自定义</option>
		{#each places as here, index (here.name)}
			<option value={index}>{here.name}</option>
		{/each}
	</select>
	<span class="mono value">{callsign || '—'}</span>
</div>

<style>
	.row {
		display: flex;
		align-items: center;
		gap: 8px;
		min-height: 26px;
	}

	.bands {
		display: flex;
		flex-wrap: wrap;
		gap: 4px;
	}

	.caption {
		flex: none;
		width: 34px;
		font-size: var(--text-sm);
		color: var(--text-faint);
	}

	.chip-btn {
		padding: 4px 9px;
		font-family: var(--mono);
		font-size: var(--text-sm);
		color: var(--text-dim);
		background: var(--panel-2);
		border: 1px solid var(--line);
		border-radius: 2px;
		cursor: pointer;
	}

	.chip-btn.active {
		color: var(--bg);
		background: var(--accent);
		border-color: var(--accent);
	}

	.segmented {
		display: grid;
		grid-auto-flow: column;
		grid-auto-columns: 1fr;
		flex: 1;
		gap: 1px;
		background: var(--line);
		border: 1px solid var(--line);
	}

	.segmented button {
		padding: 5px 0;
		font-size: var(--text-md);
		color: var(--text-dim);
		background: var(--panel-2);
		border: 0;
		cursor: pointer;
	}

	.segmented button.active {
		color: var(--bg);
		background: var(--accent);
	}

	.segmented button.disabled {
		color: var(--text-faint);
		cursor: not-allowed;
	}

	.slider {
		flex: 1;
		min-width: 0;
		accent-color: var(--accent);
	}

	.coords {
		display: flex;
		flex: 1;
		gap: 6px;
		min-width: 0;
	}

	.coords label {
		display: flex;
		align-items: center;
		gap: 5px;
		flex: 1;
		min-width: 0;
	}

	.coords span {
		font-size: var(--text-xs);
		color: var(--text-faint);
		flex: none;
	}

	.coords input {
		flex: 1;
		min-width: 0;
		padding: 4px 6px;
		font-family: var(--mono);
		font-size: var(--text-md);
		color: var(--text);
		background: var(--bg);
		border: 1px solid var(--line);
	}

	select {
		flex: 1;
		min-width: 0;
		padding: 5px 6px;
		font-size: var(--text-md);
		color: var(--text);
		background: var(--bg);
		border: 1px solid var(--line);
	}

	.mono {
		font-family: var(--mono);
	}

	.value {
		flex: none;
		font-size: var(--text-md);
		color: var(--text);
	}
</style>
