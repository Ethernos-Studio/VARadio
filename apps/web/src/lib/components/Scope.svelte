<script lang="ts">
	import type { Spectrum } from '../varp/index';

	let {
		spectrum,
		freqHz,
		bandwidthHz,
		ontune,
		onstep
	}: {
		spectrum: Spectrum | null;
		freqHz: number;
		bandwidthHz: number;
		ontune: (hz: number) => void;
		onstep: (deltaHz: number) => void;
	} = $props();

	const ROW_HEIGHT = 2;
	/** dBm range the colour map covers. */
	const FLOOR_DBM = -130;
	const CEILING_DBM = -40;

	let spectrumCanvas = $state<HTMLCanvasElement | null>(null);
	let waterfallCanvas = $state<HTMLCanvasElement | null>(null);
	let hoverHz = $state<number | null>(null);

	function span(): number {
		return spectrum ? spectrum.binCount * spectrum.binWidthHz : 60_000;
	}

	function binDbm(index: number): number {
		if (!spectrum) return FLOOR_DBM;
		const value = spectrum.bins[index] ?? 0;
		return spectrum.baseDbm + value;
	}

	function colour(dbm: number): string {
		const t = Math.max(0, Math.min(1, (dbm - FLOOR_DBM) / (CEILING_DBM - FLOOR_DBM)));
		// Dark blue → cyan → green → amber → white.
		const stops: [number, [number, number, number]][] = [
			[0.0, [6, 10, 18]],
			[0.25, [18, 46, 96]],
			[0.45, [26, 120, 150]],
			[0.65, [70, 190, 120]],
			[0.82, [232, 190, 62]],
			[1.0, [255, 250, 240]]
		];
		let low = stops[0]!;
		let high = stops[stops.length - 1]!;
		for (let i = 0; i < stops.length - 1; i += 1) {
			if (t >= stops[i]![0] && t <= stops[i + 1]![0]) {
				low = stops[i]!;
				high = stops[i + 1]!;
				break;
			}
		}
		const span = high[0] - low[0] || 1;
		const k = (t - low[0]) / span;
		const channel = (index: number) =>
			Math.round(low[1][index]! + (high[1][index]! - low[1][index]!) * k);
		return `rgb(${channel(0)},${channel(1)},${channel(2)})`;
	}

	function drawSpectrum() {
		const canvas = spectrumCanvas;
		if (!canvas) return;
		const dpr = window.devicePixelRatio || 1;
		const width = canvas.clientWidth || 640;
		const height = canvas.clientHeight || 160;
		if (canvas.width !== Math.round(width * dpr)) {
			canvas.width = Math.round(width * dpr);
			canvas.height = Math.round(height * dpr);
		}
		const ctx = canvas.getContext('2d');
		if (!ctx) return;
		ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
		ctx.clearRect(0, 0, width, height);

		if (!spectrum) {
			ctx.fillStyle = '#0b0e13';
			ctx.fillRect(0, 0, width, height);
			return;
		}

		const bins = spectrum.binCount;
		const toY = (dbm: number) =>
			height - Math.max(0, Math.min(1, (dbm - FLOOR_DBM) / (CEILING_DBM - FLOOR_DBM))) * height;

		// Noise floor grid.
		ctx.strokeStyle = 'rgba(255,255,255,0.05)';
		ctx.lineWidth = 1;
		for (let dbm = FLOOR_DBM; dbm <= CEILING_DBM; dbm += 20) {
			const y = Math.round(toY(dbm)) + 0.5;
			ctx.beginPath();
			ctx.moveTo(0, y);
			ctx.lineTo(width, y);
			ctx.stroke();
		}

		// Filled spectrum.
		const gradient = ctx.createLinearGradient(0, 0, 0, height);
		gradient.addColorStop(0, 'rgba(255,176,32,0.55)');
		gradient.addColorStop(0.55, 'rgba(255,176,32,0.16)');
		gradient.addColorStop(1, 'rgba(255,176,32,0.02)');
		ctx.beginPath();
		ctx.moveTo(0, height);
		for (let i = 0; i < bins; i += 1) {
			const x = (i / (bins - 1)) * width;
			ctx.lineTo(x, toY(binDbm(i)));
		}
		ctx.lineTo(width, height);
		ctx.closePath();
		ctx.fillStyle = gradient;
		ctx.fill();

		ctx.beginPath();
		for (let i = 0; i < bins; i += 1) {
			const x = (i / (bins - 1)) * width;
			const y = toY(binDbm(i));
			if (i === 0) ctx.moveTo(x, y);
			else ctx.lineTo(x, y);
		}
		ctx.strokeStyle = 'rgba(255,196,90,0.9)';
		ctx.lineWidth = 1.2;
		ctx.stroke();

		drawTuningOverlay(ctx, width, height);
	}

	function drawTuningOverlay(ctx: CanvasRenderingContext2D, width: number, height: number) {
		if (!spectrum) return;
		const total = span();
		const passbandPx = (bandwidthHz / total) * width;
		const centre = ((freqHz - spectrum.freqStartHz) / total) * width;

		// Passband.
		ctx.fillStyle = 'rgba(74,163,255,0.10)';
		ctx.fillRect(centre - passbandPx / 2, 0, passbandPx, height);
		ctx.strokeStyle = 'rgba(74,163,255,0.55)';
		ctx.lineWidth = 1;
		ctx.strokeRect(
			Math.round(centre - passbandPx / 2) + 0.5,
			0.5,
			Math.max(1, Math.round(passbandPx)),
			height - 1
		);

		// Centre line.
		ctx.strokeStyle = 'rgba(255,255,255,0.75)';
		ctx.beginPath();
		ctx.moveTo(Math.round(centre) + 0.5, 0);
		ctx.lineTo(Math.round(centre) + 0.5, height);
		ctx.stroke();

		// Frequency ticks.
		ctx.fillStyle = 'rgba(160,172,190,0.85)';
		ctx.font = '10px ui-monospace, monospace';
		const ticks = 6;
		for (let i = 0; i <= ticks; i += 1) {
			const hz = spectrum.freqStartHz + (total * i) / ticks;
			const x = (width * i) / ticks;
			const label = (hz / 1e6).toFixed(3);
			ctx.fillText(label, i === 0 ? x + 3 : i === ticks ? x - 30 : x - 15, height - 5);
		}
	}

	function drawWaterfallRow() {
		const canvas = waterfallCanvas;
		if (!canvas || !spectrum) return;
		const dpr = window.devicePixelRatio || 1;
		const width = canvas.clientWidth || 640;
		const height = canvas.clientHeight || 300;
		if (canvas.width !== Math.round(width * dpr)) {
			canvas.width = Math.round(width * dpr);
			canvas.height = Math.round(height * dpr);
		}
		const ctx = canvas.getContext('2d');
		if (!ctx) return;
		ctx.setTransform(1, 0, 0, 1, 0, 0);

		// Scroll the existing image down by one row.
		ctx.globalCompositeOperation = 'copy';
		ctx.drawImage(canvas, 0, ROW_HEIGHT * dpr);
		ctx.globalCompositeOperation = 'source-over';

		ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
		const bins = spectrum.binCount;
		for (let i = 0; i < bins; i += 1) {
			const x = (i / bins) * width;
			ctx.fillStyle = colour(binDbm(i));
			ctx.fillRect(x, 0, width / bins + 1, ROW_HEIGHT);
		}
	}

	$effect(() => {
		// Touch the reactive dependencies explicitly.
		void spectrum;
		void freqHz;
		void bandwidthHz;
		drawSpectrum();
		drawWaterfallRow();
	});

	function hzFromEvent(event: PointerEvent): number | null {		const canvas = spectrumCanvas ?? waterfallCanvas;
		if (!canvas || !spectrum) return null;
		const rect = canvas.getBoundingClientRect();
		const ratio = (event.clientX - rect.left) / rect.width;
		return Math.round(spectrum.freqStartHz + ratio * span());
	}

	function hoverPct(): number {
		if (hoverHz === null || !spectrum) return 0;
		const ratio = ((hoverHz - spectrum.freqStartHz) / span()) * 100;
		return Math.max(0, Math.min(100, ratio));
	}

	function hoverDbm(): number {
		if (hoverHz === null || !spectrum) return FLOOR_DBM;
		const ratio = (hoverHz - spectrum.freqStartHz) / span();
		const index = Math.round(ratio * (spectrum.binCount - 1));
		return Math.round(binDbm(Math.max(0, Math.min(spectrum.binCount - 1, index))));
	}

	function onPointerDown(event: PointerEvent) {
		// Click to tune, and nothing else. The view does not move: a panadapter
		// whose display slides under the cursor as you tune is impossible to aim,
		// because the thing you are pointing at is never where you left it.
		const hz = hzFromEvent(event);
		if (hz !== null) ontune(hz);
	}

	function onPointerMove(event: PointerEvent) {
		hoverHz = hzFromEvent(event);
	}

	function onPointerLeave() {
		hoverHz = null;
	}

	function onWheel(event: WheelEvent) {
		event.preventDefault();
		// 100 Hz per notch, 1 kHz with Shift, 10 Hz with Alt — the three steps a
		// dial would have. The page decides when the display has to move.
		const step = event.shiftKey ? 1000 : event.altKey ? 10 : 100;
		onstep(event.deltaY > 0 ? -step : step);
	}
</script>

<div
	class="scope"
	role="slider"
	tabindex="0"
	aria-label="频谱与瀑布"
	aria-valuemin={spectrum ? spectrum.freqStartHz : 0}
	aria-valuemax={spectrum ? spectrum.freqStartHz + span() : 0}
	aria-valuenow={freqHz}
	onpointerdown={onPointerDown}
	onpointermove={onPointerMove}
	onpointerleave={onPointerLeave}
	onwheel={onWheel}
>
	<canvas bind:this={spectrumCanvas} class="spectrum"></canvas>
	<canvas bind:this={waterfallCanvas} class="waterfall"></canvas>
	{#if hoverHz !== null}
		<span class="readout" style="left: {hoverPct()}%">
			{(hoverHz / 1e6).toFixed(4)}
			{#if spectrum && hoverHz >= spectrum.freqStartHz && hoverHz <= spectrum.freqStartHz + span()}
				<span class="level">{hoverDbm()} dBm</span>
			{/if}
		</span>
	{/if}
	{#if !spectrum}
		<p class="idle">等待频谱…</p>
	{/if}
</div>

<style>
	.scope {
		position: relative;
		background: #06080b;
		border-radius: 8px;
		overflow: hidden;
		border: 1px solid var(--line);
		cursor: crosshair;
		touch-action: none;
	}

	.scope:focus-visible {
		outline: 2px solid var(--accent-dim);
	}

	canvas {
		display: block;
		width: 100%;
	}

	/* Heights live in CSS so a phone gets a shorter scope without the canvas
	   backing store and the drawn size disagreeing. */
	.spectrum {
		height: 160px;
	}

	.waterfall {
		height: 300px;
		border-top: 1px solid var(--line);
	}

	@media (max-width: 720px) {
		.spectrum {
			height: 110px;
		}

		.waterfall {
			height: 190px;
		}
	}

	.idle {
		position: absolute;
		inset: 0;
		display: grid;
		place-items: center;
		margin: 0;
		color: var(--text-faint);
		font-size: 12px;
		pointer-events: none;
	}

	/* The number under the cursor, the way every panadapter does it. */
	.readout {
		position: absolute;
		top: 3px;
		transform: translateX(-50%);
		padding: 1px 5px;
		white-space: nowrap;
		font-family: var(--mono);
		font-size: 10px;
		line-height: 1.4;
		color: #b9c4d2;
		background: rgba(6, 8, 11, 0.82);
		border: 1px solid var(--line);
		pointer-events: none;
	}

	.readout .level {
		margin-left: 6px;
		color: var(--accent);
	}
</style>
