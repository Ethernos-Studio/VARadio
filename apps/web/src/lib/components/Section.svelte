<script lang="ts">
	/**
	 * A collapsible group, as the mockup draws it: a full-width bar with a
	 * triangle and a label, and the rows underneath.
	 *
	 * This is the only way a group may be built. Panels do not draw their own
	 * headers, because a panel that draws its own header is a panel that will
	 * eventually draw it slightly differently.
	 */
	let {
		label,
		open = $bindable(true),
		children
	}: { label: string; open?: boolean; children?: import('svelte').Snippet } = $props();
</script>

<div class="group">
	<button class="bar" onclick={() => (open = !open)} aria-expanded={open}>
		<span class="tri">{open ? '▾' : '▸'}</span>
		{label}
	</button>

	{#if open}
		<div class="body">
			{@render children?.()}
		</div>
	{/if}
</div>

<style>
	/* A block, not a flex item: the bar must span the column whatever the
	   container's alignment happens to be. */
	.group {
		display: block;
		width: 100%;
		flex: none;
	}

	.bar {
		display: flex;
		align-items: center;
		gap: 6px;
		width: 100%;
		height: 18px;
		min-height: 18px;
		flex: none;
		overflow: visible;
		line-height: 18px;
		padding: 0 6px;
		font-size: var(--text-sm);
		font-weight: 600;
		color: var(--text);
		text-align: left;
		background: var(--header);
		border: 0;
		border-bottom: 1px solid var(--line-bright);
	}

	.bar:hover {
		background: #3a3a3a;
	}

	.tri {
		font-size: 9px;
		color: var(--text-dim);
	}

	.body {
		display: flex;
		flex-direction: column;
		width: 100%;
		gap: 5px;
		padding: 5px 0 7px;
	}
</style>
