// The client is a single-page app served as static files by `varadiod`.
// No SSR: there is nothing to render on the server, and the WebSocket only
// exists in the browser.
export const ssr = false;
export const prerender = false;
