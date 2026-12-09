<script lang="ts">
	/**
	 * One row of the control column: a label, whatever the control is, and the
	 * mockup's little square minus and plus boxes.
	 *
	 * Every control in the panel is one of these, which is what makes the column
	 * line up: the height and the pitch are decided here, once, and no panel can
	 * decide them differently.
	 */
	let {
		label,
		value,
		onStep,
		children
	}: {
		label: string;
		/** Optional readout at the right, before the boxes. */
		value?: string;
		/** Called with -1 or 1. Omitted, no boxes are drawn. */
		onStep?: (direction: number) => void;
		children?: import('svelte').Snippet;
	} = $props();
</script>

<div class="row">
	<span class="lbl">{label}</span>
	<div class="ctl">
		{@render children?.()}
	</div>
	{#if value !== undefined}
		<span class="val">{value}</span>
	{/if}
	{#if onStep}
		<button class="spin" onclick={() => onStep(-1)} aria-label="减小">−</button>
		<button class="spin" onclick={() => onStep(1)} aria-label="增大">+</button>
	{/if}
</div>

<style>
	.row {
		display: flex;
		align-items: center;
		gap: 5px;
		height: var(--row-h);
		padding: 0 6px;
		border-bottom: 1px solid var(--line);
	}

	.lbl {
		flex: none;
		width: 78px;
		font-size: var(--text-sm);
		color: var(--text);
	}

	.ctl {
		flex: 1;
		min-width: 0;
		display: flex;
		align-items: center;
	}

	.val {
		flex: none;
		text-align: right;
		font-family: var(--mono);
		font-size: var(--text-sm);
		color: var(--text);
	}

	.spin {
		flex: none;
		width: 22px;
		height: 18px;
		padding: 0;
		min-height: 0;
		font-size: var(--text-sm);
		line-height: 1;
		display: grid;
		place-items: center;
		color: var(--text);
		background: var(--panel-2);
		border: 0;
	}

	.spin:hover:not(:disabled) {
		background: #444444;
		border: 0;
	}
</style>