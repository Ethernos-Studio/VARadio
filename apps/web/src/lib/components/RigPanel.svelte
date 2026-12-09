<script lang="ts">
	import { MODE } from '../varp/index';
	import Section from './Section.svelte';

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
	 * The rig, grouped the way the mockup groups it.
	 *
	 * Three sections, each a header bar with rows under it, and every row built
	 * from the same row system so the control column lines up across sections
	 * rather than within each one.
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

	function unusedStepBand(direction: number) {
		const index = bands.findIndex((b) => b.id === band.id);
		const next = bands[(index + direction + bands.length) % bands.length];
		if (next) onBand(next);
	}

	function stepPower(direction: number) {
		onPower(Math.max(5, Math.min(100, power + direction * 5)));
	}

	const bandwidths: number[] = $derived(mode === MODE.CW ? [500, 800, 1200] : [1800, 2400, 3000]);

	/** Step through the filter list, which is what the mockup's two boxes do. */
	function unusedStepBandwidth(direction: number) {
		const index = bandwidths.indexOf(bandwidth);
		const next = bandwidths[(index + direction + bandwidths.length) % bandwidths.length];
		if (next !== undefined) onBandwidth(next);
	}
	const modes: [string, number][] = [
		['LSB', MODE.LSB],
		['USB', MODE.USB],
		['CW', MODE.CW],
		['FM', -1]
	];
</script>

<Section label="环境">
	<div class="row">
		<span class="lbl">预设</span>
		<div class="ctl">
			<select value={preset} onchange={(e) => onPreset(Number(e.currentTarget.value))}>
				<option value={-1}>自定义</option>
				{#each places as here, index (here.name)}
					<option value={index}>{here.name}</option>
				{/each}
			</select>
		</div>
		<span class="val">{callsign || '—'}</span>
	</div>

	<div class="row">
		<span class="lbl">纬度</span>
		<div class="ctl">
			<input
				type="number"
				step="0.0001"
				min="-90"
				max="90"
				value={latText}
				oninput={(e) => (draftLat = e.currentTarget.value)}
				onchange={commitPosition}
			/>
		</div>
		<button class="spin" onclick={() => onPosition(lat - 0.01, lon)} aria-label="减小">−</button>
		<button class="spin" onclick={() => onPosition(lat + 0.01, lon)} aria-label="增大">+</button>
	</div>

	<div class="row">
		<span class="lbl">经度</span>
		<div class="ctl">
			<input
				type="number"
				step="0.0001"
				min="-180"
				max="180"
				value={lonText}
				oninput={(e) => (draftLon = e.currentTarget.value)}
				onchange={commitPosition}
			/>
		</div>
		<button class="spin" onclick={() => onPosition(lat, lon - 0.01)} aria-label="减小">−</button>
		<button class="spin" onclick={() => onPosition(lat, lon + 0.01)} aria-label="增大">+</button>
	</div>
</Section>

<Section label="模式">
	<div class="row">
		<span class="lbl">波段</span>
		<div class="ctl">
			<select
				value={band.id}
				onchange={(e) => {
					const next = bands.find((b) => b.id === e.currentTarget.value);
					if (next) onBand(next);
				}}
			>
				{#each bands as b (b.id)}
					<option value={b.id}>{b.label}</option>
				{/each}
			</select>
		</div>
	</div>

	<div class="row">
		<span class="lbl"></span>
		<div class="ctl radios">
			{#each modes as [name, value] (name)}
				<button
					class="radio"
					class:on={mode === value}
					disabled={value < 0}
					onclick={() => onMode(value)}
				>
					<i></i>{name}
				</button>
			{/each}
		</div>
	</div>

	<div class="row">
		<span class="lbl">带宽</span>
		<div class="ctl">
			<select
				value={String(bandwidth)}
				onchange={(e) => onBandwidth(Number(e.currentTarget.value))}
			>
				{#each bandwidths as hz (hz)}
					<option value={String(hz)}>{hz >= 1000 ? `${hz / 1000}k` : hz}</option>
				{/each}
			</select>
		</div>
	</div>
</Section>

<Section label="发射">
	<div class="row">
		<span class="lbl">功率</span>
		<div class="ctl">
			<input
				type="range"
				min="5"
				max="100"
				step="5"
				value={power}
				oninput={(e) => onPower(Number(e.currentTarget.value))}
			/>
		</div>
		<span class="val">{power} W</span>
		<button class="spin" onclick={() => stepPower(-1)} aria-label="减小">−</button>
		<button class="spin" onclick={() => stepPower(1)} aria-label="增大">+</button>
	</div>
</Section>

<style>

	.radios {
		display: flex;
		gap: 7px;
		min-width: 0;
		overflow: hidden;
	}

	.radio {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		padding: 0;
		min-height: 0;
		font-size: var(--text-sm);
		color: var(--text-dim);
		background: none;
		border: 0;
	}

	.radio:hover:not(:disabled) {
		color: var(--text);
		background: none;
		border: 0;
	}

	.radio.on {
		color: var(--text);
	}

	.radio i {
		display: block;
		width: 19px;
		height: 19px;
		border: 1px solid var(--line-bright);
		border-radius: 50%;
		background: #1a1a1a;
	}

	.radio.on i {
		border-color: var(--accent);
		background: var(--accent);
		box-shadow: inset 0 0 0 3px #1a1a1a;
	}

	.radio:disabled {
		color: var(--text-faint);
	}

	.spin {
		flex: none;
		width: 18px;
		height: 18px;
		padding: 0;
		min-height: 0;
		font-size: var(--text-sm);
		line-height: 1;
		display: grid;
		place-items: center;
		color: var(--text);
		background: #111111;
		border: 1px solid var(--line-bright);
	}

	.spin:hover:not(:disabled) {
		background: #444444;
		border: 0;
	}
</style>
