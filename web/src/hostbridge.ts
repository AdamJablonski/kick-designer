// Link to a native host that embeds this UI (the plugin's web view). In a plain browser there is no
// host: `connected()` is false and nothing is sent. The plugin's web view provides
// `window.sendToPlugin(object)` and calls `window.onPluginMessage(object)`; a test or another host may
// instead provide `window.kdHost = { post(json) }` and call `window.kdHostEvent(name, payload)`.
type HostApi = { post(msg: string): void };
const g = globalThis as any;
const api = (): HostApi | undefined =>
  g.kdHost ?? (typeof g.sendToPlugin === 'function' ? { post: (s: string) => g.sendToPlugin(JSON.parse(s)) } : undefined);
export const connected = () => !!api();
/** Page -> host: `{ type, ...fields }`. */
export const send = (msg: { type: string; [k: string]: unknown }) => api()?.post(JSON.stringify(msg));
/** The lab's resolved sounds (what the plugin plays) and its full state (what the editor restores). */
export const sendBake = (bundle: string, state: string) => send({ type: 'bake', bundle, state });

/** Host -> page events. Returns an unsubscribe function. */
const subs = new Set<(name: string, msg: any) => void>();
const deliver = (name: string, msg: unknown) => subs.forEach(f => f(name, msg));
g.onPluginMessage = (m: any) => m && typeof m.type === 'string' && deliver(m.type, m);
g.kdHostEvent = (name: string, payload: unknown) => deliver(name, payload);
export const onHostEvent = (f: (name: string, msg: any) => void) => { subs.add(f); return () => subs.delete(f); };
