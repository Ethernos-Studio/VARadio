#!/usr/bin/env node
/**
 * Screenshot a page through CDP with *real* wall-clock waiting.
 *
 * Chrome's `--screenshot` switches on virtual time, which makes timers fire in
 * a burst and produces nonsense for anything that measures latency. This tool
 * drives a headless browser over the DevTools protocol instead, so a page that
 * measures round-trip time measures it correctly.
 *
 * Usage:
 *   node tools/screenshot.mjs <url> <out.png> [width] [height] [waitMs]
 *
 * Environment:
 *   EDGE_PATH  path to msedge.exe / chrome.exe
 */

import { spawn } from 'node:child_process';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const [, , url, outPath, widthArg, heightArg, waitArg] = process.argv;

if (!url || !outPath) {
	console.error('usage: node tools/screenshot.mjs <url> <out.png> [width] [height] [waitMs]');
	process.exit(2);
}

const width = Number(widthArg ?? 1480);
const height = Number(heightArg ?? 1040);
const waitMs = Number(waitArg ?? 6000);
const port = 9333 + Math.floor(Math.random() * 400);
const native_width = 1800;
const native_height = 1200;

const edge =
	process.env.EDGE_PATH ??
	'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe';

const profile = mkdtempSync(join(tmpdir(), 'varadio-shot-'));

const browser = spawn(
	edge,
	[
		'--headless=new',
		'--disable-gpu',
		'--hide-scrollbars',
		'--no-first-run',
		'--no-default-browser-check',
		'--disable-extensions',
		'--disable-features=Translate,MediaRouter',
		// A synthetic microphone, so a page that asks for one does not fail with
		// NOT_FOUND in a headless profile. It also auto-accepts the permission
		// prompt, which no one can answer in a screenshot run.
		'--use-fake-device-for-media-stream',
		...(process.env.SHOT_FAKE_AUDIO
			? [`--use-file-for-fake-audio-capture=${process.env.SHOT_FAKE_AUDIO}`]
			: []),
		'--use-fake-ui-for-media-stream',
		'--autoplay-policy=no-user-gesture-required',
		`--remote-debugging-port=${port}`,
		`--user-data-dir=${profile}`,
		`--window-size=${native_width},${native_height}`,
		'about:blank'
	],
	{ stdio: 'ignore' }
);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitForDevtools() {
	for (let attempt = 0; attempt < 80; attempt += 1) {
		try {
			const response = await fetch(`http://127.0.0.1:${port}/json/version`);
			if (response.ok) return;
		} catch {
			// not up yet
		}
		await sleep(150);
	}
	throw new Error('devtools endpoint never came up');
}

class Cdp {
	#id = 0;
	#pending = new Map();

	constructor(socket) {
		this.socket = socket;
		socket.addEventListener('message', (event) => {
			const message = JSON.parse(event.data);
			if (message.id && this.#pending.has(message.id)) {
				this.#pending.get(message.id)(message);
				this.#pending.delete(message.id);
			}
		});
	}

	send(method, params = {}) {
		const id = ++this.#id;
		return new Promise((resolve, reject) => {
			this.#pending.set(id, (message) =>
				message.error ? reject(new Error(`${method}: ${message.error.message}`)) : resolve(message.result)
			);
			this.socket.send(JSON.stringify({ id, method, params }));
		});
	}
}

async function connect(wsUrl) {
	const socket = new WebSocket(wsUrl);
	await new Promise((resolve, reject) => {
		socket.addEventListener('open', resolve, { once: true });
		socket.addEventListener('error', () => reject(new Error('cdp socket failed')), { once: true });
	});
	return new Cdp(socket);
}

async function main() {
	await waitForDevtools();

	const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
	const page = targets.find((t) => t.type === 'page');
	if (!page) throw new Error('no page target');

	const cdp = await connect(page.webSocketDebuggerUrl);

	await cdp.send('Page.enable');
	await cdp.send('Runtime.enable');
	await cdp.send('Emulation.setDeviceMetricsOverride', {
		width,
		height,
		deviceScaleFactor: 1,
		mobile: false
	});

	await cdp.send('Page.navigate', { url });
	await sleep(waitMs);

	// Optional: click somewhere and then read a value back. Used to prove that
	// a page which needs a gesture actually responds to one.
	if (process.env.SHOT_CLICK) {
		const [x, y] = process.env.SHOT_CLICK.split(',').map(Number);
		for (const type of ['mousePressed', 'mouseReleased']) {
			await cdp.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 });
		}
		await sleep(Number(process.env.SHOT_AFTER_CLICK_MS ?? 2500));
	}
	// Optional: press, move in steps, release. The only way to tell a drag from
	// a click from the outside.
	if (process.env.SHOT_DRAG) {
		const [x1, y1, x2, y2] = process.env.SHOT_DRAG.split(',').map(Number);
		await cdp.send('Input.dispatchMouseEvent', {
			type: 'mousePressed', x: x1, y: y1, button: 'left', clickCount: 1
		});
		const steps = 12;
		for (let i = 1; i <= steps; i += 1) {
			await cdp.send('Input.dispatchMouseEvent', {
				type: 'mouseMoved',
				x: x1 + ((x2 - x1) * i) / steps,
				y: y1 + ((y2 - y1) * i) / steps,
				button: 'left',
				buttons: 1
			});
			await sleep(25);
		}
		await cdp.send('Input.dispatchMouseEvent', {
			type: 'mouseReleased', x: x2, y: y2, button: 'left', clickCount: 1
		});
		await sleep(400);
	}	if (process.env.SHOT_EVAL) {		const result = await cdp.send('Runtime.evaluate', {
			expression: process.env.SHOT_EVAL,
			returnByValue: true,
			awaitPromise: true
		});
		console.log(`eval: ${JSON.stringify(result?.result?.value)}`);
	}

	const { data } = await cdp.send('Page.captureScreenshot', { format: 'png', fromSurface: true });
	writeFileSync(outPath, Buffer.from(data, 'base64'));

	const consoleErrors = await cdp.send('Runtime.evaluate', {
		expression: 'window.__varadioErrors ? JSON.stringify(window.__varadioErrors) : "[]"',
		returnByValue: true
	});
	console.log(`saved ${outPath}`);
	if (consoleErrors?.result?.value && consoleErrors.result.value !== '[]') {
		console.log(`page errors: ${consoleErrors.result.value}`);
	}
}

main()
	.catch((error) => {
		console.error(`screenshot failed: ${error.message}`);
		process.exitCode = 1;
	})
	.finally(async () => {
		try {
			browser.kill();
		} catch {
			// already gone
		}
		await sleep(300);
	});
