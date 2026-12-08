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
	 * The rig, as rows.
	 *
	 * Every control is a row of the same height with a label of the same width,
	 * so the column of controls lines up and can be read down rather than
	 * scanned. Nothing here decides its own spacing; the row system in app.css
	 * does.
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

	/** The band cycle, so the band is a row of the same shape as everything else. */
	function stepBand(direction: number) {
		const index = bands.findIndex((b) => b.id === band.id);
		const next = bands[(index + direction + bands.length) % bands.length];
		if (next) onBand(next);
	}

	function stepPower(direction: number) {
		onPower(Math.max(5, Math.min(100, power + direction * 5)));
	}

	const bandwidths: number[] = $derived(mode === MODE.CW ? [500, 800, 1200] : [1800, 2400, 3000]);
</script>

<div class="row">
	<span class="lbl">波段</span>
	<span class="ctl mono band">{band.label}</span>
	<button class="spin" onclick={() => stepBand(-1)} aria-label="上一个波段">−</button>
	<button class="spin" onclick={() => stepBand(1)} aria-label="下一个波段">+</button>
</div>

<div class="row">
	<span class="lbl">模式</span>
	<div class="ctl radios">
		{#each ([['LSB', MODE.LSB], ['USB', MODE.USB], ['CW', MODE.CW], ['FM', -1]] as [string, number][]) as [name, value] (name)}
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
	<span class="ctl mono">{bandwidth >= 1000 ? `${bandwidth / 1000}k` : bandwidth}</span>
	<button class="spin" onclick={() => onBandwidth(bandwidths[(bandwidths.indexOf(bandwidth) + 1) % bandwidths.length] ?? 2400)} aria-label="切换带宽">±</button>
</div>

<div class="row">
	<span class="lbl">功率</span>
	<input
		class="ctl range"
		type="range"
		min="5"
		max="100"
		step="5"
		value={power}
		oninput={(e) => onPower(Number(e.currentTarget.value))}
	/>
	<span class="val">{power} W</span>
	<button class="spin" onclick={() => stepPower(-1)} aria-label="减小功率">−</button>
	<button class="spin" onclick={() => stepPower(1)} aria-label="增大功率">+</button>
</div>

<div class="row">
	<span class="lbl">预设</span>
	<select class="ctl" value={preset} onchange={(e) => onPreset(Number(e.currentTarget.value))}>
		<option value={-1}>自定义</option>
		{#each places as here, index (here.name)}
			<option value={index}>{here.name}</option>
		{/each}
	</select>
	<span class="val">{callsign || '—'}</span>
</div>

<div class="row">
	<span class="lbl">纬度</span>
	<input
		class="ctl mono"
		type="number"
		step="0.0001"
		min="-90"
		max="90"
		value={latText}
		oninput={(e) => (draftLat = e.currentTarget.value)}
		onchange={commitPosition}
	/>
</div>

<div class="row">
	<span class="lbl">经度</span>
	<input
		class="ctl mono"
		type="number"
		step="0.0001"
		min="-180"
		max="180"
		value={lonText}
		oninput={(e) => (draftLon = e.currentTarget.value)}
		onchange={commitPosition}
	/>
</div>

<style>
	/* Nothing in here sets a height, a gap or a padding: the row system owns
	   those, and a panel that overrides them is how the column stopped lining
	   up in the first place. Only the shapes of the controls are decided here. */

	.band {
		font-size: var(--text-sm);
		color: var(--text);
	}

	.radios {
		display: flex;
		gap: 9px;
		align-items: center;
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
	}

	.radio.on {
		color: var(--text);
	}

	.radio i {
		display: block;
		width: 9px;
		height: 9px;
		border: 1px solid var(--line-bright);
		border-radius: 50%;
		background: #1a1a1a;
	}

	.radio.on i {
		border-color: var(--accent);
		background: var(--accent);
		box-shadow: inset 0 0 0 2px #1a1a1a;
	}

	.radio:disabled {
		color: var(--text-faint);
	}

	.spin {
		flex: none;
		width: 20px;
		height: 18px;
		padding: 0;
		min-height: 0;
		font-size: var(--text-sm);
		line-height: 1;
		display: grid;
		place-items: center;
		background: var(--panel-2);
		border: 1px solid var(--line-bright);
	}

	.range {
		min-height: 0;
		height: 16px;
	}

	.mono {
		font-family: var(--mono);
	}

	select.ctl,
	input.ctl {
		font-size: var(--text-sm);
		background: #1a1a1a;
	}
</style>
