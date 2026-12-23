// Diagnostic add-on for chasing "sound is late in this tab". Injected by serve.py ahead of the lab's own
// script; the lab's code is not changed. It only watches: it wraps a few Web Audio calls, writes what it
// sees to serve.py (and the last entries to localStorage), and adds the "late now" / "on time" buttons.
(() => {
  // the same id after a reload in the same tab: the late state has been seen to survive a reload
  let tab = Math.random().toString(36).slice(2, 7);
  try { tab = sessionStorage.getItem('kd-diag-tab') ?? tab; sessionStorage.setItem('kd-diag-tab', tab); } catch { /* blocked: a new id per load */ }
  const STORE = 'kd-diag-log', KEEP = 1500;
  let queue = [], contexts = [], lastHit = null;
  const ms = () => Math.round(performance.now());
  const log = (ev, data = {}) => queue.push({ at: new Date().toISOString(), tab, up: ms(), ev, ...data });
  const flush = beacon => {
    if (!queue.length) return;
    const body = queue.map(e => JSON.stringify(e)).join('\n') + '\n';
    queue = [];
    try { localStorage.setItem(STORE, (localStorage.getItem(STORE) ?? '').split('\n').concat(body.trim().split('\n')).filter(Boolean).slice(-KEEP).join('\n')); } catch { /* full or blocked: the file still gets it */ }
    if (beacon) navigator.sendBeacon('diag-log', body);
    else fetch('diag-log', { method: 'POST', body }).catch(() => {});
  };
  setInterval(flush, 1000);

  // what the page was doing when something happened: a key, a click, or nothing
  const trigger = () => {
    const e = window.event;
    return { during: e?.type ?? null, key: e?.key ?? null, userActivation: navigator.userActivation?.isActive ?? null, visibility: document.visibilityState, focus: document.hasFocus() };
  };
  const audio = c => {
    const t = c.getOutputTimestamp?.();
    return {
      n: contexts.indexOf(c), state: c.state, time: +c.currentTime.toFixed(3), sampleRate: c.sampleRate,
      baseLatencyMs: c.baseLatency === undefined ? null : +(c.baseLatency * 1000).toFixed(1),
      outputLatencyMs: c.outputLatency === undefined ? null : +(c.outputLatency * 1000).toFixed(1),
      // audio computed but not yet played, by the browser's own account
      unplayedMs: t?.performanceTime ? Math.round((c.currentTime - t.contextTime - (performance.now() - t.performanceTime) / 1000) * 1000) : null,
    };
  };
  const all = () => contexts.filter(c => c.state !== 'closed').map(audio);

  const Native = window.AudioContext ?? window.webkitAudioContext;
  window.AudioContext = class extends Native {
    constructor(...a) {
      const before = trigger();
      super(...a);
      contexts.push(this);
      log('context created', { ...before, ...audio(this) });
      this.addEventListener('statechange', () => log('context state', audio(this)));
    }
    resume() {
      const t0 = performance.now(), was = this.state, p = super.resume();
      p.then(() => { const took = Math.round(performance.now() - t0); if (was !== 'running' || took > 50) log('resume', { was, took, ...trigger(), ...audio(this) }); },
        err => log('resume failed', { error: String(err) }));
      return p;
    }
  };

  // hits: when the lab sends one to the engine, and when the engine reports sound (every 32 ms)
  const post = MessagePort.prototype.postMessage;
  MessagePort.prototype.postMessage = function (m, ...rest) {
    if (m?.type === 'trigger') lastHit = { sent: performance.now() };
    return post.call(this, m, ...rest);
  };
  const Node = window.AudioWorkletNode;
  let lastReport = 0;
  if (Node) window.AudioWorkletNode = class extends Node {
    constructor(...a) {
      super(...a);
      this.port.addEventListener('message', e => {
        if (e.data?.type !== 'peak') return;
        const now = performance.now();
        if (lastReport && now - lastReport > 500) log('engine reports stalled', { gapMs: Math.round(now - lastReport), contexts: all() });
        lastReport = now;
        if (lastHit && e.data.value > 0.001) { log('hit', { engineMs: Math.round(now - lastHit.sent), contexts: all() }); lastHit = null; }
      });
    }
  };

  // things around the page that might put a tab into the late state
  for (const t of ['visibilitychange', 'freeze', 'resume']) document.addEventListener(t, () => log(t, { visibility: document.visibilityState, contexts: all() }));
  for (const t of ['focus', 'blur', 'pageshow', 'pagehide', 'online', 'offline']) window.addEventListener(t, e => { if (e.target === window || e.target === document) log(t, { contexts: all() }); });
  window.addEventListener('pagehide', () => flush(true));
  navigator.mediaDevices?.addEventListener?.('devicechange', () => log('audio devices changed', { contexts: all() }));

  // a clock check every 2 s: a sleeping or throttled page, or an audio clock that stops keeping real time
  let wall = Date.now(), last = new Map(), beats = 0;
  setInterval(() => {
    const now = Date.now(), gap = now - wall;
    wall = now;
    if (gap > 5000) log('page was paused (sleep or background)', { gapMs: gap, contexts: all() });
    for (const c of contexts) {
      const p = last.get(c);
      if (p && c.state === 'running' && gap < 5000) {
        const speed = (c.currentTime - p) / (gap / 1000);
        if (Math.abs(speed - 1) > 0.05) log('audio clock off', { speed: +speed.toFixed(3), ...audio(c) });
      }
      last.set(c, c.currentTime);
    }
    if (++beats % 15 === 0 && contexts.length) log('every 30 s', { contexts: all() });
  }, 2000);

  log('page loaded', { ua: navigator.userAgent, build: document.querySelector('script[type=module]')?.getAttribute('src'), navigation: performance.getEntriesByType('navigation')[0]?.type, visibility: document.visibilityState });

  // the buttons
  let note;
  const mark = what => {
    log(`MARK: ${what}`, { contexts: all() });
    flush();
    note.textContent = `noted "${what}" at ${new Date().toLocaleTimeString()}`;
  };
  addEventListener('DOMContentLoaded', () => {
    const box = document.createElement('div');
    box.style.cssText = 'position:fixed;right:10px;bottom:10px;z-index:99999;background:#ffe14d;color:#000;padding:8px;border:2px solid #000;font:12px ui-monospace,Menlo,monospace;display:flex;gap:6px;align-items:center';
    const button = (text, run) => {
      const b = document.createElement('button');
      b.textContent = text;
      b.style.cssText = 'font:inherit;color:#000;background:#fff;border:1px solid #000;padding:4px 8px;cursor:pointer';
      b.onmousedown = e => e.preventDefault(); // keep Space and the note keys with the lab
      b.onclick = run;
      box.append(b);
    };
    button('It\'s late now (1)', () => mark('late'));
    button('On time (2)', () => mark('on time'));
    button('Copy log', () => { flush(); navigator.clipboard.writeText(localStorage.getItem(STORE) ?? '').then(() => (note.textContent = 'log copied'), () => (note.textContent = 'copy failed')); });
    note = document.createElement('span');
    note.textContent = 'diagnostic copy: recording';
    box.append(note);
    document.body.append(box);
  });
  // 1 and 2 are not lab keys; leave them alone while typing in a field
  addEventListener('keydown', e => {
    if (e.repeat || e.metaKey || e.ctrlKey || e.altKey || e.target instanceof HTMLInputElement && e.target.type !== 'checkbox' && e.target.type !== 'range' || e.target instanceof HTMLTextAreaElement) return;
    if (e.key === '1') mark('late');
    if (e.key === '2') mark('on time');
  });
})();
