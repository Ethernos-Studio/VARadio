<script lang="ts">
	import type { TxMeter } from '../varp/index';

	/**
	 * The transmitter's own instruments, and the microphone level.
	 *
	 * Read-only: nothing here is a control, which is what makes it the safe
	 * piece to lift out of the page first. The microphone warning belongs here
	 * too — it is about the same instrument the meter is showing.
	 */
	let {
		meter,
		micPeak,
		micReady,
		micWarn,
		micHeard
	}: {
		meter: TxMeter | null;
		micPeak: number;
		micReady: boolean;
		micWarn: boolean;
		micHeard: boolean;
	} = $props();
</script>

<div class="meters">
	<div class="meter">
		<span class="caption">Po</span>
		<span class="mono">{meter ? (meter.pepWX10 / 10).toFixed(0) : '0'} W</span>
	</div>
	<div class="meter">
		<span class="caption">SWR</span>
		<span class="mono">{meter ? (meter.swrX100 / 100).toFixed(2) : '—'}</span>
	</div>
	<div class="meter">
		<span class="caption">ALC</span>
		<span class="mono">{meter ? `${meter.alcPct}%` : '—'}</span>
	</div>
	<div class="meter">
		<span class="caption">MIC</span>
		<span class="mic-bar" class:silent={micReady && micPeak < 0.002}>
			{#each [0.02, 0.08, 0.2, 0.4, 0.7] as threshold}
				<i class:on={micPeak >= threshold}></i>
			{/each}
		</span>
	</div>
</div>

{#if micWarn && !micHeard}
	<p class="notice">
		麦克风已打开，但没有收到任何声音。先检查系统里的麦克风权限和输入设备——这一条和服务器无关。
	</p>
{/if}

<style>
	.meters {
		display: grid;
		grid-template-columns: repeat(4, 1fr);
		gap: 8px;
		padding-top: 4px;
		border-top: 1px solid var(--line);
	}

	.meter {
		display: flex;
		flex-direction: column;
		gap: 1px;
	}

	.caption {
		font-size: var(--text-xs);
		letter-spacing: 0.06em;
		color: var(--text-faint);
	}

	.mono {
		font-family: var(--mono);
		font-size: var(--text-md);
		color: var(--text);
		font-variant-numeric: tabular-nums;
	}

	.mic-bar {
		display: inline-flex;
		gap: 2px;
		align-items: flex-end;
		height: 12px;
	}

	.mic-bar i {
		display: block;
		width: 5px;
		height: 100%;
		background: #1d2126;
	}

	.mic-bar i.on {
		background: var(--accent);
	}

	.mic-bar i:nth-child(5).on {
		background: var(--bad);
	}

	.mic-bar.silent i:first-child {
		background: #3a2018;
	}

	.notice {
		margin: 6px 0 0;
		padding: 7px 9px;
		border-left: 2px solid var(--accent-dim);
		background: rgba(255, 176, 32, 0.05);
		font-size: var(--text-sm);
		line-height: 1.6;
		color: #c79a4a;
	}
</style>
