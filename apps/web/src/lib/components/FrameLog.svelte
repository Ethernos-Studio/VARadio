<script lang="ts">
	import type { LogEntry } from '../varp/index';

	let { entries }: { entries: LogEntry[] } = $props();

	function clock(ms: number): string {
		const d = new Date(ms);
		const hh = String(d.getHours()).padStart(2, '0');
		const mm = String(d.getMinutes()).padStart(2, '0');
		const ss = String(d.getSeconds()).padStart(2, '0');
		const mmm = String(d.getMilliseconds()).padStart(3, '0');
		return `${hh}:${mm}:${ss}.${mmm}`;
	}
</script>

<div class="wrap">
	{#if entries.length === 0}
		<p class="empty">还没有帧。连接后这里会实时滚动 VARP 帧。</p>
	{:else}
		<table>
			<thead>
				<tr>
					<th>时间</th>
					<th></th>
					<th>消息</th>
					<th>seq</th>
					<th>字节</th>
					<th>负载（十六进制）</th>
				</tr>
			</thead>
			<tbody>
				{#each entries as entry, i (entry.at + '-' + entry.seq + '-' + entry.dir + '-' + i)}
					<tr class:tx={entry.dir === 'tx'}>
						<td class="dim">{clock(entry.at)}</td>
						<td class="dir">{entry.dir === 'tx' ? '→' : '←'}</td>
						<td class="name">{entry.name}</td>
						<td class="dim">{entry.seq}</td>
						<td class="dim">{entry.bytes}</td>
						<td class="hex">{entry.preview || '—'}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	{/if}
</div>

<style>
	.wrap {
		max-height: 260px;
		overflow: auto;
		margin: -4px -4px -4px -4px;
		padding: 4px;
	}

	table {
		width: 100%;
		border-collapse: collapse;
		font-family: var(--mono);
		font-size: 11.5px;
	}

	th {
		position: sticky;
		top: 0;
		background: var(--panel);
		text-align: left;
		font-weight: 500;
		font-size: 10px;
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--text-faint);
		padding: 4px 8px 4px 0;
		border-bottom: 1px solid var(--line);
		white-space: nowrap;
	}

	td {
		padding: 3px 8px 3px 0;
		border-bottom: 1px solid rgba(255, 255, 255, 0.028);
		white-space: nowrap;
	}

	tr.tx .name {
		color: var(--accent);
	}

	tr:hover td {
		background: rgba(255, 255, 255, 0.022);
	}

	.dim {
		color: var(--text-faint);
	}

	.dir {
		color: var(--info);
	}

	.name {
		color: var(--text);
	}

	.hex {
		color: var(--text-faint);
		max-width: 340px;
		overflow: hidden;
		text-overflow: ellipsis;
	}

	.empty {
		color: var(--text-faint);
		font-size: 12px;
		margin: 4px 2px;
	}
</style>
