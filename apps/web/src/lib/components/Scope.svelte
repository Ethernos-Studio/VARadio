<script lang="ts">
	import { untrack } from 'svelte';
	import type { Spectrum } from '../varp/index';

	let {
		spectrum,
		freqHz,
		bandwidthHz,
		bandPlan,
		ontune,
		ontunedrag,
		onstep,
		onbandwidth
	}: {
		spectrum: Spectrum | null;
		freqHz: number;
		bandwidthHz: number;
		/** Regulatory sub-bands to mark on the scale. */
		bandPlan: { low: number; high: number; kind: string; label: string }[];
		ontune: (hz: number) => void;
		ontunedrag: (hz: number) => void;
		onstep: (deltaHz: number) => void;
		onbandwidth: (hz: number) => void;
	} = $props();

	const ROW_HEIGHT = 2;
	/** Height of the frequency ruler, which is not part of the split. */
	const RULER_PX = 22;
	/** dBm range the colour map covers. */
	const FLOOR_DBM = -130;
	const CEILING_DBM = -40;

	let spectrumCanvas = $state<HTMLCanvasElement | null>(null);
	/**
	 * Spectrum share of the display. The waterfall gets the rest, which is what
	 * the mockup draws: the history is the larger half, and the divider moves.
	 */
	let split = $state(0.38);
	let dividerDrag = false;

	function setSplit(value: number) {
		split = Math.max(0.08, Math.min(0.92, value));
		try {
			localStorage.setItem('varadio.split', String(split));
		} catch {
			// A display preference is not worth failing over.
		}
	}

	function dividerDown(event: PointerEvent) {
		(document.activeElement as HTMLElement | null)?.blur?.();
		(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
		dividerDrag = true;
	}

	function dividerMove(event: PointerEvent) {
		if (!dividerDrag) return;
		const root = (event.currentTarget as HTMLElement).parentElement;
		if (!root) return;
		const rect = root.getBoundingClientRect();
		// Exclude the ruler and the divider from the mapping, or the handle jumps
		// on the first move by exactly their height.
		const real = getComputedStyle(root);
		const fixed =
			RULER_PX + parseFloat(real.gap || '0') + (root.querySelector('.divider') as HTMLElement | null)?.offsetHeight!;
		const y = event.clientY - rect.top - RULER_PX;
		const body = Math.max(1, rect.height - fixed);
		setSplit(y / body);
	}

	function dividerUp(event: PointerEvent) {
		dividerDrag = false;
		const element = event.currentTarget as HTMLElement;
		if (element.hasPointerCapture(event.pointerId)) element.releasePointerCapture(event.pointerId);
	}
	let waterfallCanvas = $state<HTMLCanvasElement | null>(null);
	let rulerCanvas = $state<HTMLCanvasElement | null>(null);
	let hoverHz = $state<number | null>(null);
	/** Which passband edge is being dragged, if any. */
	let edgeDrag = $state<'low' | 'high' | null>(null);
	/** Tuning by dragging: the marker follows the pointer, the band does not. */
	let tuning = $state(false);
	let dragStartX = 0;
	let dragStartHz = 0;
	let lastMoveAt = 0;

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
		// Both dimensions, not just the width. A canvas whose height changed
		// while its width did not kept drawing at the old height, which is how
		// the waterfall ended halfway down the window with black underneath.
		const backingWidth = Math.round(width * dpr);
		const backingHeight = Math.round(height * dpr);
		if (canvas.width !== backingWidth) canvas.width = backingWidth;
		if (canvas.height !== backingHeight) canvas.height = backingHeight;
		const ctx = canvas.getContext('2d');
		if (!ctx) return;
		ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
		ctx.clearRect(0, 0, width, height);

		if (!spectrum) {
			ctx.fillStyle = '#1a1a1a';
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

	/** Pixel positions of the passband edges, for hit-testing a drag. */
	function edgePixels(): { low: number; high: number; width: number } | null {
		const canvas = spectrumCanvas;
		if (!canvas || !spectrum) return null;
		const width = canvas.clientWidth || 640;
		const total = span();
		const passbandPx = (bandwidthHz / total) * width;
		const centre = ((freqHz - spectrum.freqStartHz) / total) * width;
		return { low: centre - passbandPx / 2, high: centre + passbandPx / 2, width };
	}

	function drawRuler() {
		const canvas = rulerCanvas;
		if (!canvas || !spectrum) return;
		const dpr = window.devicePixelRatio || 1;
		const width = canvas.clientWidth || 640;
		const height = canvas.clientHeight || 22;
		// Both dimensions, not just the width. A canvas whose height changed
		// while its width did not kept drawing at the old height, which is how
		// the waterfall ended halfway down the window with black underneath.
		const backingWidth = Math.round(width * dpr);
		const backingHeight = Math.round(height * dpr);
		if (canvas.width !== backingWidth) canvas.width = backingWidth;
		if (canvas.height !== backingHeight) canvas.height = backingHeight;
		const ctx = canvas.getContext('2d');
		if (!ctx) return;
		ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
		ctx.clearRect(0, 0, width, height);

		const total = span();
		const start = spectrum.freqStartHz;
		// Choose a step that puts a label every 90 px or so, from the sequence a
		// dial would use rather than an arbitrary division of the span.
		const candidates = [100, 200, 500, 1_000, 2_000, 5_000, 10_000, 20_000, 50_000, 100_000];
		const target = (total / width) * 90;
		const step = candidates.find((c) => c >= target) ?? candidates[candidates.length - 1]!;

		ctx.font = '10px ui-monospace, monospace';
		ctx.textBaseline = 'top';
		const first = Math.ceil(start / step) * step;
		for (let hz = first; hz <= start + total; hz += step) {
			const x = Math.round(((hz - start) / total) * width) + 0.5;
			ctx.strokeStyle = 'rgba(120,136,158,0.55)';
			ctx.beginPath();
			ctx.moveTo(x, height - 13);
			ctx.lineTo(x, height - 8);
			ctx.stroke();

			// Minor ticks between labels.
			for (let k = 1; k < 5; k += 1) {
				const mx = Math.round(x + ((width * step) / total / 5) * k) + 0.5;
				if (mx > width) break;
				ctx.strokeStyle = 'rgba(120,136,158,0.25)';
				ctx.beginPath();
				ctx.moveTo(mx, height - 11);
				ctx.lineTo(mx, height - 8);
				ctx.stroke();
			}

			ctx.fillStyle = 'rgba(150,163,182,0.9)';
			const label =
				step >= 1000 ? (hz / 1e6).toFixed(step >= 10_000 ? 2 : 3) : (hz / 1e6).toFixed(4);
			const textWidth = ctx.measureText(label).width;
			const textX = Math.max(2, Math.min(width - textWidth - 2, x - textWidth / 2));
			ctx.fillText(label, textX, 1);
		}

		// The band plan: which part of the band is for what. Every regulator
		// publishes one, every operator is expected to know it, and no ordinary
		// SDR draws it.
		const stripTop = height - 6;
		for (const segment of bandPlan ?? []) {
			const from = Math.max(segment.low, start);
			const to = Math.min(segment.high, start + total);
			if (to <= from) continue;
			const x0 = ((from - start) / total) * width;
			const x1 = ((to - start) / total) * width;
			ctx.fillStyle =
				segment.kind === 'cw'
					? 'rgba(90,140,230,0.55)'
					: segment.kind === 'data'
						? 'rgba(70,190,140,0.55)'
						: 'rgba(230,170,60,0.5)';
			ctx.fillRect(x0, stripTop, Math.max(1, x1 - x0), 3);

			if (x1 - x0 > 26) {
				ctx.fillStyle = 'rgba(190,200,215,0.85)';
				ctx.font = '8px ui-monospace, monospace';
				ctx.fillText(segment.label, x0 + 3, stripTop - 1);
			}
		}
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

		// Grab handles, so it is obvious the edges can be dragged.
		ctx.fillStyle = 'rgba(74,163,255,0.75)';
		for (const x of [centre - passbandPx / 2, centre + passbandPx / 2]) {
			ctx.fillRect(Math.round(x) - 1, height / 2 - 7, 2, 14);
		}

		// Centre line.
		ctx.strokeStyle = 'rgba(255,255,255,0.75)';
		ctx.beginPath();
		ctx.moveTo(Math.round(centre) + 0.5, 0);
		ctx.lineTo(Math.round(centre) + 0.5, height);
		ctx.stroke();

		// dB scale down the left edge: a grid without numbers is a picture, not
		// an instrument.
		ctx.font = '9px ui-monospace, monospace';
		ctx.textBaseline = 'middle';
		for (let dbm = FLOOR_DBM + 20; dbm <= CEILING_DBM; dbm += 20) {
			const y =
				Math.round(height - ((dbm - FLOOR_DBM) / (CEILING_DBM - FLOOR_DBM)) * height) + 0.5;
			ctx.fillStyle = 'rgba(120,136,158,0.75)';
			ctx.fillText(`${dbm}`, 3, Math.max(6, Math.min(height - 6, y)));
		}

		// Cursor.
		if (hoverHz !== null) {
			const x = Math.round(((hoverHz - spectrum.freqStartHz) / total) * width) + 0.5;
			if (x >= 0 && x <= width) {
				ctx.strokeStyle = 'rgba(255,255,255,0.28)';
				ctx.setLineDash([3, 3]);
				ctx.beginPath();
				ctx.moveTo(x, 0);
				ctx.lineTo(x, height);
				ctx.stroke();
				ctx.setLineDash([]);
			}
		}
	}

	function drawWaterfallRow() {
		const canvas = waterfallCanvas;
		if (!canvas || !spectrum) return;
		const dpr = window.devicePixelRatio || 1;
		const width = canvas.clientWidth || 640;
		const height = canvas.clientHeight || 300;
		// Both dimensions, not just the width. A canvas whose height changed
		// while its width did not kept drawing at the old height, which is how
		// the waterfall ended halfway down the window with black underneath.
		const backingWidth = Math.round(width * dpr);
		const backingHeight = Math.round(height * dpr);
		if (canvas.width !== backingWidth) canvas.width = backingWidth;
		if (canvas.height !== backingHeight) canvas.height = backingHeight;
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
		// Scrolling the waterfall is tied to *new data arriving*, and to nothing
		// else.
		//
		// `untrack` is not a micro-optimisation here, it is the fix. An effect
		// tracks every reactive read made while it runs, including reads made
		// inside the functions it calls — and `drawSpectrum` reads the cursor
		// position to draw the crosshair. Without untrack the cursor was a
		// dependency of the waterfall again, one call deeper than before, and
		// moving the mouse still rewrote the band's history.
		const data = spectrum;
		untrack(() => {
			void data;
			drawRuler();
			drawSpectrum();
			drawWaterfallRow();
		});
	});

	$effect(() => {
		// Overlays only: the cursor, and the passband following the dial. These
		// redraw the spectrum and must never touch the waterfall.
		const cursor = hoverHz;
		const dial = freqHz;
		const width = bandwidthHz;
		untrack(() => {
			void cursor;
			void dial;
			void width;
			drawSpectrum();
		});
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
		// Grab a passband edge if the pointer is on one, otherwise tune. An edge
		// drag changes the bandwidth and nothing else: dragging the display
		// itself would move the thing the operator is aiming at.
		const edges = edgePixels();
		if (edges) {
			const rect = spectrumCanvas!.getBoundingClientRect();
			const x = event.clientX - rect.left;
			if (Math.abs(x - edges.low) <= 5) {
				edgeDrag = 'low';
				spectrumCanvas!.setPointerCapture?.(event.pointerId);
				return;
			}
			if (Math.abs(x - edges.high) <= 5) {
				edgeDrag = 'high';
				spectrumCanvas!.setPointerCapture?.(event.pointerId);
				return;
			}
		}
		const hz = hzFromEvent(event);
		if (hz !== null) {
			ontune(hz);
			// From here the pointer is the dial: every pixel it moves moves the
			// tuned frequency by the same amount the pixel is worth. A jump per
			// click is not tuning, it is a selection.
			tuning = true;
			dragStartX = event.clientX;
			dragStartHz = hz;
			spectrumCanvas?.setPointerCapture?.(event.pointerId);
		}
	}

	function onPointerMove(event: PointerEvent) {
		hoverHz = hzFromEvent(event);

		if (edgeDrag) {
			const hz = hzFromEvent(event);
			if (hz === null) return;
			// Symmetric about the tuned frequency, in 100 Hz steps, clamped to
			// what the SSB channel filter can actually be.
			const half = Math.abs(hz - freqHz);
			const wanted = Math.round((half * 2) / 100) * 100;
			onbandwidth(Math.max(1000, Math.min(3000, wanted)));
			return;
		}

		if (!tuning || !spectrum || !spectrumCanvas) return;
		// 60 updates a second is smoother than the eye and far below the rate a
		// pointer reports; without this a fast drag floods the socket.
		const now = performance.now();
		if (now - lastMoveAt < 16) return;
		lastMoveAt = now;

		const rect = spectrumCanvas.getBoundingClientRect();
		const dx = event.clientX - dragStartX;
		ontunedrag(dragStartHz + (dx / rect.width) * span());
	}

	function onPointerUp(event: PointerEvent) {
		if (edgeDrag) {
			edgeDrag = null;
		}
		if (tuning) {
			tuning = false;
			spectrumCanvas?.releasePointerCapture?.(event.pointerId);
		}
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
	class:tuning
	role="slider"
	tabindex="0"
	aria-label="频谱与瀑布"
	aria-valuemin={spectrum ? spectrum.freqStartHz : 0}
	aria-valuemax={spectrum ? spectrum.freqStartHz + span() : 0}
	aria-valuenow={freqHz}
	onpointerdown={onPointerDown}
	onpointermove={onPointerMove}
	onpointerleave={onPointerLeave}
	onpointerup={onPointerUp}
	onpointercancel={onPointerUp}
	onwheel={onWheel}
>
	<canvas bind:this={rulerCanvas} class="ruler"></canvas>
	<div class="pane" style:flex-grow={split}>
		<canvas bind:this={spectrumCanvas} class="spectrum"></canvas>
	</div>
	<button
		class="divider"
		aria-label="频谱与瀑布的分界"
		onpointerdown={dividerDown}
		onpointermove={dividerMove}
		onpointerup={dividerUp}
		onpointercancel={dividerUp}
		onkeydown={(e) => {
			if (e.key === 'ArrowUp') setSplit(split - 0.04);
			if (e.key === 'ArrowDown') setSplit(split + 0.04);
		}}
	></button>
	<div class="pane rest" style:flex-grow={1 - split}>
		<canvas bind:this={waterfallCanvas} class="waterfall"></canvas>
	</div>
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
		background: #1a1a1a;
		border-radius: 0;
		overflow: hidden;
		border: 1px solid var(--line);
		cursor: crosshair;
		touch-action: none;
		/* The display *is* the instrument, so it takes the window. Fixed
		   heights made the spectrum and waterfall occupy half the page and left
		   the rest black, which is a screenshot of a radio rather than a radio. */
		display: flex;
		flex-direction: column;
		flex: 1;
		min-height: 0;
	}

	.scope:focus-visible {
		outline: 2px solid var(--accent-dim);
	}

	.scope.tuning {
		cursor: grabbing;
	}

	canvas {
		display: block;
		width: 100%;
	}

	/* Heights live in CSS so a phone gets a shorter scope without the canvas
	   backing store and the drawn size disagreeing. */
	.ruler {
		height: 22px;
	}

	.spectrum {
		width: 100%;
		height: 100%;
		display: block;
	}

	/* The two panes are a column: the spectrum takes its share, the divider is a
	   fixed strip, and the waterfall gets what is left. */
	.pane {
		display: flex;
		min-height: 0;
		flex-grow: 0;
		flex-shrink: 0;
	}

	.waterfall {
		width: 100%;
		height: 100%;
		display: block;
	}

	.pane.rest {
		flex: 1 1 auto;
		min-height: 0;
	}

	.divider {
		flex: none;
		height: 5px;
		background: var(--line-bright);
		cursor: row-resize;
		touch-action: none;
	}

	.divider:hover {
		background: var(--accent);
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
		color: #ffffff;
		background: rgba(6, 8, 11, 0.82);
		border: 1px solid var(--line);
		pointer-events: none;
	}

	.readout .level {
		margin-left: 6px;
		color: var(--accent);
	}
</style>
