<script lang="ts">
	import { CAPABILITIES } from '../varp/index';

	let {
		caps,
		serverCaps,
		negotiated,
		disabled = false,
		ontoggle
	}: {
		caps: bigint;
		serverCaps: bigint;
		negotiated: bigint;
		disabled?: boolean;
		ontoggle: (name: string, on: boolean) => void;
	} = $props();

	const rows = CAPABILITIES;

	function clientHas(bit: bigint): boolean {
		return (caps & bit) !== 0n;
	}
	function serverHas(bit: bigint): boolean {
		return (serverCaps & bit) !== 0n;
	}
	function bothHave(bit: bigint): boolean {
		return (negotiated & bit) !== 0n;
	}
</script>

<div class="grid">
	<div class="head">能力</div>
	<div class="head">客户端</div>
	<div class="head">服务端</div>
	<div class="head">协商</div>

	{#each rows as row (row.name)}
		<div class="name">
			<label>
				<input
					type="checkbox"
					checked={clientHas(row.bit)}
					{disabled}
					onchange={(e) => ontoggle(row.name, e.currentTarget.checked)}
				/>
				<span class="mono">{row.name}</span>
			</label>
			<span class="label">{row.label}</span>
		</div>
		<div class="cell">{clientHas(row.bit) ? '●' : '·'}</div>
		<div class="cell">{serverHas(row.bit) ? '●' : '·'}</div>
		<div class="cell negotiated" class:on={bothHave(row.bit)}>
			{bothHave(row.bit) ? '●' : '·'}
		</div>
	{/each}
</div>

<style>
	.grid {
		display: grid;
		grid-template-columns: 1fr 54px 54px 54px;
		gap: 2px 0;
		font-size: 12px;
	}

	.head {
		font-size: 10px;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: var(--text-faint);
		padding-bottom: 6px;
		border-bottom: 1px solid var(--line);
		margin-bottom: 4px;
	}

	.head:not(:first-child) {
		text-align: center;
	}

	.name {
		display: flex;
		flex-direction: column;
		gap: 1px;
		padding: 3px 0;
		border-bottom: 1px solid rgba(255, 255, 255, 0.03);
	}

	.name label {
		display: flex;
		align-items: center;
		gap: 7px;
		cursor: pointer;
	}

	.name input {
		width: 13px;
		height: 13px;
		accent-color: var(--accent);
		cursor: pointer;
		margin: 0;
		flex: none;
	}

	.name .mono {
		font-size: 11.5px;
		color: var(--text);
	}

	.label {
		font-size: 10.5px;
		color: var(--text-faint);
		padding-left: 20px;
	}

	.cell {
		display: flex;
		align-items: center;
		justify-content: center;
		color: var(--text-faint);
		font-size: 13px;
		border-bottom: 1px solid rgba(255, 255, 255, 0.03);
	}

	.negotiated.on {
		color: var(--ok);
		text-shadow: 0 0 8px rgba(53, 208, 127, 0.55);
	}
</style>
