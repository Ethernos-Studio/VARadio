<script lang="ts">
	/**
	 * One of the top bar's two level blocks, exactly as the mockup draws it:
	 * a square grey icon, a wide slider whose handle is a blue block, and a thin
	 * meter underneath showing where the level actually is.
	 *
	 * The slider is the control and the meter is the reading, and they are
	 * separate bars because they answer different questions: where the operator
	 * put it, and how loud it is right now.
	 */
	let {
		icon,
		label,
		value,
		level = 0,
		muted = false,
		onInput,
		onMute
	}: {
		/** Path data for a 24x24 icon, drawn white on the grey block. */
		icon: string;
		label: string;
		/** 0 to 1. */
		value: number;
		/** 0 to 1 — what the meter shows. */
		level?: number;
		muted?: boolean;
		onInput: (value: number) => void;
		/** Clicking the block mutes, which is what it looks like it does. */
		onMute?: () => void;
	} = $props();

	let dragging = $state(false);

	function fromEvent(event: PointerEvent, element: HTMLElement) {
		const rect = element.getBoundingClientRect();
		const fraction = (event.clientX - rect.left) / Math.max(1, rect.width);
		onInput(Math.max(0, Math.min(1, fraction)));
	}

	function down(event: PointerEvent) {
		const element = event.currentTarget as HTMLElement;
		element.setPointerCapture(event.pointerId);
		dragging = true;
		fromEvent(event, element);
	}

	function move(event: PointerEvent) {
		if (!dragging) return;
		fromEvent(event, event.currentTarget as HTMLElement);
	}

	function up(event: PointerEvent) {
		dragging = false;
		const element = event.currentTarget as HTMLElement;
		if (element.hasPointerCapture(event.pointerId)) element.releasePointerCapture(event.pointerId);
	}
</script>

<div class="block" title={label}>
	<button
		class="icon"
		class:muted
		onclick={onMute}
		aria-pressed={muted}
		title={muted ? `${label}：已静音` : `${label}：点击静音`}
	>
		<svg viewBox="0 0 24 24" aria-hidden="true">
			<path d={icon} />
		</svg>
	</button>
	<div class="bars">
		<div
			class="track"
			role="slider"
			tabindex="0"
			aria-label={label}
			aria-valuemin="0"
			aria-valuemax="100"
			aria-valuenow={Math.round(value * 100)}
			onpointerdown={down}
			onpointermove={move}
			onpointerup={up}
			onpointercancel={up}
			onkeydown={(e) => {
				if (e.key === 'ArrowLeft') onInput(Math.max(0, value - 0.05));
				if (e.key === 'ArrowRight') onInput(Math.min(1, value + 0.05));
			}}
		>
			<span class="fill" style:width={`${value * 100}%`}></span>
			<span class="handle" style:left={`${value * 100}%`}></span>
		</div>
		<div class="meter">
			<span style:width={`${Math.min(1, Math.max(0, level)) * 100}%`}></span>
		</div>
	</div>
</div>

<style>
	.block {
		display: flex;
		align-items: flex-start;
		gap: 6px;
	}

	.icon {
		padding: 0;
		border: 0;
		cursor: pointer;
		display: grid;
		place-items: center;
		width: 34px;
		height: 34px;
		background: #333333;
		flex: none;
	}

	.icon.muted {
		background: #1a1a1a;
	}

	.icon.muted svg {
		opacity: 0.35;
	}

	.icon svg {
		width: 20px;
		height: 20px;
		fill: #ffffff;
	}

	.bars {
		display: flex;
		flex-direction: column;
		gap: 3px;
		width: 190px;
	}

	.track {
		position: relative;
		height: 20px;
		background: #1a1a1a;
		cursor: pointer;
		touch-action: none;
	}

	.fill {
		position: absolute;
		inset: 0 auto 0 0;
		background: #232323;
	}

	/* The mockup's handle is a blue block, not a knob. */
	.handle {
		position: absolute;
		top: 2px;
		bottom: 2px;
		width: 7px;
		margin-left: -3.5px;
		background: #0084ff;
	}

	.meter {
		height: 6px;
		background: #1a1a1a;
	}

	.meter span {
		display: block;
		height: 100%;
		background: #0084ff;
	}
</style>
