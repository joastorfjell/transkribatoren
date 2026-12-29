'use strict';
const { invoke, convertFileSrc } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const dialog = window.__TAURI__.dialog;
const $ = (id) => document.getElementById(id);
const FARGER = ['#0c8a78', '#c2571a', '#5b62c9', '#a83a79', '#6f8a1d', '#2b7fb8', '#96652b', '#8450b0'];
const farge = (i) => FARGER[i % FARGER.length];

let info, prosjekt, boker = [];

// ---------- Småting ----------
const klokke = (s) => {
  s = Math.max(0, Math.floor(s));
  const d = (n) => String(n).padStart(2, '0');
  return (s >= 3600 ? d(Math.floor(s / 3600)) + ':' : '') + d(Math.floor(s / 60) % 60) + ':' + d(s % 60);
};
function el(tag, egenskaper = {}, ...barn) {
  const e = Object.assign(document.createElement(tag), egenskaper);
  e.append(...barn);
  return e;
}
let beskjedTid;
function beskjed(t) {
  $('beskjed').textContent = t;
  $('beskjed').hidden = false;
  clearTimeout(beskjedTid);
  beskjedTid = setTimeout(() => ($('beskjed').hidden = true), 3000 + t.length * 50);
}
/** Kjører noe asynkront og viser feilen til brukeren om det går galt. */
const trygt = (f) => async (...a) => {
  try { return await f(...a); } catch (e) { beskjed(String(e?.message ?? e)); }
};
const paa = (id, f, type = 'click') => $(id).addEventListener(type, trygt(f));
function vis(side) {
  for (const s of ['hjem', 'oppsett', 'jobb', 'editor']) $(s).hidden = s !== side;
}
function spor(tekst, ja) {
  $('sp-tekst').textContent = tekst;
  $('sp-ja').textContent = ja;
  $('d-spor').returnValue = '';
  $('d-spor').showModal();
  return new Promise((r) => $('d-spor').addEventListener('close', () => r($('d-spor').returnValue === 'ja'), { once: true }));
}
$('sp-ja').onclick = () => $('d-spor').close('ja');
$('sp-nei').onclick = () => $('d-spor').close('');
const husk = {
  les: (n, std) => localStorage.getItem(n) ?? std,
  skriv: (n, v) => localStorage.setItem(n, v),
};

// ---------- Hjem ----------
async function hjem() {
  document.activeElement?.blur();
  if (prosjekt) await lagreNaa();
  $('lyd').pause();
  $('o-lyd').pause();
  prosjekt = null;
  const liste = await invoke('prosjekter');
  $('liste').replaceChildren(...liste.map((p) => {
    const naar = new Date(p.opprettet).toLocaleString('nb', { dateStyle: 'medium', timeStyle: 'short' });
    const hva = p.ferdig ? [...new Set(p.talere)].join(', ') : 'Ikke transkribert ennå';
    return el('li', {},
      el('button', { className: 'aapne', onclick: trygt(() => aapne(p.id)) },
        el('b', { textContent: p.tittel }), el('small', { textContent: `${naar} · ${klokke(p.varighet)} · ${hva}` })),
      el('button', { textContent: 'Slett', onclick: trygt(async () => {
        if (!(await spor(`Slette «${p.tittel}» med lydopptak og transkripsjon? Dette kan ikke angres.`, 'Slett'))) return;
        await invoke('slett', { id: p.id });
        await hjem();
      }) }));
  }));
  $('tomt').hidden = liste.length > 0;
  vis('hjem');
}
async function aapne(id) {
  prosjekt = await invoke('hent', { id });
  prosjekt.modell ? await editor() : await oppsett();
}
document.querySelectorAll('[data-hjem]').forEach((b) => b.addEventListener('click', trygt(hjem)));

async function importer(sti) {
  $('j-tittel').textContent = 'Leser filen';
  $('j-talere-rad').hidden = true;
  $('j-avbryt').hidden = true;
  $('j-tale').value = 0;
  $('j-tekst').textContent = $('j-tid').textContent = '';
  vis('jobb');
  try {
    prosjekt = await invoke('importer', { sti });
    await oppsett();
  } catch (e) {
    await hjem();
    throw e;
  }
}
paa('aapne-fil', async () => {
  const sti = await dialog.open({ filters: [
    { name: 'Lyd og video', extensions: ['wav', 'mp3', 'm4a', 'aac', 'flac', 'ogg', 'opus', 'oga', 'aiff', 'caf', 'wma', 'mp4', 'm4v', 'mov', 'mkv', 'webm', 'avi', 'wmv'] },
    { name: 'Alle filer', extensions: ['*'] }] });
  if (sti) await importer(sti);
});
listen('import', (e) => ($('j-tale').value = e.payload));
listen('tauri://drag-enter', () => ($('slipp').hidden = $('hjem').hidden));
listen('tauri://drag-leave', () => ($('slipp').hidden = true));
listen('tauri://drag-drop', trygt(async (e) => {
  $('slipp').hidden = true;
  if (!$('hjem').hidden && !document.querySelector('dialog[open]') && e.payload.paths[0]) await importer(e.payload.paths[0]);
}));

// ---------- Opptak ----------
let opptakTikk;
paa('ta-opp', async () => {
  const naa = new Date().toLocaleString('nb', { dateStyle: 'short', timeStyle: 'short' });
  $('op-tittel').value = `Opptak ${naa}`;
  info.mikrofoner = (await invoke('info')).mikrofoner;
  $('op-mik').replaceChildren(...info.mikrofoner.map((m) => new Option(m)), new Option('Ingen (bare PC-lyd)', ''));
  $('op-pc').checked = husk.les('pclyd', '0') === '1';
  $('op-valg').hidden = false;
  $('op-gaar').hidden = true;
  $('d-opptak').showModal();
});
$('op-valg').addEventListener('submit', trygt(async (e) => {
  if (e.submitter?.id !== 'op-start') return;
  e.preventDefault();
  const pcLyd = $('op-pc').checked;
  await invoke('start_opptak', { tittel: $('op-tittel').value.trim() || 'Opptak', mikrofon: $('op-mik').value || null, pcLyd });
  husk.skriv('pclyd', pcLyd ? '1' : '0');
  $('op-valg').hidden = true;
  $('op-gaar').hidden = false;
  $('op-varsel').hidden = true;
  let stille = 0;
  opptakTikk = setInterval(async () => {
    const s = await invoke('opptaksstatus');
    if (!s) return;
    $('op-tid').textContent = klokke(s.sekunder);
    $('op-niva').value = Math.sqrt(s.niva);
    stille = s.niva < 0.001 ? stille + 1 : 0;
    $('op-varsel').textContent = s.brutt ? 'En lydenhet ble koblet fra. Stopp for å beholde det som er tatt opp.' : 'Ingen lyd registreres. Er riktig mikrofon valgt?';
    $('op-varsel').hidden = !(s.brutt || stille > 40);
  }, 100);
}));
$('d-opptak').addEventListener('cancel', (e) => { if (!$('op-gaar').hidden) e.preventDefault(); });
paa('op-stopp', async () => {
  clearInterval(opptakTikk);
  prosjekt = await invoke('stopp_opptak');
  $('d-opptak').close();
  await oppsett();
});

// ---------- Oppsett ----------
async function hentBoker(valgt) {
  boker = await invoke('ordboker');
  $('o-ordbok').replaceChildren(new Option('Ingen', ''), ...boker.map((b) => new Option(b.navn, b.navn)));
  $('o-ordbok').value = boker.some((b) => b.navn === valgt) ? valgt : '';
}
async function oppsett() {
  $('o-tittel').value = prosjekt.tittel;
  $('o-lyd').src = convertFileSrc(await invoke('lydfil', { id: prosjekt.id }));
  await hentBoker(prosjekt.ordbok ?? husk.les('ordbok', ''));
  $('o-advarsel').hidden = !prosjekt.modell;
  passModell();
  vis('oppsett');
}
// NB-Whisper kan bare norsk: engelsk tale blir oversatt i stedet for transkribert.
function passModell() {
  const norsk = ['no', 'nn'].includes($('o-sprak').value), nb = (m) => m.startsWith('nb-');
  if (!norsk && nb($('o-modell').value)) $('o-modell').value = info.modeller.find((m) => !nb(m)) ?? $('o-modell').value;
  $('o-modellhjelp').textContent = nb($('o-modell').value)
    ? (norsk ? 'Best på vanlig norsk og dialekt.' : 'Denne modellen oversetter andre språk til norsk.')
    : 'Raskest. Best når det er mange engelske uttrykk eller en viktig ordbok.';
}
$('o-sprak').onchange = $('o-modell').onchange = passModell;
paa('o-start', async () => {
  const v = { ordbok: $('o-ordbok').value, sprak: $('o-sprak').value, modell: $('o-modell').value, gpu: $('o-gpu').value };
  Object.entries(v).forEach(([n, x]) => husk.skriv(n, x));
  $('o-lyd').pause();
  prosjekt.tittel = $('o-tittel').value.trim() || prosjekt.tittel;
  await invoke('lagre', { prosjekt });
  $('j-tittel').textContent = prosjekt.tittel;
  $('j-talere-rad').hidden = $('o-talere').value === '1';
  $('j-avbryt').hidden = false;
  $('j-avbryt').disabled = false;
  $('j-tale').value = $('j-talere').value = 0;
  $('j-tekst').textContent = '';
  $('j-tid').textContent = 'Laster språkmodellen';
  vis('jobb');
  const start = Date.now();
  let gammel = prosjekt;
  const slutt = await listen('fremdrift', ({ payload: f }) => {
    $('j-tale').value = f.tale;
    $('j-talere').value = f.talere;
    if (f.tekst) {
      const boks = $('j-tekst'), nederst = boks.scrollHeight - boks.scrollTop - boks.clientHeight < 40;
      boks.append(f.tekst + ' ');
      if (nederst) boks.scrollTop = boks.scrollHeight;
    }
    const brukt = (Date.now() - start) / 1000;
    if (f.tale >= 1) $('j-tid').textContent = f.talere < 1 ? 'Teksten er klar. Venter på talerskillingen.' : 'Setter sammen';
    else if (f.tale > 0.03) $('j-tid').textContent = `Omtrent ${klokke((brukt / f.tale) * (1 - f.tale))} igjen`;
  });
  try {
    prosjekt = await invoke('transkriber', { id: prosjekt.id, modell: v.modell, ordbok: v.ordbok || null,
      innstillinger: { sprak: v.sprak, antall_talere: +$('o-talere').value, bruk_gpu: v.gpu === '1' } });
    await editor();
  } catch (e) {
    prosjekt = gammel;
    await oppsett();
    if (String(e) !== 'Avbrutt') throw e;
  } finally {
    slutt();
  }
});
paa('j-avbryt', async () => {
  $('j-avbryt').disabled = true;
  $('j-tid').textContent = 'Avbryter. Talerskillingen må fullføres først.';
  await invoke('avbryt');
});

// ---------- Editor ----------
let angre = [], lagreTid, endret = false;
const tekstAv = (y) => y.ord.map((o) => o.t).join(' ');
const avsnitt = (i) => $('tekst').children[i]?.querySelector('.avsnitt');

async function editor() {
  angre = [];
  endret = false;
  $('e-tittel').value = prosjekt.tittel;
  $('e-lagret').textContent = '';
  $('s-finn').value = $('s-erstatt').value = '';
  $('s-husk').checked = false;
  $('s-husk').disabled = !prosjekt.ordbok;
  boker = await invoke('ordboker');
  $('lyd').src = convertFileSrc(await invoke('lydfil', { id: prosjekt.id }));
  $('lyd').playbackRate = +$('l-fart').value;
  $('l-pos').max = prosjekt.varighet;
  $('l-lengde').textContent = klokke(prosjekt.varighet);
  tegn();
  $('tekst').scrollTop = 0;
  vis('editor');
}
let tegner = false;
function tegn() {
  // Når et avsnitt med fokus fjernes, utløses focusout. Teksten der er allerede bokført.
  tegner = true;
  $('tekst').replaceChildren(...prosjekt.ytringer.map(tegnYtring));
  tegner = false;
  if (!prosjekt.ytringer.length) $('tekst').append(el('p', { className: 'dus', textContent: 'Fant ingen tale i opptaket.' }));
  tegnTalere();
  sok(false);
  aktiv = null;
}
function fyll(boks, y) {
  boks.replaceChildren();
  y.ord.forEach((o, k) => {
    if (k) boks.append(' ');
    const s = el('span', { className: 'ord', textContent: o.t });
    s.dataset.k = k;
    if (o.original) { s.classList.add('rettet'); s.title = `Modellen skrev: ${o.original}`; }
    else if (o.forslag) { s.classList.add('forslag'); s.title = `Mente du ${o.forslag}?`; }
    else if (o.p < 0.35) { s.classList.add('usikker'); s.title = `Modellen er usikker (${Math.round(o.p * 100)} %)`; }
    boks.append(s);
  });
}
function tegnYtring(y, i) {
  const start = y.ord[0]?.start ?? 0;
  const boks = el('div', { className: 'avsnitt', contentEditable: 'plaintext-only', spellcheck: false });
  fyll(boks, y);
  const hvem = el('button', { className: 'hvem', textContent: prosjekt.talere[y.taler], title: 'Bytt taler' });
  hvem.style.setProperty('--farge', farge(y.taler));
  const rad = el('div', { className: 'ytring' }, el('button', { className: 'tid', textContent: klokke(start), title: 'Spill herfra' }), hvem, boks);
  rad.classList.toggle('samme', prosjekt.ytringer[i - 1]?.taler === y.taler);
  return rad;
}
const indeks = (node) => [...$('tekst').children].indexOf(node.closest('.ytring'));

function tegnTalere() {
  const tid = prosjekt.talere.map(() => 0);
  for (const y of prosjekt.ytringer) if (y.ord.length) tid[y.taler] += y.ord.at(-1).slutt - y.ord[0].start;
  const sum = tid.reduce((a, b) => a + b, 0) || 1;
  const forslag = el('datalist', { id: 'navneforslag' }, ...(boker.find((b) => b.navn === prosjekt.ordbok)?.talere ?? []).map((n) => new Option(n)));
  $('talere').replaceChildren(forslag, ...prosjekt.talere.map((n, i) => {
    const inn = el('input', { value: n });
    inn.setAttribute('list', 'navneforslag');
    inn.setAttribute('aria-label', `Navn på taler ${i + 1}`);
    inn.onfocus = () => inn.select();
    inn.onchange = () => navngi(i, inn.value.trim());
    inn.onkeydown = (e) => { if (e.key === 'Enter') inn.blur(); };
    const li = el('li', {}, el('i'), inn, el('button', { textContent: 'Hør', title: 'Spill et eksempel', onclick: () => horTaler(i) }),
      el('small', { textContent: `${Math.round((100 * tid[i]) / sum)} % av taletiden` }));
    li.style.setProperty('--farge', farge(i));
    return li;
  }));
}
function navngi(i, navn) {
  if (!navn || navn === prosjekt.talere[i]) return tegnTalere();
  husAngre();
  const lik = prosjekt.talere.findIndex((n, j) => j !== i && n.toLowerCase() === navn.toLowerCase());
  if (lik >= 0) {
    for (const y of prosjekt.ytringer) {
      if (y.taler === i) y.taler = lik;
      if (y.taler > i) y.taler--;
    }
    prosjekt.talere.splice(i, 1);
  } else prosjekt.talere[i] = navn;
  merkEndret();
  tegn();
}
function horTaler(i) {
  let best = null;
  for (const y of prosjekt.ytringer) {
    if (y.taler === i && y.ord.length && (!best || y.ord.at(-1).slutt - y.ord[0].start > best.ord.at(-1).slutt - best.ord[0].start)) best = y;
  }
  if (best) spillFra(best.ord[0].start);
}
paa('t-ny', () => {
  husAngre();
  let n = prosjekt.talere.length + 1;
  while (prosjekt.talere.includes(`Taler ${n}`)) n++;
  prosjekt.talere.push(`Taler ${n}`);
  merkEndret();
  tegnTalere();
  $('talere').lastElementChild.querySelector('input').focus();
});

function meny(ved, valg) {
  $('meny').replaceChildren(...valg.map(([tekst, f, fg]) => {
    const b = el('button', { onclick: () => { $('meny').hidePopover(); f(); } });
    if (fg) { b.append(el('i')); b.style.setProperty('--farge', fg); }
    b.append(tekst);
    return b;
  }));
  $('meny').showPopover();
  const r = ved.getBoundingClientRect(), m = $('meny').getBoundingClientRect();
  $('meny').style.left = Math.min(r.left, innerWidth - m.width - 8) + 'px';
  $('meny').style.top = (r.bottom + m.height + 8 > innerHeight ? r.top - m.height - 4 : r.bottom + 4) + 'px';
}
$('tekst').addEventListener('click', (e) => {
  const i = e.target.closest('.ytring') ? indeks(e.target) : -1;
  if (i < 0) return;
  const y = prosjekt.ytringer[i];
  if (e.target.closest('.tid')) return spillFra(y.ord[0]?.start ?? 0);
  if (e.target.closest('.hvem')) {
    const bytt = (t) => { husAngre(); y.taler = t; merkEndret(); tegn(); };
    return meny(e.target, [...prosjekt.talere.map((n, t) => [n, () => bytt(t), farge(t)]),
      ['Ny taler', () => { bytt(prosjekt.talere.push(`Taler ${prosjekt.talere.length + 1}`) - 1); }]]);
  }
  const o = y.ord[e.target.dataset.k];
  if (!o || e.target.textContent !== o.t) return;
  if (e.ctrlKey) return spillFra(o.start);
  if (e.target.classList.contains('forslag')) {
    const rent = o.t.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '');
    meny(e.target, [
      [`Bytt til «${o.forslag}»`, () => { bokfor(i); husAngre(); o.t = o.t.replace(rent, () => o.forslag); o.p = 1; delete o.forslag; merkEndret(); fyll(avsnitt(i), y); }],
      [`Bytt alle «${rent}»`, () => erstattAlle(rent, o.forslag, true)],
      ['Behold', () => { delete o.forslag; merkEndret(); fyll(avsnitt(i), y); }],
    ]);
  }
});

// Redigering: teksten i avsnittet flettes tilbake i ordlisten, slik at tidskodene overlever.
function flett(ord, tekst) {
  const nye = tekst.split(/\s+/).filter(Boolean);
  let a = 0, b = 0;
  while (a < ord.length && a < nye.length && ord[a].t === nye[a]) a++;
  while (b < ord.length - a && b < nye.length - a && ord.at(-1 - b).t === nye.at(-1 - b)) b++;
  if (a === ord.length && a === nye.length) return null;
  const ut = ord.slice(a, ord.length - b), inn = nye.slice(a, nye.length - b);
  const start = ut[0]?.start ?? ord[a - 1]?.slutt ?? ord[a]?.start ?? 0;
  const slutt = ut.at(-1)?.slutt ?? ord[a]?.start ?? start;
  const steg = Math.max(0, slutt - start) / (inn.length || 1);
  const midt = inn.map((t, k) => {
    if (ut.length === inn.length) return ut[k].t === t ? ut[k] : { t, start: ut[k].start, slutt: ut[k].slutt, p: 1 };
    return { t, start: start + k * steg, slutt: start + (k + 1) * steg, p: 1 };
  });
  return [...ord.slice(0, a), ...midt, ...ord.slice(ord.length - b)];
}
/** Bokfører det brukeren har skrevet i avsnitt i. Tomme avsnitt fjernes. */
function bokfor(i) {
  const boks = avsnitt(i), y = prosjekt.ytringer[i];
  if (!boks || !y) return false;
  const nye = flett(y.ord, boks.textContent);
  if (!nye) return false;
  husAngre();
  y.ord = nye;
  merkEndret();
  if (!nye.length) { prosjekt.ytringer.splice(i, 1); tegn(); return true; }
  fyll(boks, y);
  return true;
}
$('tekst').addEventListener('focusout', (e) => {
  if (tegner || !prosjekt) return;
  if (e.target.classList?.contains('avsnitt') && bokfor(indeks(e.target))) { tegnTalere(); sok(false); }
});
$('tekst').addEventListener('input', () => merkEndret());

function markor(boks) {
  const r = getSelection().getRangeAt(0).cloneRange();
  r.setStart(boks, 0);
  return r.toString();
}
function settMarkor(boks, tegnNr) {
  boks.focus();
  const w = document.createTreeWalker(boks, NodeFilter.SHOW_TEXT);
  let n;
  while ((n = w.nextNode())) {
    if (tegnNr <= n.length) return getSelection().collapse(n, tegnNr);
    tegnNr -= n.length;
  }
}
$('tekst').addEventListener('keydown', (e) => {
  const boks = e.target.closest('.avsnitt');
  if (!boks) return;
  const i = indeks(boks);
  if (e.key === 'Enter') {
    e.preventDefault();
    const antall = markor(boks).split(/\s+/).filter(Boolean).length;
    bokfor(i);
    const y = prosjekt.ytringer[i];
    if (!y || antall < 1 || antall >= y.ord.length) return;
    husAngre();
    prosjekt.ytringer.splice(i + 1, 0, { taler: y.taler, ord: y.ord.splice(antall) });
    merkEndret();
    tegn();
    settMarkor(avsnitt(i + 1), 0);
  } else if (e.key === 'Backspace' && i > 0 && getSelection().isCollapsed && markor(boks) === '') {
    e.preventDefault();
    if (bokfor(i) && !prosjekt.ytringer[i]) return;
    husAngre();
    const forrige = prosjekt.ytringer[i - 1], lengde = tekstAv(forrige).length;
    forrige.ord.push(...prosjekt.ytringer.splice(i, 1)[0].ord);
    merkEndret();
    tegn();
    settMarkor(avsnitt(i - 1), lengde);
  }
});

// Angre og lagring
function husAngre() {
  angre.push(JSON.stringify([prosjekt.talere, prosjekt.ytringer]));
  if (angre.length > 50) angre.shift();
}
function merkEndret() {
  endret = true;
  $('e-lagret').textContent = '';
  clearTimeout(lagreTid);
  lagreTid = setTimeout(trygt(lagreNaa), 1500);
}
async function lagreNaa() {
  clearTimeout(lagreTid);
  if (!endret || !prosjekt) return;
  const boks = document.activeElement?.closest?.('.avsnitt');
  let sendes = prosjekt;
  if (boks) {
    // Lagre det som skrives akkurat nå uten å flytte markøren.
    const i = indeks(boks), ord = flett(prosjekt.ytringer[i].ord, boks.textContent);
    if (ord) sendes = { ...prosjekt, ytringer: prosjekt.ytringer.with(i, { ...prosjekt.ytringer[i], ord }) };
  }
  endret = false;
  try {
    await invoke('lagre', { prosjekt: sendes });
    $('e-lagret').textContent = 'Lagret';
  } catch (e) {
    endret = true;
    throw e;
  }
}
paa('e-tittel', () => { prosjekt.tittel = $('e-tittel').value.trim() || prosjekt.tittel; $('e-tittel').value = prosjekt.tittel; merkEndret(); }, 'change');
paa('e-igjen', async () => { await lagreNaa(); $('lyd').pause(); await oppsett(); });

// Søk og erstatt
let treff = [], treffNr = -1;
const kunOrd = (s) => new RegExp('(?<![\\p{L}\\p{N}])' + s.trim().split(/\s+/).map((d) => d.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('\\s+') + '(?![\\p{L}\\p{N}])', 'giu');
function sok(hopp = true) {
  CSS.highlights.clear();
  treff = [];
  treffNr = -1;
  const q = $('s-finn').value.trim().toLowerCase();
  if (q) {
    [...$('tekst').querySelectorAll('.avsnitt')].forEach((boks) => {
      const tekst = boks.textContent.toLowerCase();
      const noder = [];
      const w = document.createTreeWalker(boks, NodeFilter.SHOW_TEXT);
      for (let n, p = 0; (n = w.nextNode()); p += n.length) noder.push([p, n]);
      const punkt = (p) => { const [s, n] = noder.findLast((x) => x[0] <= p); return [n, Math.min(p - s, n.length)]; };
      for (let p = tekst.indexOf(q); p >= 0; p = tekst.indexOf(q, p + q.length)) {
        const r = new Range();
        r.setStart(...punkt(p));
        r.setEnd(...punkt(p + q.length));
        treff.push(r);
      }
    });
    if (treff.length) CSS.highlights.set('treff', new Highlight(...treff));
  }
  $('s-antall').textContent = q ? `${treff.length} treff` : '';
  if (hopp && treff.length) nesteTreff(1);
}
function nesteTreff(d) {
  if (!treff.length) return;
  treffNr = (treffNr + d + treff.length) % treff.length;
  CSS.highlights.set('valgt', new Highlight(treff[treffNr]));
  treff[treffNr].startContainer.parentElement.scrollIntoView({ block: 'center' });
  $('s-antall').textContent = `${treffNr + 1} av ${treff.length}`;
}
$('s-finn').oninput = () => sok();
$('s-finn').onkeydown = (e) => { if (e.key === 'Enter') nesteTreff(e.shiftKey ? -1 : 1); };
function erstattAlle(fra, til, stille) {
  const re = kunOrd(fra);
  let antall = 0;
  const foer = JSON.stringify([prosjekt.talere, prosjekt.ytringer]);
  for (const y of prosjekt.ytringer) {
    const ny = tekstAv(y).replace(re, () => (antall++, til));
    y.ord = flett(y.ord, ny) ?? y.ord;
  }
  if (!antall) return beskjed(`Fant ikke «${fra}» som eget ord.`), 0;
  angre.push(foer);
  prosjekt.ytringer = prosjekt.ytringer.filter((y) => y.ord.length);
  merkEndret();
  tegn();
  beskjed(`Erstattet ${antall} ${antall === 1 ? 'sted' : 'steder'}.`);
  return antall;
}
paa('s-alle', async () => {
  const fra = $('s-finn').value.trim(), til = $('s-erstatt').value.trim();
  if (!fra || !til) return beskjed('Fyll ut både «Søk» og «Erstatt med».');
  if (!erstattAlle(fra, til) || !$('s-husk').checked) return;
  const bok = (await invoke('ordboker')).find((b) => b.navn === prosjekt.ordbok);
  if (!bok) throw 'Ordboken som ble brukt, finnes ikke lenger.';
  let t = bok.termer.find((x) => x.term === til);
  if (!t) bok.termer.push((t = { term: til }));
  t.feilhort = [...new Set([...(t.feilhort ?? []), fra])];
  await invoke('lagre_ordbok', { json: JSON.stringify(bok), erstatter: bok.navn });
  beskjed(`Erstattet, og «${fra}» → «${til}» er lagt til i ${bok.navn}.`);
});
paa('u-neste', () => {
  const alle = [...$('tekst').querySelectorAll('.usikker, .forslag')];
  if (!alle.length) return beskjed('Ingen usikre ord igjen.');
  const topp = $('tekst').getBoundingClientRect();
  const naa = document.querySelector('.fokusert');
  const n = alle[(alle.indexOf(naa) + 1) % alle.length];
  const neste = naa && naa.isConnected ? n : alle.find((s) => s.getBoundingClientRect().top > topp.top) ?? alle[0];
  naa?.classList.remove('fokusert');
  neste.classList.add('fokusert');
  neste.scrollIntoView({ block: 'center' });
  getSelection().selectAllChildren(neste);
  $('lyd').currentTime = Math.max(0, prosjekt.ytringer[indeks(neste)].ord[neste.dataset.k].start - 1);
});

// ---------- Avspilling ----------
let aktiv = null;
const spillFra = (t) => { $('lyd').currentTime = t; $('lyd').play(); };
const spillPause = () => ($('lyd').paused ? $('lyd').play() : $('lyd').pause());
$('l-spill').onclick = spillPause;
$('l-bak').onclick = () => ($('lyd').currentTime -= 5);
$('l-fart').onchange = () => ($('lyd').playbackRate = +$('l-fart').value);
$('l-pos').oninput = () => ($('lyd').currentTime = +$('l-pos').value);
$('lyd').onplay = () => { $('l-spill').textContent = 'Pause'; requestAnimationFrame(folg); };
$('lyd').onpause = () => ($('l-spill').textContent = 'Spill');
$('lyd').ontimeupdate = () => { $('l-pos').value = $('lyd').currentTime; $('l-tid').textContent = klokke($('lyd').currentTime); };
function folg() {
  if ($('lyd').paused || !prosjekt) return;
  const t = $('lyd').currentTime, ys = prosjekt.ytringer;
  let a = 0, b = ys.length - 1;
  while (a < b) { const m = (a + b + 1) >> 1; (ys[m].ord[0]?.start ?? 0) <= t ? (a = m) : (b = m - 1); }
  const k = ys[a]?.ord.findLastIndex((o) => o.start <= t + 0.05) ?? -1;
  const ny = k >= 0 ? avsnitt(a)?.querySelector(`[data-k="${k}"]`) : null;
  if (ny !== aktiv) {
    aktiv?.classList.remove('spiller');
    ny?.classList.add('spiller');
    aktiv = ny;
    if (ny && !document.activeElement.closest('.avsnitt')) {
      const r = ny.getBoundingClientRect(), v = $('tekst').getBoundingClientRect();
      if (r.bottom > v.bottom - 60 || r.top < v.top) ny.scrollIntoView({ block: 'center' });
    }
  }
  requestAnimationFrame(folg);
}
document.addEventListener('keydown', (e) => {
  if ($('editor').hidden || document.querySelector('dialog[open]')) return;
  if (e.ctrlKey && e.code === 'Space') { e.preventDefault(); spillPause(); }
  if (e.ctrlKey && e.key.toLowerCase() === 'f') { e.preventDefault(); $('s-finn').select(); }
  if (e.ctrlKey && !e.shiftKey && e.key.toLowerCase() === 'z') {
    const boks = e.target.closest?.('.avsnitt');
    if (e.target.matches?.('input') || (boks && flett(prosjekt.ytringer[indeks(boks)].ord, boks.textContent))) return; // vanlig angring mens man skriver
    e.preventDefault();
    const s = angre.pop();
    if (!s) return beskjed('Ingenting å angre.');
    [prosjekt.talere, prosjekt.ytringer] = JSON.parse(s);
    const rull = $('tekst').scrollTop;
    tegn();
    $('tekst').scrollTop = rull;
    merkEndret();
  }
});

// ---------- Eksport ----------
paa('e-eksport', async () => { document.activeElement.blur(); await lagreNaa(); $('x-format').value = husk.les('format', 'txt'); formatValgt(); $('d-eksport').showModal(); });
const formatValgt = () => ($('x-tidrad').hidden = ['srt', 'json'].includes($('x-format').value));
$('x-format').onchange = formatValgt;
$('x-lukk').onclick = () => $('d-eksport').close();
const eksporter = (sti) => {
  husk.skriv('format', $('x-format').value);
  return invoke('eksporter', { id: prosjekt.id, format: $('x-format').value, tidskoder: $('x-tid').checked, sti });
};
paa('x-kopier', async () => { await navigator.clipboard.writeText(await eksporter(null)); $('d-eksport').close(); beskjed('Kopiert.'); });
paa('x-lagre', async () => {
  const f = $('x-format').value;
  const sti = await dialog.save({ defaultPath: `${prosjekt.tittel.replace(/[<>:"/\\|?*]/g, '-')}.${f}`, filters: [{ name: f.toUpperCase(), extensions: [f] }] });
  if (!sti) return;
  await eksporter(sti);
  $('d-eksport').close();
  beskjed(`Lagret: ${sti}`);
});

// ---------- Ordbøker ----------
let bokNavn = null;
async function tegnBoker(valgt) {
  await hentBoker($('o-ordbok').value);
  bokNavn = valgt ?? null;
  $('b-liste').replaceChildren(...boker.map((b) => {
    const k = el('button', { onclick: () => tegnBoker(b.navn) }, b.navn, el('br'), el('small', { textContent: `${b.termer.length} termer` }));
    k.setAttribute('aria-current', b.navn === bokNavn);
    return el('li', {}, k);
  }));
  const b = boker.find((x) => x.navn === bokNavn);
  $('b-json').value = b ? JSON.stringify(b, null, 2) : '';
  $('b-slett').hidden = !b;
  $('b-feil').hidden = true;
}
const visBoker = async () => { await tegnBoker($('oppsett').hidden ? null : $('o-ordbok').value); $('d-ordbok').showModal(); };
paa('aapne-ordboker', visBoker);
paa('o-ordboker', visBoker);
paa('b-ny', () => tegnBoker(null));
paa('b-lukk', () => $('d-ordbok').close());
paa('b-lagre', async () => {
  // Claude pakker gjerne JSON inn i en kodeblokk.
  const json = $('b-json').value.replace(/^[^{]*```\w*\s*/, '').replace(/```[^}]*$/, '').trim();
  try {
    const o = await invoke('lagre_ordbok', { json, erstatter: bokNavn });
    await tegnBoker(o.navn);
    $('o-ordbok').value = o.navn;
    beskjed(`Lagret «${o.navn}» med ${o.termer.length} termer.`);
  } catch (e) {
    $('b-feil').textContent = String(e);
    $('b-feil').hidden = false;
  }
});
paa('b-slett', async () => {
  if (!(await spor(`Slette ordboken «${bokNavn}»?`, 'Slett'))) return;
  await invoke('slett_ordbok', { navn: bokNavn });
  await tegnBoker(null);
});
paa('b-fil', async () => {
  const sti = await dialog.open({ filters: [{ name: 'Ordbok', extensions: ['json'] }] });
  if (!sti) return;
  const t = await invoke('les_ordbokfil', { sti });
  await tegnBoker(null);
  $('b-json').value = t;
});
paa('b-oppskrift', async () => { await navigator.clipboard.writeText(info.oppskrift); beskjed('Kopiert. Lim inn hos Claude og fyll inn temaet.'); });

// ---------- Oppstart ----------
trygt(async () => {
  for (let i = 2; i <= 8; i++) $('o-talere').append(new Option(String(i), String(i)));
  await hjem();
  info = await invoke('info');
  $('datamappe').textContent = info.datamappe;
  $('o-modell').replaceChildren(...info.modeller.map((m) => new Option({ 'nb-whisper-large-q5_0': 'NB-Whisper Large (norsk)', 'whisper-large-v3-turbo-q5_0': 'Whisper Turbo (alle språk)' }[m] ?? m, m)));
  if (info.modeller.includes(husk.les('modell'))) $('o-modell').value = husk.les('modell');
  $('o-sprak').value = husk.les('sprak', 'no');
  $('o-gpu').value = info.gpu ? husk.les('gpu', '1') : '0';
  $('o-gpu').disabled = !info.gpu;
  $('o-gpunavn').textContent = info.gpu ?? 'Fant ikke noe støttet skjermkort.';
})();
