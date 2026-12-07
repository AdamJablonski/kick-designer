// Link to a native host that embeds this UI (the plugin's webview). In a plain browser there is no
// host: `connected()` is false and nothing is sent. A host injects `window.kdHost = { post(json), ... }`
// before the page loads; the page pushes a fresh bake whenever the lab changes, and the host may call
// `window.kdHostEvent(name, payload)` (transport position, played notes, parameter changes).
type HostApi = { post(msg: string): void };
const api = (): HostApi | undefined => (globalThis as any).kdHost;
export const connected = () => !!api();
export const sendBake = (json: string) => api()?.post(JSON.stringify({ type: 'bake', bundle: json }));
export const sendMessage = (type: string, payload: unknown) => api()?.post(JSON.stringify({ type, payload }));
/** Host -> page events. Returns an unsubscribe function. */
const subs = new Set<(name: string, payload: any) => void>();
(globalThis as any).kdHostEvent = (name: string, payload: unknown) => subs.forEach(f => f(name, payload));
export const onHostEvent = (f: (name: string, payload: any) => void) => { subs.add(f); return () => subs.delete(f); };
