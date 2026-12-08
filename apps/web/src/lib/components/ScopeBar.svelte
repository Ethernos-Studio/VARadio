<script lang="ts">
	import type { Contributor, RigState } from '../varp/index';
	import { modeName } from '../varp/index';

	/**
	 * The three strips under the panadapter: what is being copied, what the
	 * ionosphere is doing, and who is inside the passband.
	 *
	 * They are together because they are one glance — the operator reads them
	 * as a sentence: the band is open, there is a station, I can read it.
	 */
	let {
		rig,
		freq,
		bandwidth,
		bandLabel,
		contributors,
		cwMode,
		cwText,
		cwLevel,
		strip
	}: {
		rig: RigState | null;
		freq: number;
		bandwidth: number;
		bandLabel: string;
		contributors: Contributor[];
		cwMode: boolean;
		cwText: string;
		cwLevel: number;
		strip: HTMLElement | null;
	} = $props();
</script>

{#if cwMode}
	<div class="passband">
		<span class="caption">抄收</span>
		<span class="cw-text" bind:this={strip}>{cwText || '等待信号…'}</span>
		<span class="mono cw-level">{cwLevel}</span>
	</div>
{/if}

<div class="passband">
	<span class="caption">传播</span>
	{#if rig && rig.muf1500Hz > 0}
		<span class="mono prop">
			foF2 {(rig.foF2Hz / 1e6).toFixed(1)}
			<em>MHz</em>
		</span>
		<span class="mono prop">
			MUF(1500 km) {(rig.muf1500Hz / 1e6).toFixed(1)}
			<em>MHz</em>
		</span>
		<span class="chip" class:muted={freq > rig.muf1500Hz}>
			<b>{bandLabel}</b>
			{freq > rig.muf1500Hz ? '超出 MUF · 通不了' : '低于 MUF · 可通'}
		</span>
	{:else}
		<span class="quiet">等待电波环境…</span>
	{/if}
</div>

<div class="passband">
	<span class="caption">通带内</span>
	{#if contributors.length === 0}
		<span class="quiet">只有噪声</span>
	{:else}
		{#each contributors as contributor (contributor.stationId)}
			{@const inPassband = Math.abs(contributor.offsetHz) * 2 <= bandwidth}
			<span class="chip" class:muted={!inPassband}>
				<b>{contributor.callsign}</b>
				{modeName(contributor.mode)}
				<span class="offset"
					>{contributor.offsetHz >= 0 ? '+' : ''}{contributor.offsetHz} Hz</span
				>
				{#if inPassband}
					<span class="level">{contributor.levelDbm} dBm</span>
					<span class="snr">SNR {(contributor.snrDbX10 / 10).toFixed(0)} dB</span>
				{:else}
					<span class="snr"
						>带外 · 调到 {(freq + contributor.offsetHz) / 1e6 > 0
							? ((freq + contributor.offsetHz) / 1e6).toFixed(4)
							: '—'}</span
					>
				{/if}
				{#if contributor.distanceKm > 0}
					<span class="snr">{contributor.distanceKm} km</span>
				{/if}
			</span>
		{/each}
	{/if}
</div>

<style>
	.passband {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
		padding: 6px 10px;
		font-size: var(--text-sm);
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: 2px;
		min-height: 30px;
	}

	.caption {
		font-size: var(--text-xs);
		letter-spacing: 0.06em;
		color: var(--text-faint);
		flex: none;
	}

	.quiet {
		color: var(--text-faint);
	}

	.mono {
		font-family: var(--mono);
		font-variant-numeric: tabular-nums;
	}

	.cw-text {
		flex: 1;
		min-width: 0;
		overflow-x: auto;
		overflow-y: hidden;
		white-space: nowrap;
		padding-bottom: 2px;
		font-family: var(--mono);
		font-size: var(--text-md);
		letter-spacing: 0.1em;
		color: var(--accent);
	}

	.cw-level {
		margin-left: auto;
		font-size: var(--text-xs);
		color: var(--text-faint);
	}

	.prop {
		color: var(--text);
	}

	.prop em {
		font-style: normal;
		color: var(--text-faint);
		font-size: var(--text-xs);
	}

	.chip {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		padding: 2px 7px;
		background: var(--panel-2);
		border: 1px solid var(--line-bright);
		border-radius: 2px;
		font-size: var(--text-sm);
		color: var(--text-dim);
	}

	.chip.muted {
		opacity: 0.55;
	}

	.chip b {
		font-family: var(--mono);
		color: var(--accent);
	}

	.chip .offset,
	.chip .snr {
		font-family: var(--mono);
		font-size: var(--text-xs);
		color: var(--text-faint);
	}

	.chip .level {
		font-family: var(--mono);
		color: var(--text);
	}
</style>
