// Handing a rendered file (WAV, AIFF, Loop WAV) to the DAW. Browser: it downloads as before and a chip
// next to the export buttons can be dragged out (Chrome: onto the desktop / a Finder window, other
// browsers: whatever they accept for a dragged download). Plugin: a web view cannot start a file drag, so the
// file goes to the plugin (`export`), which writes it to a temp folder and answers with its path (`exported`);
// pressing the chip then starts a native drag of that file (`drag`), which a DAW accepts like a file from Finder.
import { connected, onHostEvent, send } from './hostbridge';
import { download, status } from './ui';

const chip = () => document.getElementById('dragchip') as HTMLElement;
let current: { blob: Blob; name: string; mime: string; url: string; path?: string } | null = null;

async function toBase64(blob: Blob) {
  const u = new Uint8Array(await blob.arrayBuffer());
  let s = '';
  for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode(...u.subarray(i, i + 0x8000));
  return btoa(s);
}

/** Offer a rendered file: download (browser) or save for dragging (plugin), and arm the drag chip. */
export async function deliverAudio(blob: Blob, name: string, mime = 'audio/wav') {
  if (current) URL.revokeObjectURL(current.url);
  current = { blob, name, mime, url: URL.createObjectURL(blob) };
  const c = chip();
  c.hidden = false; c.textContent = `⠿ ${name}`; c.classList.remove('wait');
  if (connected()) {
    c.classList.add('wait'); c.title = 'Saving…';
    status(`${name}: saving for the drag…`);
    const mine = current;
    send({ type: 'export', name, data: await toBase64(blob) });
    setTimeout(() => { if (current === mine && !mine.path) status(`${name}: the plugin has not answered the export (no file saved, so there is nothing to drag)`); }, 4000);
  } else {
    c.title = 'Drag into a folder or the desktop (Chrome); the file was also downloaded';
    download(blob, name);
  }
}

export function bindHandoff() {
  const c = chip();
  c.draggable = !connected();
  c.addEventListener('dragstart', e => {
    if (!current || connected()) { e.preventDefault(); return; }
    e.dataTransfer!.setData('DownloadURL', `${current.mime}:${current.name}:${current.url}`);
    e.dataTransfer!.effectAllowed = 'copy';
  });
  // plugin: the native drag has to start while the mouse button is still down
  c.addEventListener('pointerdown', e => {
    if (!connected() || e.button !== 0) return;
    if (!current?.path) { status(current ? 'the file is not saved yet: wait for "ready" (or export again)' : 'export a WAV / AIFF / Loop WAV first'); return; }
    e.preventDefault();
    status('starting the drag…');
    send({ type: 'drag', path: current.path });
  });
  onHostEvent((name, m) => {
    if (name === 'info') {
      const h = document.querySelector('header h1');
      const label = `Kick Lab plugin ${m.version} · ${m.build}`;
      if (h) h.innerHTML = `KICK LAB <small id="buildid" style="font-weight:400;opacity:.7;font-size:11px">${label.replace(/[<&]/g, '')}</small>`;
      document.title = label;
    }
    if (name === 'exported' && current && m.name === current.name) {
      current.path = m.path; c.classList.remove('wait');
      c.title = 'Drag this into your DAW'; status(`${current.name} ready: drag ⠿ into your DAW (saved at ${m.path})`);
    } else if (name === 'export_failed') { c.classList.add('wait'); c.title = String(m.error ?? 'save failed'); status('export failed: ' + (m.error ?? '')); }
    else if (name === 'dragged' && !m.ok) status(`drag did not start (${m.why ?? 'unknown'}); the file is at ${current?.path ?? ''}`);
  });
}
