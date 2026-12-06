<script lang="ts">
	import { onMount } from 'svelte';
	import CapabilityGrid from '../lib/components/CapabilityGrid.svelte';
	import FrameLog from '../lib/components/FrameLog.svelte';
	import Panel from '../lib/components/Panel.svelte';
	import {
		CAPABILITIES,
		MSG,
		PROTO_ID,
		VarpClient,
		capsOf,
		describeCaps,
		type AuthResultMsg,
		type ConnState,
		type ErrorMsg,
		type LogEntry,
		type RttSample,
		type VarpMessage,
		type WelcomeMsg
	} from '../lib/varp/index';

	type StepState = 'idle' | 'active' | 'ok' | 'fail';
	interface Step {
		id: string;
		label: string;
		detail: string;
		state: StepState;
	}

	function defaultSteps(): Step[] {
		return [
			{ id: 'ws', label: 'WebSocket', detail: '传输层建立', state: 'idle' },
			{ id: 'hello', label: 'HELLO →', detail: '客户端声明版本与能力', state: 'idle' },
			{ id: 'welcome', label: '← WELCOME', detail: '服务端身份、时钟、限制', state: 'idle' },
			{ id: 'auth', label: 'AUTH →', detail: '身份令牌（M0 游客）', state: 'idle' },
			{ id: 'result', label: '← AUTH_RESULT', detail: '呼号与策略', state: 'idle' }
		];
	}

	function defaultUrl(): string {
		if (typeof location === 'undefined' || !location.host) return 'ws://127.0.0.1:8080/ws';
		return `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws`;
	}

	let connState = $state<ConnState>('idle');
	let statusDetail = $state('尚未连接');
	let url = $state(defaultUrl());
	let profile = $state(1);
	let clientCaps = $state<bigint>(
		capsOf(
			'OPUS',
			'PCM16',
			'IQ_12K',
			'SPECTRUM',
			'MIX_INFO',
			'PROP_REPORT',
			'DUAL_VFO',
			'COACH',
			'TEXT_KEYER',
			'UDP_AUDIO'
		)
	);
	let welcome = $state<WelcomeMsg | null>(null);
	let authResult = $state<AuthResultMsg | null>(null);
	let lastError = $state<ErrorMsg | null>(null);
	let entries = $state<LogEntry[]>([]);
	let samples = $state<RttSample[]>([]);
	let steps = $state<Step[]>(defaultSteps());
	let client: VarpClient | null = null;

	const stateLabel: Record<ConnState, string> = {
		idle: '未连接',
		connecting: '连接中',
		handshaking: '握手中',
		ready: '在线',
		closed: '已断开',
		failed: '错误'
	};

	let serverCaps = $derived(welcome?.capabilities ?? 0n);
	let negotiated = $derived(welcome ? clientCaps & welcome.capabilities : 0n);

	let rtt = $derived.by(() => {
		if (samples.length === 0) return null;
		const values = samples.map((s) => s.rttMs);
		const avg = values.reduce((a, b) => a + b, 0) / values.length;
		const jitter =
			values.length > 1
				? Math.sqrt(values.reduce((a, b) => a + (b - avg) ** 2, 0) / values.length)
				: 0;
		const lastSample = samples[samples.length - 1];
		return {
			last: values[values.length - 1],
			min: Math.min(...values),
			max: Math.max(...values),
			avg,
			jitter,
			offset: lastSample ? lastSample.offsetMs : null,
			count: values.length
		};
	});

	let spark = $derived.by(() => {
		const values = samples.slice(-40).map((s) => s.rttMs);
		if (values.length < 2) return '';
		const min = Math.min(...values);
		const span = Math.max(Math.max(...values) - min, 0.4);
		return values
			.map((v, i) => {
				const x = (i / (values.length - 1)) * 200;
				const y = 36 - ((v - min) / span) * 30 - 3;
				return `${x.toFixed(1)},${y.toFixed(1)}`;
			})
			.join(' ');
	});

	function setStep(id: string, state: StepState) {
		const step = steps.find((s) => s.id === id);
		if (step) step.state = state;
	}

	function failActiveSteps() {
		for (const step of steps) {
			if (step.state === 'active') step.state = 'fail';
		}
	}

	function resetSteps() {
		steps = defaultSteps();
	}

	function handleState(state: ConnState, detail?: string) {
		connState = state;
		statusDetail = detail ?? '';
		if (state === 'connecting') {
			resetSteps();
			setStep('ws', 'active');
		}
		if (state === 'failed' || state === 'closed') {
			failActiveSteps();
		}
	}

	function handleLog(entry: LogEntry) {
		entries = [entry, ...entries].slice(0, 80);
		if (entry.dir === 'tx' && entry.type === MSG.HELLO) {
			setStep('ws', 'ok');
			setStep('hello', 'ok');
			setStep('welcome', 'active');
		}
		if (entry.dir === 'tx' && entry.type === MSG.AUTH) {
			setStep('auth', 'ok');
			setStep('result', 'active');
		}
	}

	function handleMessage(message: VarpMessage) {
		if (message.kind === 'welcome') {
			welcome = message.welcome;
			setStep('welcome', 'ok');
			setStep('auth', 'active');
		} else if (message.kind === 'auth-result') {
			authResult = message.result;
			setStep('result', message.result.ok ? 'ok' : 'fail');
		} else if (message.kind === 'error') {
			lastError = message.error;
		}
	}

	function handleRtt(sample: RttSample) {
		samples = [...samples, sample].slice(-120);
	}

	function connect() {
		entries = [];
		samples = [];
		welcome = null;
		authResult = null;
		lastError = null;
		resetSteps();

		client?.disconnect();
		client = new VarpClient(
			{
				onState: handleState,
				onMessage: handleMessage,
				onLog: handleLog,
				onRtt: handleRtt
			},
			{
				capabilities: clientCaps,
				profile,
				locale: typeof navigator === 'undefined' ? 'zh-CN' : navigator.language,
				clientName: 'varadio-web',
				clientVersion: '0.1.0'
			}
		);
		client.connect(url);
	}

	function disconnect() {
		client?.disconnect();
		client = null;
		setStep('result', 'idle');
	}

	function toggleCap(name: string, on: boolean) {
		const cap = CAPABILITIES.find((c) => c.name === name);
		if (!cap) return;
		clientCaps = on ? clientCaps | cap.bit : clientCaps & ~cap.bit;
		if (client) client.config.capabilities = clientCaps;
	}

	function mark(state: StepState): string {
		switch (state) {
			case 'ok':
				return '✓';
			case 'fail':
				return '✕';
			case 'active':
				return '◐';
			default:
				return '○';
		}
	}

	function fmtSimClock(us: number, offsetS: number): string {
		const d = new Date(us / 1000 + offsetS * 1000);
		const hh = String(d.getUTCHours()).padStart(2, '0');
		const mm = String(d.getUTCMinutes()).padStart(2, '0');
		const ss = String(d.getUTCSeconds()).padStart(2, '0');
		const mmm = String(d.getUTCMilliseconds()).padStart(3, '0');
		return `${hh}:${mm}:${ss}.${mmm} UTC`;
	}

	function fmtMs(value: number | null | undefined): string {
		return value === null || value === undefined ? '—' : value.toFixed(1);
	}

	const isBusy = $derived(connState === 'connecting' || connState === 'handshaking');
	const isLive = $derived(connState === 'ready');

	onMount(() => {
		connect();
		return () => {
			client?.disconnect('page-unload');
		};
	});
</script>

<header class="top">
	<div class="brand">
		<span class="badge">V</span>
		<div>
			<h1>VARadio</h1>
			<p>虚拟无线电空间 · 协议骨架 M0</p>
		</div>
	</div>

	<div
		class="status"
		class:ok={connState === 'ready'}
		class:busy={isBusy}
		class:bad={connState === 'failed'}
	>
		<span class="dot"></span>
		<strong>{stateLabel[connState]}</strong>
		<span class="detail">{statusDetail}</span>
	</div>
</header>

<main class="layout">
	<div class="col">
		<Panel title="连接" hint="VARP over WSS">
			<label class="field">
				<span>服务端点</span>
				<input bind:value={url} spellcheck="false" autocomplete="off" />
			</label>

			<label class="field">
				<span>渲染档 <em>profile</em></span>
				<select value={profile} onchange={(e) => (profile = Number(e.currentTarget.value))}>
					<option value={0}>THIN · 服务器解调 + Opus</option>
					<option value={1}>STANDARD · 服务器解调 + PCM16</option>
					<option value={2}>IQ · 复数基带，客户端解调</option>
				</select>
			</label>

			<div class="actions">
				<button class="primary" onclick={connect} disabled={isBusy}>连接</button>
				<button onclick={disconnect} disabled={!isBusy && !isLive}>断开</button>
				<button onclick={() => client?.ping()} disabled={!isLive}>PING</button>
			</div>

			{#if lastError}
				<div class="alert" class:recoverable={lastError.recoverable}>
					<strong>{lastError.code}</strong>
					{lastError.message}
					{#if lastError.detail}<span>{lastError.detail}</span>{/if}
				</div>
			{/if}
		</Panel>

		<Panel title="握手" hint="HELLO → WELCOME → AUTH → AUTH_RESULT">
			<ol class="steps">
				{#each steps as step (step.id)}
					<li class={step.state}>
						<span class="mark">{mark(step.state)}</span>
						<div>
							<strong>{step.label}</strong>
							<span>{step.detail}</span>
						</div>
					</li>
				{/each}
			</ol>
		</Panel>

		<Panel title="能力协商" hint={describeCaps(negotiated)}>
			<CapabilityGrid caps={clientCaps} {serverCaps} {negotiated} ontoggle={toggleCap} />
			{#if welcome}
				<p class="note">
					客户端声明 {describeCaps(clientCaps)}；服务端声明 {describeCaps(serverCaps)}； 协商结果
					{negotiated === 0n ? '（空）' : describeCaps(negotiated)}。
				</p>
				{#if negotiated === 0n}
					<p class="note warn">
						协商为空是<b>预期</b>的：M0 服务端只实现了会话平面，尚未声明音频与频谱能力，M1
						起会逐个点亮。
					</p>
				{/if}
			{:else}
				<p class="note">改动会在下一次连接时生效。</p>
			{/if}
		</Panel>
	</div>

	<div class="col">
		<Panel title="会话" hint="WELCOME">
			{#if welcome}
				<dl class="kv">
					<div><dt>服务端</dt><dd class="mono">{welcome.serverId}</dd></div>
					<div><dt>版本</dt><dd class="mono">{welcome.serverVersion}</dd></div>
					<div><dt>协议</dt><dd class="mono">{PROTO_ID}</dd></div>
					<div><dt>会话 ID</dt><dd class="mono">#{welcome.sessionId}</dd></div>
					<div class="wide">
						<dt>仿真时钟</dt>
						<dd class="mono">{fmtSimClock(welcome.simEpochUs, welcome.simOffsetS)}</dd>
					</div>
					<div><dt>时间偏移</dt><dd class="mono">{welcome.simOffsetS} s</dd></div>
					<div>
						<dt>限制</dt>
						<dd class="mono">
							{welcome.limits.maxBandsPerSession} 频段 / {welcome.limits.maxTxPowerW} W
						</dd>
					</div>
				</dl>
				{#if authResult}
					<div class="callsign">
						<span class="label">呼号</span>
						<span class="value">{authResult.callsign}</span>
						<span class="policy">{authResult.callsignPolicy}</span>
					</div>
					<p class="note">
						身份 <code>{authResult.userId}</code>{#if authResult.detail} · {authResult.detail}{/if}
					</p>
				{/if}
			{:else}
				<p class="placeholder">
					尚未收到 WELCOME。连接成功后，服务器身份、仿真时钟与限制会出现在这里。
				</p>
			{/if}
		</Panel>

		<Panel title="时钟与往返" hint="PING / PONG 每 2 s">
			<div class="rtt">
				<span class="big">{rtt ? fmtMs(rtt.last) : '—'}</span>
				<span class="unit">ms</span>
			</div>
			<svg class="spark" viewBox="0 0 200 40" preserveAspectRatio="none" aria-hidden="true">
				{#if spark}
					<polyline points={spark} fill="none" stroke="var(--accent)" stroke-width="1.2" />
				{:else}
					<line x1="0" y1="34" x2="200" y2="34" stroke="var(--line-bright)" stroke-width="1" />
				{/if}
			</svg>
			<dl class="stats">
				<div><dt>最小</dt><dd>{rtt ? fmtMs(rtt.min) : '—'}</dd></div>
				<div><dt>平均</dt><dd>{rtt ? fmtMs(rtt.avg) : '—'}</dd></div>
				<div><dt>最大</dt><dd>{rtt ? fmtMs(rtt.max) : '—'}</dd></div>
				<div><dt>抖动</dt><dd>{rtt ? fmtMs(rtt.jitter) : '—'}</dd></div>
				<div><dt>时钟偏移</dt><dd>{rtt ? fmtMs(rtt.offset) : '—'}</dd></div>
				<div><dt>样本</dt><dd>{rtt ? rtt.count : 0}</dd></div>
			</dl>
		</Panel>

		<Panel title="帧日志" hint={entries.length ? `${entries.length} 帧` : '空'}>
			<FrameLog {entries} />
		</Panel>
	</div>
</main>

<footer>
	<span>VARadio M0 · {PROTO_ID}</span>
	<span>服务器权威 · 协议开放 · 开源 Apache-2.0</span>
</footer>

<style>
	.top {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 24px;
		flex-wrap: wrap;
		padding: 18px 28px;
		border-bottom: 1px solid var(--line);
		background: rgba(10, 12, 16, 0.72);
		backdrop-filter: blur(8px);
		position: sticky;
		top: 0;
		z-index: 10;
	}

	.brand {
		display: flex;
		align-items: center;
		gap: 13px;
	}

	.badge {
		width: 34px;
		height: 34px;
		display: grid;
		place-items: center;
		border-radius: 9px;
		font-weight: 700;
		font-size: 16px;
		color: #1a1206;
		background: linear-gradient(160deg, var(--accent), #c47c07);
		box-shadow: 0 0 22px rgba(255, 176, 32, 0.22);
	}

	h1 {
		font-size: 17px;
		letter-spacing: 0.06em;
	}

	.brand p {
		margin: 1px 0 0;
		font-size: 11.5px;
		color: var(--text-faint);
		letter-spacing: 0.04em;
	}

	.status {
		display: flex;
		align-items: center;
		gap: 9px;
		font-size: 12.5px;
		color: var(--text-dim);
		padding: 6px 14px 6px 11px;
		border: 1px solid var(--line);
		border-radius: 999px;
		background: var(--panel);
		max-width: min(560px, 60vw);
	}

	.status strong {
		color: var(--text);
		font-weight: 600;
		white-space: nowrap;
	}

	.status .detail {
		font-family: var(--mono);
		font-size: 11px;
		color: var(--text-faint);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.dot {
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--text-faint);
		flex: none;
	}

	.status.ok .dot {
		background: var(--ok);
		box-shadow: 0 0 10px var(--ok);
	}

	.status.busy .dot {
		background: var(--accent);
		box-shadow: 0 0 10px var(--accent);
		animation: pulse 1.1s ease-in-out infinite;
	}

	.status.bad .dot {
		background: var(--bad);
		box-shadow: 0 0 10px var(--bad);
	}

	@keyframes pulse {
		50% {
			opacity: 0.35;
		}
	}

	.layout {
		display: grid;
		grid-template-columns: minmax(340px, 1fr) minmax(340px, 1.25fr);
		gap: 16px;
		padding: 20px 28px 28px;
		max-width: 1500px;
		margin: 0 auto;
		align-items: start;
	}

	.col {
		display: flex;
		flex-direction: column;
		gap: 16px;
		min-width: 0;
	}

	.field {
		display: block;
		margin-bottom: 12px;
	}

	.field > span {
		display: block;
		font-size: 10.5px;
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--text-faint);
		margin-bottom: 5px;
	}

	.field em {
		font-family: var(--mono);
		font-style: normal;
		text-transform: none;
		letter-spacing: 0;
		opacity: 0.7;
	}

	.actions {
		display: flex;
		gap: 8px;
		margin-top: 4px;
	}

	.actions button {
		flex: 1;
	}

	.alert {
		margin-top: 12px;
		padding: 9px 11px;
		border-radius: 7px;
		border: 1px solid var(--bad-dim);
		background: rgba(255, 90, 90, 0.07);
		font-size: 12px;
		display: flex;
		flex-direction: column;
		gap: 2px;
	}

	.alert strong {
		font-family: var(--mono);
		color: var(--bad);
		font-size: 11px;
	}

	.alert span {
		color: var(--text-faint);
		font-family: var(--mono);
		font-size: 11px;
	}

	.alert.recoverable {
		border-color: var(--accent-dim);
		background: rgba(255, 176, 32, 0.06);
	}

	.alert.recoverable strong {
		color: var(--accent);
	}

	.steps {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 2px;
	}

	.steps li {
		display: flex;
		gap: 11px;
		align-items: flex-start;
		padding: 7px 8px;
		border-radius: 7px;
		transition: background 140ms ease;
	}

	.steps li + li {
		border-top: 1px solid rgba(255, 255, 255, 0.028);
	}

	.steps li.active {
		background: rgba(255, 176, 32, 0.05);
	}

	.mark {
		font-family: var(--mono);
		font-size: 13px;
		width: 16px;
		text-align: center;
		color: var(--text-faint);
		flex: none;
		line-height: 1.4;
	}

	.steps li.ok .mark {
		color: var(--ok);
	}

	.steps li.active .mark {
		color: var(--accent);
	}

	.steps li.fail .mark {
		color: var(--bad);
	}

	.steps strong {
		display: block;
		font-size: 12.5px;
		font-weight: 600;
		font-family: var(--mono);
		color: var(--text-dim);
	}

	.steps li.ok strong,
	.steps li.active strong {
		color: var(--text);
	}

	.steps div span {
		font-size: 11px;
		color: var(--text-faint);
	}

	.note {
		margin: 10px 0 0;
		font-size: 11.5px;
		color: var(--text-faint);
		line-height: 1.6;
	}

	.note.warn {
		color: #c79a4a;
		padding: 8px 10px;
		border-left: 2px solid var(--accent-dim);
		background: rgba(255, 176, 32, 0.04);
		border-radius: 0 6px 6px 0;
	}

	.note b {
		color: var(--accent);
	}

	.kv {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 10px 18px;
		margin: 0;
	}

	.kv > div {
		min-width: 0;
	}

	.kv .wide {
		grid-column: 1 / -1;
	}

	.kv dt {
		font-size: 10px;
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--text-faint);
	}

	.kv dd {
		margin: 2px 0 0;
		font-size: 12.5px;
		color: var(--text);
		overflow: hidden;
		text-overflow: ellipsis;
	}

	.callsign {
		display: flex;
		align-items: baseline;
		gap: 10px;
		margin-top: 16px;
		padding-top: 14px;
		border-top: 1px solid var(--line);
	}

	.callsign .label {
		font-size: 10px;
		letter-spacing: 0.1em;
		text-transform: uppercase;
		color: var(--text-faint);
	}

	.callsign .value {
		font-family: var(--mono);
		font-size: 24px;
		letter-spacing: 0.06em;
		color: var(--accent);
		text-shadow: 0 0 18px rgba(255, 176, 32, 0.25);
	}

	.callsign .policy {
		font-family: var(--mono);
		font-size: 10.5px;
		color: var(--text-faint);
		border: 1px solid var(--line-bright);
		border-radius: 4px;
		padding: 1px 6px;
	}

	.placeholder {
		margin: 0;
		font-size: 12px;
		color: var(--text-faint);
		line-height: 1.7;
	}

	.rtt {
		display: flex;
		align-items: baseline;
		gap: 7px;
	}

	.big {
		font-family: var(--mono);
		font-size: 34px;
		font-variant-numeric: tabular-nums;
		color: var(--text);
		line-height: 1.1;
	}

	.unit {
		font-family: var(--mono);
		font-size: 12px;
		color: var(--text-faint);
	}

	.spark {
		width: 100%;
		height: 44px;
		margin: 6px 0 12px;
		display: block;
		background: linear-gradient(180deg, rgba(255, 176, 32, 0.05), transparent);
		border-radius: 5px;
		border: 1px solid var(--line);
	}

	.stats {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 10px;
		margin: 0;
	}

	.stats dt {
		font-size: 10px;
		letter-spacing: 0.09em;
		text-transform: uppercase;
		color: var(--text-faint);
	}

	.stats dd {
		margin: 1px 0 0;
		font-family: var(--mono);
		font-size: 14px;
		color: var(--text);
	}

	footer {
		display: flex;
		justify-content: space-between;
		gap: 16px;
		flex-wrap: wrap;
		padding: 16px 28px 26px;
		border-top: 1px solid var(--line);
		font-family: var(--mono);
		font-size: 11px;
		color: var(--text-faint);
	}

	@media (max-width: 1040px) {
		.layout {
			grid-template-columns: 1fr;
			padding: 16px;
		}

		.top {
			padding: 14px 16px;
		}

		.status {
			max-width: 100%;
		}

		footer {
			padding: 14px 16px 22px;
		}
	}
</style>
