<script lang="ts">
	import type { TxMeter } from '../varp/index';

	/**
	 * The transmitter's instruments — as rows, like every other control.
	 *
	 * They were a four-column block of bare text, which is the one thing on the
	 * page that did not line up with anything. A meter is a labelled reading, and
	 * a labelled reading in this interface is a row.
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

<div class="row">
	<span class="lbl">功率</span>
	<span class="val">{meter ? (meter.pepWX10 / 10).toFixed(0) : '0'} W</span>
</div>

<div class="row">
	<span class="lbl">驻波</span>
	<span class="val">{meter ? (meter.swrX100 / 100).toFixed(2) : '—'}</span>
</div>

<div class="row">
	<span class="lbl">ALC</span>
	<span class="val">{meter ? `${meter.alcPct}%` : '—'}</span>
</div>

<div class="row">
	<span class="lbl">MIC</span>
	<div class="ctl">
		<span class="bar" class:silent={micReady && micPeak < 0.002}>
			{#each [0.02, 0.08, 0.2, 0.4, 0.7] as threshold}
				<i class:on={micPeak >= threshold}></i>
			{/each}
		</span>
	</div>
	<span class="val">{micPeak > 0.001 ? `${Math.round(Math.min(1, micPeak) * 100)}%` : '—'}</span>
</div>

{#if micWarn && !micHeard}
	<p class="notice">
		麦克风已打开，但没有收到任何声音。先检查系统里的麦克风权限和输入设备——这一条和服务器无关。
	</p>
{/if}

<style>
	.bar {
		display: inline-flex;
		gap: 2px;
		align-items: flex-end;
		height: 11px;
		width: 100%;
	}

	.bar i {
		display: block;
		flex: 1;
		height: 100%;
		background: #1a1a1a;
	}

	.bar i.on {
		background: var(--ok);
	}

	.bar i:nth-child(5).on {
		background: var(--bad);
	}

	.bar.silent i:first-child {
		background: #4a1e1e;
	}

	.notice {
		margin: 0;
		padding: 4px 8px;
		background: #282828;
		border-bottom: 1px solid var(--line);
		font-size: var(--text-xs);
		line-height: 1.5;
		color: var(--text-dim);
	}
</style>
