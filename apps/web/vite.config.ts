import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

/**
 * Where the Rust daemon listens during development. The Vite dev server
 * proxies `/ws` and `/healthz` there, so the browser sees a single origin and
 * the client needs no CORS or absolute URLs.
 */
const backend = process.env.VARADIO_BACKEND ?? 'http://127.0.0.1:8080';
const wsBackend = backend.replace(/^http/, 'ws');

export default defineConfig({
	plugins: [
		sveltekit({
			compilerOptions: {
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			// The client is a single-page radio: no server-side rendering, and the
			// daemon serves `build/` directly with `--static-dir`.
			adapter: adapter({ fallback: 'index.html' })
		})
	],
	server: {
		port: 5173,
		proxy: {
			'/ws': { target: wsBackend, ws: true, changeOrigin: true },
			'/healthz': { target: backend, changeOrigin: true }
		}
	}
});
