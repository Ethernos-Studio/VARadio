<script lang="ts">
	import type { Snippet } from 'svelte';

	let {
		title,
		hint = '',
		children
	}: { title: string; hint?: string; children: Snippet } = $props();
</script>

<section class="panel">
	<header>
		<h2>{title}</h2>
		{#if hint}<span class="hint">{hint}</span>{/if}
	</header>
	<div class="body">{@render children()}</div>
</section>

<style>
	.panel {
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: 10px;
		overflow: hidden;
	}

	header {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 12px;
		padding: 10px 14px;
		border-bottom: 1px solid var(--line);
		background: linear-gradient(180deg, rgba(255, 255, 255, 0.018), transparent);
	}

	h2 {
		font-size: 12px;
		letter-spacing: 0.14em;
		text-transform: uppercase;
		color: var(--text-dim);
		flex: none;
		white-space: nowrap;
	}

	.hint {
		font-family: var(--mono);
		font-size: 11px;
		color: var(--text-faint);
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		text-align: right;
	}

	.body {
		padding: 14px;
	}
</style>
