// Patch browser: search, filter by group / character, favourites, previous / next / random, audition.
// It only picks a preset and hands it to `load` (the same path as the preset dropdown); playing keys, MIDI and
// the sequencer are untouched.
import { Preset, lab } from '../state';
import { $, status } from '../ui';

const FAV_KEY = 'kd.favs';
const loadFavs = (): Set<string> => { try { return new Set(JSON.parse(localStorage.getItem(FAV_KEY) ?? '[]')); } catch { return new Set(); } };
const saveFavs = (f: Set<string>) => { try { localStorage.setItem(FAV_KEY, JSON.stringify([...f])); } catch { /* storage off: favourites last for the session */ } };

/** Character tags, derived from what a preset is made of and how long it rings (no extra data to maintain). */
export function tagsOf(p: Preset): string[] {
  const m = new Set(p.patch.filter(e => e.enabled).map(e => e.method)), t = new Set<string>();
  const dur = Math.max(...p.patch.map(e => e.delay_ms + e.dur_ms));
  if (m.has('hat') || m.has('rattle') || m.has('shaker') || m.has('cymbal') || m.has('pot')) t.add('hat / noise');
  if (m.has('metal')) t.add('metallic');
  if (m.has('modal') || m.has('reson') || m.has('dispersion')) t.add('resonant');
  if (m.has('fm') || m.has('fm4')) t.add('fm');
  if (m.has('osc') || m.has('duffing') || m.has('cycle') || m.has('tine') || m.has('organ')) t.add('tonal');
  t.add(dur < 250 ? 'short' : dur > 900 ? 'long' : 'medium');
  if (p.patch.length >= 3) t.add('layered');
  return [...t];
}

export function bindBrowser(load: (p: Preset) => void, hit: () => void): (i: number) => void {
  const q = $<HTMLInputElement>('pbq'), g = $<HTMLSelectElement>('pbgroup'), tg = $<HTMLSelectElement>('pbtag');
  const fav = $<HTMLInputElement>('pbfav'), stay = $<HTMLInputElement>('pbstay'), list = $('pblist');
  const favs = loadFavs(), tags = lab.presets.map(tagsOf);
  let cur = -1, view: number[] = [];
  g.add(new Option('all groups', ''));
  [...new Set(lab.presets.map(p => p.group ?? 'Presets'))].forEach(x => g.add(new Option(x, x)));
  tg.add(new Option('any character', ''));
  [...new Set(tags.flat())].sort().forEach(x => tg.add(new Option(x, x)));

  const refresh = () => {
    const words = q.value.toLowerCase().split(/\s+/).filter(Boolean);
    view = lab.presets.map((_, i) => i).filter(i => {
      const p = lab.presets[i], hay = `${p.name} ${p.inspiration} ${p.group ?? ''} ${tags[i].join(' ')}`.toLowerCase();
      return (!g.value || (p.group ?? 'Presets') === g.value) && (!tg.value || tags[i].includes(tg.value))
        && (!fav.checked || favs.has(p.name)) && words.every(w => hay.includes(w));
    });
    list.innerHTML = '';
    for (const i of view) {
      const p = lab.presets[i], row = document.createElement('div');
      row.className = 'pbrow' + (i === cur ? ' cur' : ''); row.dataset.i = String(i);
      const star = document.createElement('button');
      star.textContent = favs.has(p.name) ? '★' : '☆'; star.title = 'Favourite';
      star.onclick = e => { e.stopPropagation(); favs.has(p.name) ? favs.delete(p.name) : favs.add(p.name); saveFavs(favs); refresh(); };
      const nm = document.createElement('span'); nm.className = 'pbname'; nm.textContent = p.name; nm.title = p.inspiration;
      const meta = document.createElement('span'); meta.className = 'pbmeta'; meta.textContent = `${p.group ?? ''} · ${tags[i].join(', ')}`;
      row.append(star, nm, meta);
      row.onclick = () => pick(i);
      list.appendChild(row);
    }
    $('pbcount').textContent = `${view.length} / ${lab.presets.length}`;
  };
  const pick = (i: number) => {
    const p = lab.presets[i]; if (!p) return;
    load(p); $<HTMLSelectElement>('preset').value = String(i);
    show(i);
    hit();
  };
  const step = (d: number) => {
    if (!view.length) { status('patch browser: nothing matches the filter'); return; }
    const at = view.indexOf(cur);
    pick(view[at < 0 ? (d > 0 ? 0 : view.length - 1) : (at + d + view.length) % view.length]);
  };
  const random = () => {
    const pool = (stay.checked && cur >= 0 ? view.filter(i => (lab.presets[i].group ?? '') === (lab.presets[cur].group ?? '')) : view).filter(i => i !== cur);
    if (!pool.length) { status('patch browser: nothing to pick from'); return; }
    pick(pool[Math.floor(Math.random() * pool.length)]);
  };
  const show = (i: number) => {
    cur = i;
    list.querySelectorAll('.pbrow').forEach(r => r.classList.toggle('cur', (r as HTMLElement).dataset.i === String(i)));
    // scroll the list only: scrollIntoView would also scroll the whole window down to the browser
    const row = list.querySelector('.pbrow.cur');
    if (!row) return;
    const r = row.getBoundingClientRect(), box = list.getBoundingClientRect();
    if (r.top < box.top) list.scrollTop -= box.top - r.top;
    else if (r.bottom > box.bottom) list.scrollTop += r.bottom - box.bottom;
  };
  for (const el of [q, g, tg, fav]) el.oninput = refresh;
  $('pbprev').onclick = () => step(-1); $('pbnext').onclick = () => step(1); $('pbrand').onclick = random;
  $('pbclear').onclick = () => { q.value = ''; g.value = ''; tg.value = ''; fav.checked = false; refresh(); };
  // arrow keys step through the list while the search box or list has focus (the play keys are not touched)
  q.onkeydown = e => { if (e.key === 'ArrowDown') { e.preventDefault(); step(1); } else if (e.key === 'ArrowUp') { e.preventDefault(); step(-1); } };
  refresh();
  /** Mark preset `i` as the current one without loading it. */
  return show;
}
