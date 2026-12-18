// Builds a deep-dive episode as a Kumiki film of manga-scene shots with TV captions.
//
//   node tools/deepdive/build_film.mjs <episode dir> [--out=<name>.film.json] [--sources=<file>] [--img-dir=<dir>]
//
// The episode folder's episode.json names its files (the defaults are those of tools/deepdive/deepdive/episode.py) and its build
// settings ("build": bright boards, pictures with a host drawn big, and the edit files: overlay fixes, adds and replacements, the
// visual rework, clip captions). The channel's show.json holds what every episode shares: the hosts and their packs, the font, the
// source stamps and the caption style. Before this runs: tools/audio_timing.py (audio/timing.json) and the character packs.
//
// Inputs: the narration takes (lines), the caption texts, the script (chapters), the episode plan (chapter titles), the shot plan
// (+ images, pictures), sources (optional). Every fallback (a missing picture, an overlay the renderer cannot show, a default tag
// detail) is printed and written to the build log.
import { readFileSync, writeFileSync, mkdirSync, existsSync, statSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { basename, dirname, join, relative, resolve } from "node:path";

const EP_ARG = process.argv.slice(2).find(a => !a.startsWith("--"));
if (!EP_ARG) throw new Error("usage: node tools/deepdive/build_film.mjs <episode dir> [--out=<name>.film.json]");
const HERE = resolve(EP_ARG);
const EP = JSON.parse(readFileSync(join(HERE, "episode.json"), "utf8"));
if (EP.kind !== "deep-dive-episode" || EP.schemaVersion !== 1) throw new Error(`${join(HERE, "episode.json")} is not a deep-dive-episode v1 document`);
// The same defaults as tools/deepdive/deepdive/episode.py.
const FILES = { script: "script.md", plan: "episode-plan.md", captions: "captions.json", film: "film.json", buildLog: "build-log.json",
  lines: "audio/lines.json", timing: "audio/timing.json", shots: "scenes/shots.json", images: "scenes/images.json", imageDir: "scenes/img",
  sources: "sources/sources.json", boardRects: "scenes/board_rects.json", channel: "../..",
  ...Object.fromEntries(Object.entries(EP).filter(([, v]) => typeof v === "string")) };
const SHOW = JSON.parse(readFileSync(join(resolve(HERE, FILES.channel), "show.json"), "utf8"));
if (SHOW.kind !== "deep-dive-show" || SHOW.schemaVersion !== 1) throw new Error("show.json is not a deep-dive-show v1 document");
const BUILD = EP.build ?? {};
const HOSTS = SHOW.hosts;
const HOST_BY_WHO = Object.fromEntries(Object.values(HOSTS).map(h => [h.who, h]));
const HOST_BY_CAST = Object.fromEntries(Object.values(HOSTS).map(h => [h.castWho, h]));
const HOST_BY_PACK = Object.fromEntries(Object.values(HOSTS).map(h => [h.pack, h]));
/** Both hosts on a shot: the left one as planned, the right one as the plan casts it elsewhere (or plainly, when it casts it
 * nowhere); whoever speaks talks. */
const bothHosts = (speakers, right = { who: HOSTS.right.castWho, side: "right", ...HOSTS.right.facing ? { facing: HOSTS.right.facing } : {} }) => [{ who: HOSTS.left.castWho, pose: speakers.has(HOSTS.left.who) ? "talking" : "listening", side: "left" },
  { ...right, pose: speakers.has(HOSTS.right.who) ? "talking" : "listening" }];
const FPS = 30;
// The renderer's longest quoted clip (manga.clipMaxSeconds default).
const CLIP_MAX = 10;
const fr = s => Math.round(s * FPS);
const LEAD_IN = 0.5, GAP = 0.32, CHAPTER_GAP = 1.8, TAIL = 1.6;
const CHAPTER_CARD_INTO_LINE = 1.4;   // seconds the full chapter card stays at least after the chapter's first line starts
const HOLD_MAX = 40;                   // seconds of reading hold a summary board may add after its shot
const OVERLAY_DELAY = 4;               // frames after the voice starts that a card lands
const SAFE_BOTTOM = 1 - 200 / 1080;    // nothing but captions below this
const readJson = p => JSON.parse(readFileSync(join(HERE, p), "utf8"));
/** One field of an edit file named in episode.json build.edits, or the fallback when the episode has none. */
const readEdit = (key, field, fallback) => (BUILD.edits?.[key] ? readJson(BUILD.edits[key])[field] ?? fallback : fallback);

const log = { cut: [], fallbacks: [], dropped: [], converted: [], defaults: [], notes: [] };
const note = (bucket, msg) => { log[bucket].push(msg); };

// ---------------------------------------------------------------------------------------------------------------------------------
// Inputs
const linesDoc = readJson(FILES.lines);
const lines = linesDoc.lines;
// The runtime cut: tools/apply_cut.py left the cut lines out of audio/lines.json and names its cut file there (cut-a2.json).
// The shot plan still holds every script line, so the same file takes them out of the shots here, with their cards.
const cutDoc = linesDoc.cut ? readJson(linesDoc.cut) : null;
const CUT = new Set(cutDoc?.cut ?? []);
const timing = readJson(FILES.timing);
const captionsText = readJson(FILES.captions);
const shotsDoc = readJson(FILES.shots);
const shots = shotsDoc.shots;
if (cutDoc) {
  const rightCast = shots.flatMap(s => s.cast).find(c => c.who === HOSTS.right.castWho);
  for (const s of shots) {
    const gone = s.lines.filter(id => CUT.has(id));
    if (!gone.length) continue;
    s.lines = s.lines.filter(id => !CUT.has(id));
    s.overlays = s.overlays.filter(o => !CUT.has(o.line));
    if (!s.lines.length) { note("cut", `${s.id}: left out with ${gone.join(", ")}`); continue; }
    if (s.type === "card" && !s.overlays.length) {
      // Its cards were all on the cut lines: rather than a dim plate with nothing on it, the two of them on the plate.
      const speakers = new Set(s.lines.map(id => lines.find(l => l.id === id)?.who));
      s.type = "bust";
      s.cast = bothHosts(speakers, rightCast);
      note("cut", `${s.id}: ${gone.join(", ")} left out; nothing was left on the card for ${s.lines.join(", ")}, so it is a bust shot`);
    } else note("cut", `${s.id}: ${gone.join(", ")} left out (${s.lines.join(", ")} kept)`);
  }
  for (let k = shots.length - 1; k >= 0; k--) if (!shots[k].lines.length) shots.splice(k, 1);
}
// Overlay fixes (build.edits.overlayFixes): each names one overlay by line, kind and its old fields; once the shot plan carries the new
// fields the fix is a no-op. A fix that matches neither is logged, so a stale entry can't hide.
const OVERLAY_FIXES = readEdit("overlayFixes", "fixes", []);
for (const f of OVERLAY_FIXES) {
  if (CUT.has(f.line)) { note("cut", `${f.line}: fact fix not needed (line cut)`); continue; }
  const has = (o, fields) => Object.entries(fields).every(([k, v]) => JSON.stringify(o[k]) === JSON.stringify(v));
  const all = shots.flatMap(s => s.overlays.filter(o => o.line === f.line && o.kind === f.kind));
  const hit = all.filter(o => has(o, f.from));
  if (hit.length === 1) { Object.assign(hit[0], f.to); note("converted", `${f.line}: ${f.kind} text corrected (${BUILD.edits.overlayFixes})`); }
  else if (!all.some(o => has(o, f.to))) note("notes", `${f.line}: fact fix for a ${f.kind} matched ${hit.length} overlays (check ${BUILD.edits.overlayFixes})`);
}
// Overlay adds (build.edits.overlayAdds): shots the plan left with no main card get the fact their line says, as a figure.
const OVERLAY_ADDS = readEdit("overlayAdds", "adds", []);
for (const a of OVERLAY_ADDS) {
  if (CUT.has(a.overlay.line)) { note("cut", `${a.shot} ${a.overlay.line}: added card not needed (line cut)`); continue; }
  // The shot ids were written against an older plan; the line finds the shot that holds it now (A5: six cards had been dropped).
  const s = shots.find(x => x.lines.includes(a.overlay.line));
  if (!s) { note("notes", `${a.overlay.line}: added card has no shot (check ${BUILD.edits.overlayAdds})`); continue; }
  if (!s.overlays.some(o => o.kind === a.overlay.kind && o.line === a.overlay.line)) { s.overlays.push({ ...(a.overlay.kind === "board" ? { rect: { x: .08, y: .31, width: .84, height: .43 } } : {}), ...a.overlay }); note("converted", `${s.id} ${a.overlay.line}: added a ${a.overlay.kind} (the shot had no main card)`); }
}
// Overlay replacements (build.edits.overlayReplace): a rewritten line's overlays. When the shot still shows the old overlay (`match`),
// the new overlays go first and the shot keeps only its overlays of other kinds than `removeKinds`.
for (const r of readEdit("overlayReplace", "replace", [])) {
  const s = shots.find(x => x.id === r.shot);
  const old = s?.overlays.find(o => Object.entries(r.match).every(([k, v]) => o[k] === v));
  if (old) {
    s.overlays = [...r.overlays, ...s.overlays.filter(o => !r.removeKinds.includes(o.kind))];
    note("converted", `${r.shot} ${r.line}: ${r.why}`);
  } else note("notes", `${r.shot}: ${r.line}'s old ${r.match.kind} is gone; check ${BUILD.edits.overlayReplace}`);
}
// Visual rework (build.edits.rework): shots that sat on an empty picture get a drawn scene, a demo clip or a figure, keyed by
// line so the plan's shot ids can move. Each entry may set shot fields (type, image, plate, zone, cast), drop overlay kinds of its line,
// and add overlays (`frac` = when, as a share of the line's voiced time).
const REWORK = readEdit("rework", "shots", []);
for (const r of REWORK) {
  if (CUT.has(r.line)) { note("cut", `${r.line}: rework not needed (line cut)`); continue; }
  const s = shots.find(x => x.lines.includes(r.line));
  if (!s) { note("notes", `${r.line}: rework names a line no shot holds`); continue; }
  const { cast, ...fields } = r.set ?? {};
  Object.assign(s, fields);
  if (cast === "both") {
    const speakers = new Set(s.lines.map(id => lines.find(l => l.id === id)?.who));
    s.cast = bothHosts(speakers, shots.flatMap(x => x.cast).find(c => c.who === HOSTS.right.castWho));
  }
  if (r.drop) s.overlays = s.overlays.filter(o => o.line !== r.line || !(r.drop === "all" || r.drop.includes(o.kind)));
  for (const o of r.add ?? []) s.overlays.push({ ...o, line: r.line });
  note("converted", `${s.id} ${r.line}: rework (${r.why})`);
}
const imagesDoc = existsSync(join(HERE, FILES.images)) ? readJson(FILES.images) : { images: [] };
const imageMeta = Object.fromEntries((imagesDoc.images ?? []).map(im => [im.id, im]));
// --sources=<file> reads another sources list (a test), --out=<name> writes the film under another name in the episode folder.
const arg = name => process.argv.slice(2).find(a => a.startsWith(`--${name}=`))?.slice(name.length + 3);
const sourcesPath = arg("sources") ? resolve(arg("sources")) : join(HERE, FILES.sources);
const OUT = (arg("out") ?? FILES.film).replace(/[\\/]/g, "");
if (!OUT.endsWith(".film.json")) throw new Error("--out must name a .film.json file");
const sourcesDoc = existsSync(sourcesPath) ? JSON.parse(readFileSync(sourcesPath, "utf8")) : null;
const lineById = Object.fromEntries(lines.map(l => [l.id, l]));
const take = id => {
  const t = timing.takes[id];
  if (!t) throw new Error(`audio/timing.json has no take for ${id}: run tools/audio_timing.py`);
  if (t.take !== lineById[id].take) throw new Error(`audio/timing.json is stale for ${id} (${t.take} vs ${lineById[id].take}): run tools/audio_timing.py`);
  return t;
};
// Pictures with a host drawn large in them (build.drawnBig: image id → pack): that host's caption icon steps away there too.
const DRAWN_BIG = BUILD.drawnBig ?? {};
const LABEL_PLACES = BUILD.labelPlaces ?? {};
/** at.x that puts a host sprite's opaque right edge (show.json flushRight) the given pixels past the frame's right edge. */
function flushX(host, height) {
  const f = host.flushRight, boxW = height * 1080 * f.width / f.height;
  return +(1 - boxW * (f.opaqueColumn / f.width - .5) / 1920 + f.overhangPx / 1920).toFixed(4);
}
const who2char = who => HOST_BY_WHO[who]?.pack ?? null;
const PACK = Object.fromEntries(Object.values(HOSTS).map(h => [h.pack, JSON.parse(readFileSync(join(HERE, `characters/${h.pack}/character.json`), "utf8"))]));
const mouthCount = id => { const d = PACK[id]; return d.expressions.sets[d.expressions.default].mouthLevels.length; };

// Chapters: from the script's "## N. title" headings; titles from the plan's chapter table.
const chapterOf = {}, partOfChapter = {};
{
  let chapter = 0, part = null;
  for (const row of readFileSync(join(HERE, FILES.script), "utf8").split("\n")) {
    const h = /^## (?:(\d+)\. |(第\d部))/.exec(row);
    if (h?.[2]) part = h[2];
    if (h?.[1]) { chapter = Number(h[1]); partOfChapter[chapter] = part; }
    const r = /^\| ([a-z]+\d+) \|/.exec(row);
    if (r) chapterOf[r[1]] = chapter;
  }
}
const chapterTitle = {};
for (const row of readFileSync(join(HERE, FILES.plan), "utf8").split("\n")) {
  const m = /^\| (\d+) \| \d+:\d+ \| (.+?) \|/.exec(row);
  if (m && !(Number(m[1]) in chapterTitle)) chapterTitle[Number(m[1])] = m[2].trim();
}
// The plan's table and the script's headings drift when a chapter is cut (ep2 review 3: every card after the cut named the chapter
// before it). A heading's title, without a trailing "(5:16–7:52)", must be the plan's.
for (const row of readFileSync(join(HERE, FILES.script), "utf8").split("\n")) {
  const h = /^## (\d+)\. (.+?)\s*(?:\([\d:–-]+\))?\s*$/.exec(row);
  if (h && Number(h[1]) in chapterTitle && chapterTitle[Number(h[1])] !== h[2].trim())
    throw new Error(`chapter ${h[1]}: the script's heading is "${h[2].trim()}" but ${FILES.plan} says "${chapterTitle[Number(h[1])]}"; make them the same`);
}
for (const l of lines) if (!(l.id in chapterOf)) throw new Error(`line ${l.id} is not in ${FILES.script}`);

// Shots must cover the lines in order.
{
  const seq = shots.flatMap(s => s.lines), ids = lines.map(l => l.id);
  if (seq.join() !== ids.join()) throw new Error(`${FILES.shots} lines (${seq.length}) do not match ${FILES.lines} (${ids.length}) in order`);
}
const shotOfLine = {};
shots.forEach((s, k) => s.lines.forEach(id => { shotOfLine[id] = k; }));
const chapterOfShot = s => chapterOf[s.lines[0]];
const chapterStartShot = new Set();
shots.forEach((s, k) => { if (k > 0 && chapterOfShot(s) !== chapterOfShot(shots[k - 1]) && chapterOfShot(s) >= 1) chapterStartShot.add(k); });

// ---------------------------------------------------------------------------------------------------------------------------------
// Text helpers (estimates that follow the renderer's own, registry/video/manga-scene.ts and film-cards.ts)
const CJK = /[　-ヿ㐀-鿿豈-﫿＀-￯]/u;
const estimateEm = text => { let em = 0; for (const c of text) em += CJK.test(c) ? 1 : /[mwMW]/.test(c) ? .8 : /[A-Z]/.test(c) ? .64 : /[a-z]/.test(c) ? .53 : /[0-9]/.test(c) ? .58 : c === " " ? .27 : .36; return em; };
const readingSeconds = text => { const cjk = (text.match(new RegExp(CJK.source, "gu")) ?? []).length; const latin = text.replace(new RegExp(CJK.source, "gu"), " ").split(/\s+/).filter(t => /[\p{L}\p{N}]/u.test(t)).length; return .8 + (latin + Math.ceil(cjk / 2)) / 3; };
const plain = t => t.replace(/\*\*/g, "").replace(/\n/g, "");
/** Straight double quotes round Japanese words read as 「」 on screen. */
const jq = t => t.replace(/"([^"]*[\u3040-\u30ff\u4e00-\u9fff][^"]*)"/gu, "「$1」");
/** A long Japanese title breaks only after punctuation and particles: word joiners (U+2060) glue the rest, since the card ignores \n. */
const phraseBreaks = t => [...t].map((c, i, a) => i + 1 < a.length && !/[：、。」）！？・\sがのをはにで]/.test(c) && !/[「（\s]/.test(a[i + 1]) ? c + "\u2060" : c).join("");
/** A label that would wrap is split once between phrases (after a particle, or where kana meets kanji or Latin), as near its middle as
 * fits, and each half is held together with word joiners, so the renderer breaks it there and nowhere else. */
function twoLines(text, maxEm) {
  const em = t => estimateEm(t.replace(/[①-⑳]/g, "国"));
  if (em(text) <= maxEm) return text;
  const chars = [...text], kana = /[ぁ-ゖ]/, hard = /[一-鿿A-Za-z0-9]/;
  let best = null;
  for (let i = 2; i < chars.length - 1; i++) {
    const a = chars[i - 1], b = chars[i];
    if (!(/[をがはにでのとへも、・]/.test(a) || (kana.test(a) && hard.test(b))) || /[ー」）、。]/.test(b)) continue;
    const l = chars.slice(0, i).join(""), r = chars.slice(i).join(""), score = Math.abs(em(l) - em(r)) + (Math.max(em(l), em(r)) > maxEm ? 100 : 0);
    if (!best || score < best.score) best = { l, r, score };
  }
  if (!best) return text;
  const glue = t => [...t].join("\u2060");
  return `${glue(best.l)}\u200b${glue(best.r)}`;
}
/** Breaks a line into lines of at most `max` ems: Latin words and numbers stay whole, and a break after punctuation is preferred. */
function wrap(text, max) {
  const tokens = text.match(/[A-Za-z0-9.,%+\-×/]+|\s+|./gu) ?? [];
  // A line may break after punctuation or a space, after a particle that is not the start of a hiragana word (を|はるか is not a
  // break), or before an opening bracket: never inside a word (ep2 review: 「スーパーイ / ンテリジェンス」, 「安 / 全」).
  const breakAfter = tokens.map((tok, i) => {
    const next = tokens[i + 1] ?? "";
    return /^\s+$/.test(tok) || /[、。：:）」』！？・,]$/.test(tok) || /^[「（『]/.test(next) || (/^[がのをはにで]$/.test(tok) && !/^[ぁ-ゖー]/.test(next));
  });
  const out = []; let cur = "", lastBreak = -1;
  tokens.forEach((tok, i) => {
    if (estimateEm(cur + tok) > max && cur.trim()) {
      if (lastBreak > cur.length * .25) { out.push(cur.slice(0, lastBreak).trim()); cur = cur.slice(lastBreak); }
      else { out.push(cur.trim()); cur = ""; }
      lastBreak = -1;
    }
    cur += tok;
    if (breakAfter[i]) lastBreak = cur.length;
  });
  if (cur.trim()) out.push(cur.trim());
  // No line starts with closing punctuation: it moves up to the line before.
  for (let i = 1; i < out.length; i++) { const m = /^[）」』。、・！？]+/.exec(out[i]); if (m) { out[i - 1] += m[0]; out[i] = out[i].slice(m[0].length).trim(); } }
  return out.filter(Boolean);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Board pages (need reading time, so they can add a hold after their shot)
const BOARD_RECTS = {
  "left-two-thirds": { x: .04, y: .18, width: .55, height: .56 }, "right-two-thirds": { x: .41, y: .18, width: .55, height: .56 },
  title: { x: .06, y: .24, width: .88, height: .3 }, route: { x: .2, y: .56, width: .6, height: .2 }, full: { x: .06, y: .18, width: .88, height: .53 },
};
/** A board's lines as pages of at most 4 lines each, wrapped to its rect (one item never splits across pages unless it is longer than 4). */
function boardPages(items, rect) {
  const maxEm = Math.max(8, Math.floor(rect.width * 1920 * .9 / 54));
  const wrapped = items.map(t => wrap(t.replace(/^(.{2,14}?)[:：]\s*/, "$1："), maxEm));
  const perPage = Math.max(2, Math.min(4, Math.floor(rect.height * 1080 / 68)));  // a small measured board holds fewer lines
  const pages = []; let page = [];
  for (const w of wrapped) {
    if (page.length && page.length + w.length > perPage) { pages.push(page); page = []; }
    for (const l of w) { if (page.length === perPage) { pages.push(page); page = []; } page.push(l); }
  }
  if (page.length) pages.push(page);
  return pages;
}
const isList = items => items.length > 1 && items.length <= 8 && items.every(t => estimateEm(t) <= 9);

// ---------------------------------------------------------------------------------------------------------------------------------
// Timing: takes back to back; a longer gap at a chapter boundary; a reading hold after a shot whose summary board needs it.
function layoutTime(holds) {
  const start = {}; let t = LEAD_IN;
  lines.forEach((line, i) => {
    if (i) {
      const k = shotOfLine[line.id];
      t += chapterStartShot.has(k) && shots[k].lines[0] === line.id ? CHAPTER_GAP : GAP;
      if (shots[k].lines[0] === line.id) t += holds[k - 1] ?? 0;
    }
    start[line.id] = t;
    t += take(line.id).seconds;
  });
  const shotStart = shots.map((s, k) => k === 0 ? 0 : chapterStartShot.has(k) ? fr(start[s.lines[0]] - CHAPTER_GAP + .2) : fr(start[s.lines[0]]));
  const end = fr(t + TAIL);
  const shotEnd = shots.map((s, k) => k + 1 < shots.length ? shotStart[k + 1] : end);
  return { start, shotStart, shotEnd, end };
}
const lineFrame = (T, id) => fr(T.start[id]);
const voicedStartFrame = (T, id) => fr(T.start[id] + (take(id).voiced[0]?.[0] ?? 0));
const lineEndFrame = (T, id) => fr(T.start[id] + take(id).seconds);
const voicedEndFrame = (T, id) => { const v = take(id).voiced; return fr(T.start[id] + (v.length ? v[v.length - 1][1] : take(id).seconds)); };

/** Seconds the data cards on a board's line need after it, read one at a time. */
const cardsAfter = (s, line) => s.overlays.filter(o => o.line === line && ["calendar", "quote", "bars", "meter"].includes(o.kind))
  .reduce((sum, o) => sum + Math.max(3, readingSeconds(`${o.date ?? ""} ${o.text ?? o.translated ?? ""}`)) + .3, 0);
function summaryNeeds(T) {
  const holds = {};
  shots.forEach((s, k) => {
    for (const o of s.overlays) {
      if (o.kind !== "board" || isList(o.lines)) continue;
      const rect = BOARD_RECTS[o.rect] ?? BOARD_RECTS.full;
      const pages = boardPages(o.lines, rect);
      if (pages.length < 2 && o.lines.length <= 4) continue;
      const need = pages.reduce((sum, p) => sum + readingSeconds(p.join(" ")), 0) + .6 + cardsAfter(s, o.line);
      const have = (T.shotEnd[k] - (voicedStartFrame(T, o.line) + OVERLAY_DELAY)) / FPS - (chapterStartShot.has(k) ? (chapterCard(k, T) .until - (voicedStartFrame(T, o.line) - T.shotStart[k])) / FPS : 0);
      if (need > have) holds[k] = Math.min(HOLD_MAX, need - have + .3);
    }
  });
  return holds;
}
/** The full chapter card at a chapter's first shot: from the shot's start until it has been read (and a little into the first line). */
function chapterCard(k, TT = T) {
  const s = shots[k], n = chapterOfShot(s), title = chapterTitle[n] ?? s.overlays.find(o => o.kind === "chapter")?.title;
  const kicker = partOfChapter[n] && !/^まとめ/.test(title) ? partOfChapter[n] : undefined;
  const a = TT.shotStart[k], dur = TT.shotEnd[k] - a;
  const until = Math.min(dur - 30, Math.max(fr(TT.start[s.lines[0]] + CHAPTER_CARD_INTO_LINE) - a, Math.ceil((readingSeconds(`${kicker ?? ""} ${title}`) + .3) * FPS)));
  return { n, title: jq(title), kicker, until };
}
const T0 = layoutTime({});
const holds = summaryNeeds(T0);
const T = layoutTime(holds);
for (const [k, h] of Object.entries(holds)) note("notes", `reading hold ${h.toFixed(1)} s after ${shots[k].id} (${shots[k].lines.join(",")}): its summary board needs more time than the narration gives`);

// ---------------------------------------------------------------------------------------------------------------------------------
// Pictures: scenes/img/<id>.png, else the nearest available picture in the same chapter, else a night gradient drawn here.
mkdirSync(join(HERE, "assets/plates"), { recursive: true });
const GRADIENT = { id: "night-gradient", src: "assets/night-gradient.svg", alt: "星が少し見える、深い紺から紫の夜空のグラデーション（背景）", licenseRef: "channel-owned-generated", width: 1920, height: 1080 };
writeFileSync(join(HERE, GRADIENT.src), gradientSvg());
function pngSize(path) {
  const b = readFileSync(path);
  if (b.toString("ascii", 1, 4) !== "PNG") throw new Error(`${path} is not a PNG`);
  return { width: b.readUInt32BE(16), height: b.readUInt32BE(20) };
}
// --img-dir=<dir> (inside this folder) reads pictures from elsewhere, for a preview before scenes/img is filled; its dimmed copies stay there too.
const IMG_DIR = arg("img-dir") ? resolve(arg("img-dir")) : join(HERE, FILES.imageDir);
if (relative(HERE, IMG_DIR).startsWith("..")) throw new Error("--img-dir must be inside the episode folder");
const DIM_DIR = arg("img-dir") ? join(IMG_DIR, "dim") : join(HERE, "assets/plates");
mkdirSync(DIM_DIR, { recursive: true });
const imgPath = id => (id ? join(IMG_DIR, `${id}.png`) : null);
const haveImg = id => Boolean(id) && existsSync(imgPath(id));
function altFor(id, shot) {
  const sub = plain(lineById[shot.lines[0]].subtitle);
  return `場面の絵（AI生成・文字なし）：${sub.length > 40 ? sub.slice(0, 40) + "…" : sub}`;
}
/** A dimmed copy of a plate for a card shot, so the cards read over it (drawn with Pillow, cached by mtime). */
function dimmed(id) {
  const out = join(DIM_DIR, `${id}-dim.png`);
  if (!existsSync(out) || statSync(out).mtimeMs < statSync(imgPath(id)).mtimeMs) {
    execFileSync("python3", ["-c", "import sys\nfrom PIL import Image, ImageFilter\nim=Image.open(sys.argv[1]).convert('RGB').filter(ImageFilter.GaussianBlur(2))\nImage.blend(im, Image.new('RGB', im.size, (12,16,40)), 0.5).save(sys.argv[2])", imgPath(id), out]);
  }
  return relative(HERE, out);
}
function pictureFor(k) {
  const s = shots[k];
  const wantId = s.type === "scene" ? (s.image ?? s.plate) : (s.plate ?? s.image);
  let id = haveImg(wantId) ? wantId : null, how = "own";
  if (!id) {
    const same = shots.map((o, j) => ({ o, j })).filter(({ o, j }) => j !== k && chapterOfShot(o) === chapterOfShot(s))
      .sort((a, b) => Math.abs(a.j - k) - Math.abs(b.j - k));
    for (const { o } of same) {
      const cand = [o.plate, o.image].find(haveImg);
      if (cand) { id = cand; how = "nearest"; break; }
    }
  }
  if (!id) {
    note("fallbacks", `${s.id} (${s.type}, ch ${chapterOfShot(s)}): no picture for "${wantId}" and none in its chapter; night gradient`);
    return { image: GRADIENT, fallback: "gradient", wantId };
  }
  if (how === "nearest") note("fallbacks", `${s.id} (${s.type}): "${wantId}" missing; using "${id}", the nearest available picture in chapter ${chapterOfShot(s)}`);
  const size = pngSize(imgPath(id));
  const card = s.type === "card" && !BRIGHT_BOARDS.has(id);
  return { image: { id: card ? `${id}-dim` : id, src: card ? dimmed(id) : relative(HERE, imgPath(id)), alt: altFor(id, s), licenseRef: "channel-owned-generated", ...size },
    fallback: how === "own" ? null : "nearest", wantId, usedId: id, prompt: imageMeta[id]?.prompt ?? "" };
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Film style
const FONT = SHOW.font;
const STAMPS = SHOW.stamps;
const STAMP_KEY = Object.fromEntries(Object.entries(STAMPS).map(([k, v]) => [v.label, k]));
const DEFAULT_DETAIL = SHOW.defaultDetail;

// ---------------------------------------------------------------------------------------------------------------------------------
// Layout geometry (fractions of the frame)
const overlaps = (a, b) => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
const UNIT_W = 1 / 1920, UNIT_H = 1 / 1080;
function chipBox(place, em, nLines) {
  const w = Math.min(.9, em * UNIT_W + 76 * UNIT_W), h = (nLines * 52 + 34) * UNIT_H;
  const mx = .05, top = 178 * UNIT_H, bottom = 1 - 236 * UNIT_H - h;
  const x = place === "top" || place === "center" || place === "bottom" ? .5 - w / 2 : place === "left" || place === "bottom-left" ? mx : 1 - mx - w;
  const y = place === "center" || place === "left" || place === "right" ? .5 - h / 2 : place === "bottom" || place === "bottom-left" || place === "bottom-right" ? bottom : top;
  return { x, y, width: w, height: h };
}
const ICON_X = 222 / 1920, ICON_TOP = 828 / 1080; // the TV captions' speaker icons hold both bottom corners from here down
/** The picture's box in frame pixels for a camera point (cover-fitted, pushed in, no edge showing), as the renderer draws it. */
function mangaImageBox(image, pt) {
  const p = { x: Math.min(1, Math.max(0, pt.x)), y: Math.min(1, Math.max(0, pt.y)), scale: Math.min(1.4, Math.max(1, pt.scale)) };
  const cover = Math.max(1920 / image.width, 1080 / image.height) * p.scale, w = image.width * cover, h = image.height * cover;
  return { x: Math.min(0, Math.max(1920 - w, 960 - p.x * w)), y: Math.min(0, Math.max(1080 - h, 540 - p.y * h)), width: w, height: h };
}
/** The plan's framing and move, kept subtle and varied. A shot with a board moves less, so the board stays where it was placed. */
function cameraFor(k, s, hasBoard) {
  // A2 review (2026-12-14): any camera move on a board shot scales the picture-space board text, which shimmers.
  // Board shots hold still; the text reveals carry the motion.
  if (hasBoard) return { from: { x: .5, y: .5, scale: 1 }, to: { x: .5, y: .5, scale: 1 } };
  const base = { wide: { x: .5, y: .5, scale: 1.0 }, "tight-left": { x: .38, y: .5, scale: 1.2 }, "tight-right": { x: .62, y: .5, scale: 1.2 }, "tight-centre": { x: .5, y: .47, scale: 1.2 } }[s.framing] ?? { x: .5, y: .5, scale: 1 };
  const from = { ...base }, to = { ...base };
  const move = s.camera === "still" ? ["drift-in", "drift-out", "drift-left", "drift-right"][k % 4] : s.camera;
  if (move === "push-in") to.scale = +(from.scale + .06).toFixed(3);
  if (move === "drift-in") to.scale = +(from.scale + .03).toFixed(3);
  if (move === "drift-out") from.scale = +(from.scale + .03).toFixed(3);
  if (/left|right/.test(move)) {
    from.scale = to.scale = Math.max(from.scale, 1.08);
    const d = move.startsWith("drift") ? .025 : .045, sign = /left/.test(move) ? -1 : 1;
    from.x = +(base.x - sign * d / 2).toFixed(3); to.x = +(base.x + sign * d / 2).toFixed(3);
  }
  return { from, to };
}
const tagBox = (o, slot) => ({ x: 36 * UNIT_W, y: (32 + slot * 80) * UNIT_H, width: Math.min(.62, (estimateEm(o.label ?? STAMPS[o.stamp]?.label ?? o.stamp) * 38 + estimateEm(o.detail) * 36 + 86) * UNIT_W), height: 66 * UNIT_H });
/** The area cards may use, beside the cast. */
function zoneFor(castIds) {
  const y = castIds.has(HOSTS.right.pack), h = castIds.has(HOSTS.left.pack);
  return y && h ? [.3, .7] : y ? [.03, .57] : h ? [.43, .97] : [.04, .96];
}
function mainRect(kind, zone, mode) {
  const [z0, z1] = zone, zw = z1 - z0, full = zw > .8;
  const band = mode === "strip" ? { y: .34, height: .42 } : mode === "compact" ? { y: .305, height: .34 } : { y: .19, height: .54 };
  const centred = w => ({ x: z0 + (zw - w) / 2, ...band, width: w });
  switch (kind) {
    case "quote": return full ? { x: .14, ...band, width: .72 } : { x: z0 + .01, ...band, width: zw - .02 };
    case "bars": return full ? centred(.62) : { x: z0 + .01, ...band, width: zw - .02 };
    case "calendar": return centred(Math.min(.3, zw - .04));
    case "ladder": return full ? { x: Math.max(.08, z0), ...band, width: Math.min(.84, zw - .02) } : { x: z0 + .005, ...band, width: zw - .01 };
    case "meter": return centred(Math.min(.42, zw - .04));
    case "image": return centred(Math.min(.5, zw - .04));
    case "screenshot": case "clip": { const b = mode === "strip" ? band : mode === "compact" ? { y: .305, height: .47 } : { y: .175, height: .6 }; return full ? { x: .15, ...b, width: .7 } : { x: z0 + .005, ...b, width: zw - .01 }; }
    default: return centred(Math.min(.5, zw - .04));
  }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// One shot → one manga-scene scene
// Plates that are a straight-on whiteboard: on cards they stay bright and take dark marker text (A3 review: a dimmed board read grey).
const BRIGHT_BOARDS = new Set(BUILD.brightBoards ?? []);
const PICK_RECTS = JSON.parse(readFileSync(join(HERE, FILES.boardRects), "utf8")).images;
const STAMP_MARK = { "？": "question", "?": "question", "✓": "check", "✔": "check", "○": "check", "✕": "cross", "×": "cross", "✗": "cross", "！": "exclaim", "!": "exclaim" };
const MAIN_KINDS = new Set(["quote", "bars", "calendar", "ladder", "meter", "image", "screenshot", "clip"]);
const sources = normaliseSources(sourcesDoc);
let boardListPrev = null;

function sceneFor(k, scenePic) {
  const s = shots[k], a = T.shotStart[k], b = T.shotEnd[k], dur = b - a;
  const at = (id, frac = 0) => {
    const v = take(id).voiced, total = v.reduce((x, r) => x + r[1] - r[0], 0);
    let rem = frac * total, sec = v[0]?.[0] ?? 0;
    for (const r of v) { if (rem <= r[1] - r[0]) { sec = r[0] + rem; break; } rem -= r[1] - r[0]; sec = r[1]; }
    return fr(T.start[id] + sec) - a + OVERLAY_DELAY;
  };
  // A shot planned as footage (a short animation made for the film, full frame): no cast and no cards; the captions carry the words.
  if (s.footage) {
    const f = s.footage, abs = join(HERE, f.src), v = probeVideo(abs);
    if (!(v.width && v.height && v.fps && v.frameCount)) throw new Error(`${s.id}: footage ${f.src} is not a readable video`);
    if (s.overlays.length) note("dropped", `${s.id}: footage carries no cards; ${s.overlays.length} overlay(s) left out`);
    return {
      id: s.id, recipeId: "footage", durationFrames: dur,
      content: { video: { id: f.id ?? `${s.id}-footage`, src: relative(HERE, abs), width: v.width, height: v.height, fps: v.fps, frameCount: v.frameCount,
        licenseRef: f.licenseRef ?? "channel-owned-generated" }, label: f.label, push: f.push ?? [1, 1.04] },
      ...(k ? { transition: { kind: "cut" } } : {}),
    };
  }
  const pic = scenePic;
  const onGradient = pic.fallback === "gradient";
  // A6 review (2026-12-15): a bust shot's board sits on its plate (a night window, a dim room), not on a drawn whiteboard,
  // so dark marker text vanished there; only a straight-on whiteboard plate or a measured drawn board takes marker.
  const chalky = onGradient || (s.type !== "scene" && !BRIGHT_BOARDS.has(pic.usedId)) || /chalkboard|blackboard/i.test(pic.prompt ?? "");

  // Cast: bust shots as planned; a scene or an empty card that lost its picture gets its speakers as stand-ins.
  const speakersIn = [...new Set(s.lines.map(id => who2char(lineById[id].who)))];
  let castIds = [];
  if (s.type === "bust") {
    castIds = s.cast.map(c => HOST_BY_CAST[c.who]?.pack ?? null).filter(Boolean);
    if (!castIds.length) castIds = [speakersIn[0]];
  }
  const bigKinds = s.overlays.filter(o => MAIN_KINDS.has(o.kind) || o.kind === "board").length + sources.filter(x => s.lines.includes(x.line)).length;
  if (!castIds.length && onGradient && (s.type === "scene" || bigKinds === 0)) {
    castIds = speakersIn;
    note("fallbacks", `${s.id}: ${s.type} shot without its picture; ${castIds.map(c => PACK[c].name).join(" and ")} stand in as busts`);
  }
  // A scene with a host drawn beside a measured board: every card, label and stamp stays over the board, off the host.
  const drawnBoard = s.type === "scene" ? PICK_RECTS[pic.usedId]?.rect : null;
  const castSet = new Set(castIds), zone = s.zone ?? (drawnBoard ? [0, Math.min(1, drawnBoard.x + drawnBoard.width + .03)] : zoneFor(castSet));
  // A stamp gets its own column at the zone's right; cards and boards keep out of it.
  const useZone = s.overlays.some(o => o.kind === "stamp") ? [zone[0], zone[1] - .17] : zone;
  const hasMain = s.overlays.some(o => MAIN_KINDS.has(o.kind) && !(o.kind === "image" && !haveImg(o.imageId)) && !(o.kind === "meter" && o.value == null)) || sources.some(x => s.lines.includes(x.line));

  // Overlay drafts with times; `slot` groups things that replace each other.
  const drafts = [];
  const sameLine = {};
  const stagger = o => { const key = `${o.line}:${MAIN_KINDS.has(o.kind) ? "main" : o.kind}`; const n = s.overlays.filter(x => x.line === o.line && (MAIN_KINDS.has(x.kind) ? MAIN_KINDS.has(o.kind) : x.kind === o.kind)).length; const i = sameLine[key] = (sameLine[key] ?? -1) + 1; return n > 1 ? i / n * .8 : 0; };
  const slotSpan = o => { const n = s.overlays.filter(x => x.line === o.line && x.kind === o.kind).length; return n > 1 ? .8 / n : .85; };
  // Several gauges on one line read as one comparison: bars.
  const meterGroups = {};
  let ladderWords = null;
  for (const o of s.overlays) if (o.kind === "meter" && o.value != null) (meterGroups[o.line] ??= []).push(o);
  const overlays = s.overlays.flatMap(o => {
    if (o.kind === "meter" && meterGroups[o.line]?.length > 1) {
      if (meterGroups[o.line][0] !== o) return [];
      const ms = meterGroups[o.line];
      note("converted", `${s.id} ${o.line}: ${ms.length} gauges on one line → one bars card`);
      return [{ kind: "bars", line: o.line, items: ms.slice(0, 4).map(m => { const mm = /^(.*?)\s*(約?[\d.]+\s*[×倍].*)$/.exec(m.display); const sp = m.display.split(/\s+/); return { label: mm?.[1]?.trim() || sp[0], value: m.value, display: mm ? mm[2] : sp.slice(1).join(" ") || `${m.value}` }; }), highlight: 0 }];
    }
    return [o];
  });
  for (const o of overlays) {
    if (!s.lines.includes(o.line)) { note("dropped", `${s.id}: ${o.kind} names line ${o.line}, not in the shot`); continue; }
    const f0 = o.frac ?? stagger(o), t = at(o.line, f0);
    const base = { at: t, line: o.line };
    switch (o.kind) {
      case "chapter": break; // chapter cards come from the plan, below
      case "agenda": {
        // Ep2 review 3: where we are in a numbered run of parts (7 stories, 4 futures), top right for the whole shot.
        // Carried over a cut from a shot showing the same parts: no pop-in, and the light slides on from the part before.
        const same = x => x?.overlays?.find(y => y.kind === "agenda" && y.items.join("\n") === o.items.join("\n"));
        const prev = k ? same(shots[k - 1]) : null, next = same(shots[k + 1]);
        drafts.push({ group: "agenda", at: 0, until: dur, o: { kind: "agenda", items: o.items, ...(o.marks ? { marks: o.marks } : {}),
          ...(o.current != null ? { current: o.current } : {}), ...(o.title ? { title: o.title } : {}),
          ...(prev ? { held: true, ...(prev.current != null && o.current != null && prev.current !== o.current ? { from: prev.current } : {}) } : {}),
          ...(next ? { kept: true } : {}) } });
        break;
      }
      case "board": {
        const items = o.lines.filter(x => x?.trim()).map(jq);
        // A rect measured on the picked picture (scenes/board_rects.json via build_plan.py) is the drawn board itself: use it as is.
        const measured = o.rect && typeof o.rect === "object" && !o.rectStale ? o.rect : null;
        if (o.rectStale) note("defaults", `${s.id} ${o.line}: board rect was measured on another pick (${o.rectMeasuredOn ?? "?"}); using the layout default`);
        // A scene picture has its people drawn in: with no whiteboard measured on it, free board text would sit on them.
        if (s.type === "scene" && !measured && !onGradient) { note("dropped", `${s.id} ${o.line}: board left out; ${s.image} has no drawn board and the text would cover the people in it`); break; }
        let rect = measured ?? BOARD_RECTS[o.rect] ?? BOARD_RECTS[o.rectPreset];
        if (!rect) {
          const p = pic.prompt ?? "";
          rect = /left two thirds|left two-thirds/i.test(p) ? BOARD_RECTS["left-two-thirds"] : /right two thirds|right two-thirds/i.test(p) ? BOARD_RECTS["right-two-thirds"] : null;
        }
        const [u0, u1] = useZone, src = s.overlays.indexOf(o);
        if (!measured && (castSet.size || useZone !== zone)) rect = { x: u0 + .01, y: .18, width: u1 - u0 - .02, height: .56 }; // beside the cast or the stamp
        rect ??= { x: .08, y: .18, width: .84, height: .56 };
        const tone = chalky ? "chalk" : "marker";
        if (hasMain && items.length <= 2 && items.flatMap(t => wrap(t, 30)).length <= 2) {
          // A short board beside a card is its headline: a strip above the card.
          drafts.push({ group: "board", strip: true, src, ...base, o: { kind: "board", rect: { x: u0 + .01, y: .17, width: u1 - u0 - .02, height: .14 }, lines: items.flatMap(t => wrap(t, 30)), tone, align: "center" } });
        } else if (isList(items)) {
          const same = boardListPrev === items.join("|");
          boardListPrev = items.join("|");
          const cols = items.length > 4 ? 2 : 1, rows = Math.ceil(items.length / cols);
          const cw = rect.width / cols, rh = Math.min(.15, rect.height / rows), span = slotSpan(o);
          items.forEach((txt, i) => {
            const c = Math.floor(i / rows), r = i % rows;
            drafts.push({ group: "board", src, ...base, at: same ? t : at(o.line, f0 + i / items.length * span), o: { kind: "board", rect: { x: rect.x + c * cw, y: rect.y + r * rh, width: cw * .95, height: rh * .86 }, lines: [txt], tone, align: "center" } });
          });
        } else {
          const pages = boardPages(items, rect);
          const after = Math.round(cardsAfter(s, o.line) * FPS), start = t, end = dur - 2 - after;
          const weights = pages.map(p => readingSeconds(p.join(" "))), total = weights.reduce((x, y) => x + y, 0);
          let cur = start;
          pages.forEach((p, i) => {
            const until = i + 1 < pages.length || after ? Math.round(cur + (end - start) * weights[i] / total) : null;
            drafts.push({ group: "board", src, ...base, at: Math.round(cur), until, o: { kind: "board", rect, lines: p, tone, align: pages.length > 1 || p.length > 2 ? "left" : "center" } });
            cur = until ?? cur;
          });
          if (pages.length > 1) note("converted", `${s.id}: a board of ${items.length} lines → ${pages.length} pages of at most 4 lines`);
        }
        break;
      }
      case "label": {
        let term = o.en ?? null, gloss = o.en ? o.ja : null;
        if (!term) {
          const txt = (o.ja ?? o.text ?? "").trim();
          const eq = /^(.+?)[＝=](.+)$/.exec(txt), br = /^(.+?)（(.+)）$/.exec(txt);
          if (eq) { term = eq[1].trim(); gloss = eq[2].trim(); } else if (br) { term = br[1].trim(); gloss = br[2].trim(); } else term = txt;
        } else {
          const eq = /^(\S+)\s*=\s*(.+)$/.exec(term);
          if (eq && gloss) { term = `${eq[1]}（${eq[2]}）`; }
        }
        if (!term) { note("dropped", `${s.id} ${o.line}: label without words`); break; }
        drafts.push({ group: "label", ...base, o: { kind: "label", term: jq(term), ...(gloss ? { gloss: jq(gloss) } : {}) } });
        break;
      }
      case "tag": {
        const key = STAMP_KEY[o.stamp];
        if (!key) { note("dropped", `${s.id} ${o.line}: tag stamp "${o.stamp}" is not one of the nine stamps`); break; }
        let detail = (o.detail ?? "").trim();
        // "会社発表（オープンAI・2026年5月15日）" → "オープンAI・2026年5月15日"; a detail that only repeats the stamp is empty.
        // (A detail that merely starts with the stamp's word, such as 研究者の…, is kept whole.)
        if (detail === o.stamp) detail = "";
        else { const m = new RegExp(`^${o.stamp}\\s*(?:[（(](.*)[）)]|[・:：]\\s*(.*))$`).exec(detail); if (m) detail = (m[1] ?? m[2]).trim(); }
        if (!detail) { detail = DEFAULT_DETAIL[key] ?? "出典は概要欄に"; note("defaults", `${s.id} ${o.line}: tag ${o.stamp} had no outlet or date; detail "${detail}"`); }
        if (o.stamp_inferred) note("notes", `${s.id} ${o.line}: tag stamp ${o.stamp} was inferred by the shot plan (check it)`);
        drafts.push({ group: "tag", ...base, o: { kind: "tag", stamp: key, detail } });
        break;
      }
      case "quote": {
        let text = (o.original ?? o.translated ?? "").trim(), by = o.attribution;
        // "\"Math war erupts\"（Scientific American・2026年12月12日）": the words in the quote, the outlet and date under it.
        const cited = /^["“](.+)["”]\s*[（(](.+)[）)]$/.exec(text);
        if (cited) { text = cited[1]; if (by && cited[2].includes(by)) by = cited[2]; }
        if (!text || !by) { note("dropped", `${s.id} ${o.line}: quote without words or speaker`); break; }
        const latin = o.original && !CJK.test(o.original.replace(/（.*?）/g, ""));
        // A quote card shows the Japanese only (ep 2 review 2): the source line says where it is from; a screenshot is the evidence.
        if (o.translated) { drafts.push({ group: "main", ...base, o: { kind: "quote", text: jq(o.translated), by, lang: "ja" } }); break; }
        drafts.push({ group: "main", ...base, o: { kind: "quote", text, by, lang: latin ? "en" : "ja" } });
        break;
      }
      case "bars": {
        const items = (o.items ?? []).filter(x => Number.isFinite(x.value) && x.label);
        if (items.length === 1) {
          const it = items[0], frac = /(\d+(?:\.\d+)?)\s*\/\s*(\d+(?:\.\d+)?)/.exec(it.display ?? "");
          const pct = /%|割/.test(it.display ?? "") || (it.value <= 100 && !frac);
          const max = frac ? Number(frac[2]) : pct ? 100 : Math.ceil(it.value * 1.25);
          note("converted", `${s.id} ${o.line}: one bar → a gauge 0–${max}`);
          drafts.push({ group: "main", ...base, o: { kind: "meter", title: it.label, min: 0, max, value: Math.min(max, it.value), display: it.display || `${it.value}`, ticks: [0, max / 2, max], ...(pct ? { unit: "%" } : {}) } });
          break;
        }
        if (items.length < 2) { note("dropped", `${s.id} ${o.line}: bars without two values`); break; }
        if (items.length > 4) note("dropped", `${s.id} ${o.line}: bars beyond the 4th dropped`);
        // A3: a bar can grow in later, when the line that names it is spoken ([line, fraction of its voiced time]).
        const barAt = x => x.reveal && s.lines.includes(x.reveal[0]) ? Math.max(base.at + 1, at(x.reveal[0], x.reveal[1] ?? 0)) : undefined;
        const bars = items.slice(0, 4).map(x => ({ label: x.label, value: x.value, ...(x.display ? { display: x.display } : {}), ...(barAt(x) !== undefined ? { at: barAt(x) } : {}) }));
        drafts.push({ group: "main", ...base, o: { kind: "bars", bars, ...(o.title ? { title: o.title } : o.illustrative ? { title: "（大きさのイメージ）" } : {}), ...(Number.isInteger(o.highlight) && o.highlight < bars.length ? { highlight: o.highlight } : {}) } });
        break;
      }
      case "list": {
        // A3 まとめ: points land as they are spoken; a list ends where the next list of the shot starts, so the two switch.
        const items = o.items.map(x => ({ text: x.text, ...(x.detail ? { detail: x.detail } : {}), ...(x.mark ? { mark: x.mark } : {}),
          ...(x.line && s.lines.includes(x.line) ? { at: Math.max(base.at + 6, at(x.line, x.frac ?? 0)) } : {}) }));
        // A6: endFrac ends a list partway through its line, so a later card on the same spot does not sit on it.
        drafts.push({ group: "list", ...base, ...(o.endFrac != null ? { until: at(o.line, o.endFrac) } : {}), o: { kind: "list", items, rect: o.rect, ...(o.title ? { title: o.title } : {}), ...(o.kicker ? { kicker: o.kicker } : {}), tone: o.tone ?? "accent" } });
        break;
      }
      case "calendar":
        if (!o.date || !(o.text ?? o.line_text)) { note("dropped", `${s.id} ${o.line}: calendar without a date and a line`); break; }
        drafts.push({ group: "main", ...base, o: { kind: "calendar", date: o.date, line: o.text } });
        break;
      case "ladder": {
        const n = Number.isInteger(o.steps) ? o.steps : Array.isArray(o.steps) ? o.steps.length : 5;
        const circled = "①②③④⑤⑥⑦⑧";
        const steps = Array.from({ length: n }, (_, i) => (o.labels?.[i] ?? "").trim() || `${circled[i]}`).map(t => twoLines(t, Math.min(.84, useZone[1] - useZone[0] - .02) * 1920 / n / 36 - .8));
        const numeric = typeof o.at === "number" && o.at >= 1 && o.at <= n;
        if (!numeric) note("defaults", `${s.id} ${o.line}: ladder marker at "${o.at}" is not a step; it stands at step 1${o.at ? ` marked "${o.at}"` : ""}`);
        drafts.push({ group: "main", ...base, o: { kind: "ladder", steps, position: numeric ? o.at : 1, from: 1, ...(numeric && o.at > 1 ? { from: Math.max(1, Math.floor(o.at) - 1) } : {}), ...(typeof o.at === "string" ? { marker: o.at } : {}), ...(o.title || (steps.every(x => x.length <= 2) && BUILD.ladderTitle) ? { title: o.title || BUILD.ladderTitle } : {}) } });
        break;
      }
      case "meter": {
        if (o.value == null || !Number.isFinite(o.min) || !Number.isFinite(o.max)) { note("dropped", `${s.id} ${o.line}: gauge "${o.display}" has no value`); break; }
        const unit = /×|倍/.test(o.display ?? "") ? "×" : undefined;
        drafts.push({ group: "main", ...base, o: { kind: "meter", min: o.min, max: o.max, value: o.value, display: o.display ?? `${o.value}`, ...(unit ? { unit } : {}),
          ...(Array.isArray(o.band) ? { band: o.band, bandLabel: `見積もりの幅 ${o.band[0]}〜${o.band[1]}${unit === "×" ? "倍" : ""}` } : {}) } });
        break;
      }
      case "image": {
        // A drawing made for the film (typeset words on cards, say): its own file in the episode folder and its own rights record.
        if (o.src) {
          const abs = join(HERE, o.src);
          if (!existsSync(abs)) { note("dropped", `${s.id} ${o.line}: drawing ${o.src} is not there`); break; }
          drafts.push({ group: "main", ...base, ...(o.width ? { width: o.width, xAt: o.x, yAt: o.y } : {}), o: { kind: "image", image: { id: o.id ?? basename(o.src).replace(/\.\w+$/, ""), src: relative(HERE, abs), alt: o.alt ?? "",
            licenseRef: o.licenseRef ?? "channel-owned-drawing", ...pngSize(abs) } } });
          break;
        }
        if (!haveImg(o.imageId)) { note("dropped", `${s.id} ${o.line}: inset picture "${o.imageId}" is not drawn yet`); break; }
        drafts.push({ group: "main", ...base, o: { kind: "image", image: { id: o.imageId, src: relative(HERE, imgPath(o.imageId)), alt: altFor(o.imageId, s), licenseRef: "channel-owned-generated", ...pngSize(imgPath(o.imageId)) } } });
        break;
      }
      case "stamp": {
        const mark = STAMP_MARK[o.mark], n = [...(o.mark ?? "")].length;
        const keep = o.rect ? { rect: o.rect } : {};
        if (mark) drafts.push({ group: "stamp", ...base, o: { kind: "stamp", mark, ...keep } });
        else if (n >= 1 && n <= 2) drafts.push({ group: "stamp", ...base, o: { kind: "stamp", mark: "text", text: o.mark, ...keep } });
        // A stamp's words outgrow its circle past two characters: on a ladder they become the marker's words, elsewhere a label chip.
        else if (n && s.overlays.some(x => x.kind === "ladder") && !ladderWords) { ladderWords = o.mark; note("converted", `${s.id} ${o.line}: stamp "${o.mark}" → the ladder marker's words`); }
        else if (n) { drafts.push({ group: "label", ...base, o: { kind: "label", term: o.mark } }); note("converted", `${s.id} ${o.line}: stamp "${o.mark}" → a label chip (too long for a stamp)`); }
        break;
      }
      default: note("dropped", `${s.id} ${o.line}: unknown overlay kind "${o.kind}"`);
    }
  }
  if (ladderWords) for (const d of drafts) if (d.o.kind === "ladder" && !d.o.marker) d.o.marker = ladderWords;
  // Quoted sources for this shot's lines.
  // Several quoted sources come one after another in sources.json order: those on one line split its voiced time, each shows at least
  // MIN_SOURCE frames, and a card that does not fit on its own line spills onto the following lines of the shot. Only with no room left in the shot is it dropped.
  const MIN_SOURCE = 90;
  const shotSources = sources.filter(x => s.lines.includes(x.line));
  let prevQuoted = null;
  for (const src of shotSources) {
    const sameLine = shotSources.filter(x => x.line === src.line), j = sameLine.indexOf(src);
    let t = at(src.line, src.frac ?? (j === 0 ? .05 : j / sameLine.length));
    if (prevQuoted) {
      const own = t;
      t = Math.max(t, prevQuoted.at + MIN_SOURCE);
      if (t + MIN_SOURCE > dur) t = Math.max(own, dur - MIN_SOURCE);
      if (t < prevQuoted.at + MIN_SOURCE || t >= dur - 8) { note("dropped", `${s.id} ${src.line}: ${src.overlay(0).kind} has no room left in the shot (the card before it needs ${MIN_SOURCE / FPS} s)`); continue; }
      if (t > own) note("notes", `${s.id} ${src.line}: ${src.overlay(0).kind} comes ${((t - own) / FPS).toFixed(1)} s after its line starts (one source after another)`);
      if (!prevQuoted.until || prevQuoted.until > t) prevQuoted.until = t;
    }
    // A clip's last frame holds after it ends; our own clip (作図/実演) holds to the end of its line, so the point stays on screen.
    const d = { group: "main", quoted: true, at: t, at0: t, line: src.line, ...(src.big ? { big: true } : {}), ...(src.seconds ? { until: Math.max(t + Math.round(src.seconds * FPS) + 9, src.own ? at(src.line, 1) + 9 : 0) } : {}), o: src.overlay(t) };
    drafts.push(d);
    prevQuoted = d;
    // The page is shown first as the evidence, then the line's own data card: each gets about half of what is left.
    const cards = drafts.filter(x => x.group === "main" && !x.quoted && x.line === src.line);
    if (cards.length) {
      // …but the card after it keeps the time its words need to read: the page gives way down to MIN_SOURCE (3 s).
      const need = Math.max(...cards.map(x => Math.round((readingSeconds(plain(x.o.translated ?? x.o.text ?? (x.o.lines ?? []).join(" ") ?? "")) + .5) * FPS)));
      const end = Math.min(d.until ?? Infinity, t + Math.max(60, Math.min(150, Math.round((dur - t) * .5), Math.max(MIN_SOURCE, dur - t - need))));
      if (src === shotSources.at(-1)) d.until = end;  // an earlier page stays until the next one arrives
      // Data cards follow the page one after another (at least MIN_SOURCE frames each), never earlier than their own time.
      let cursor = end;
      for (const x of cards.sort((p, q) => p.at - q.at)) { x.at = Math.max(x.at, cursor); cursor = x.at + MIN_SOURCE; }
      note("notes", `${s.id} ${src.line}: the quoted ${d.o.kind} shows first, then ${cards.map(x => x.o.kind).join(", ")}`);
    }
  }

  // Chapter card at the shot's start: long enough to read, and nothing else lands under it.
  let floor = 0;
  if (chapterStartShot.has(k)) {
    const c = chapterCard(k);
    drafts.push({ group: "chapter", at: 0, until: c.until, o: { kind: "chapter", number: String(c.n), title: estimateEm(c.title) > 13 ? phraseBreaks(c.title) : c.title, layout: "full", ...(c.kicker ? { kicker: c.kicker } : {}) } });
    floor = c.until;
  }
  for (const d of drafts) if (d.group !== "chapter" && d.group !== "agenda" && d.at < floor + 2) d.at = floor + 2;

  // Camera first, so boards (part of the picture) are placed where the camera shows them.
  const camera = cameraFor(k, s, drafts.some(d => d.group === "board"));
  const pic0 = pic.image, boxes = [camera.from, camera.to].map(pt => mangaImageBox(pic0, pt));
  const frameOf = r => { const fs = boxes.map(b => ({ x: (b.x + r.x * b.width) / 1920, y: (b.y + r.y * b.height) / 1080, w: r.width * b.width / 1920, h: r.height * b.height / 1080 }));
    const x0 = Math.min(...fs.map(f => f.x)), y0 = Math.min(...fs.map(f => f.y)), x1 = Math.max(...fs.map(f => f.x + f.w)), y1 = Math.max(...fs.map(f => f.y + f.h));
    return { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }; };

  // Order and default ends. A board that needs reading and shares its line with a card is read first, when the shot has the time.
  const kept = drafts.filter(d => d.at < dur - 8 || (note("dropped", `${s.id} ${d.line}: ${d.o.kind} would land in the shot's last frames`), false));
  for (const d of kept) d.until = Math.min(dur, d.until ?? dur);
  const lists = kept.filter(d => d.group === "list").sort((x, y) => x.at - y.at);
  lists.forEach((d, i) => { if (lists[i + 1]) d.until = lists[i + 1].at; });
  const waiting = new Map();
  for (const m of kept.filter(d => d.group === "main")) {
    const b = kept.find(d => d.group === "board" && !d.strip && d.src !== undefined && d.at <= m.at + 15 && d.until > m.at);
    if (!b) continue;
    // A paged board ends where its last page ends; a single page needs its reading time.
    const pages = kept.filter(d => d.group === "board" && d.src === b.src), lastEnd = Math.max(...pages.map(d => d.until < dur ? d.until : 0));
    const ready = pages.length > 1 && lastEnd ? lastEnd : b.at + Math.ceil((readingSeconds(b.o.lines.join(" ")) + .3) * FPS);
    if (ready + 3 * FPS <= dur) { (waiting.get(b.src) ?? waiting.set(b.src, { ready, cards: [] }).get(b.src)).cards.push(m); }
  }
  // Cards that waited for a board come one after another in the time left.
  for (const { ready, cards } of waiting.values()) cards.forEach((m, i) => {
    m.at = Math.max(m.at, Math.round(ready + i * (dur - ready) / cards.length));
    note("notes", `${s.id} ${m.line}: ${m.o.kind} waits for its board to be read (${((m.at - ready) / FPS).toFixed(1)} s after it)`);
  });
  kept.sort((x, y) => x.at - y.at || (x.group === "board" ? -1 : 0));
  // A new card replaces the old one; a board from another overlay replaces the board; a third tag or label replaces the oldest.
  const replace = (list, d) => { for (const p of list) if (p.until > d.at) p.until = Math.max(p.at + 6, d.at); };
  const live = (g, d) => kept.filter(p => p !== d && p.group === g && p.at <= d.at && p.until > d.at);
  for (const d of kept) {
    if (d.group === "main") replace(live("main", d), d);
    // A list is a card too (ep2): it and a quoted page or data card on the same spot take turns instead of covering each other.
    if (d.group === "list") replace(live("main", d), d);
    if (d.group === "main") replace(live("list", d).filter(p => p.at + 6 <= d.at), d);
    if (d.group === "stamp") replace(live("stamp", d), d);
    if (d.group === "board") replace(live("board", d).filter(p => p.src !== d.src && overlaps(p.o.rect, d.o.rect)), d);
    if (d.group === "tag") { const l = live("tag", d); if (l.length >= 2) replace([l.sort((x, y) => x.at - y.at)[0]], d); }
    if (d.group === "label") { const l = live("label", d); if (l.length >= 2) replace([l.sort((x, y) => x.at - y.at)[0]], d); }
  }

  // Boxes, in frame fractions. Nothing in the caption band or the speaker-icon corners; nothing on anything else showing.
  const placed = [];
  let boardDy = 0;
  const concurrent = d => placed.filter(p => p !== d && p.at < d.until && d.at < p.until);
  const legal = box => box.y + box.height <= SAFE_BOTTOM + 1e-6 && !(box.y + box.height > ICON_TOP && (box.x < ICON_X || box.x + box.width > 1 - ICON_X)) && box.x >= .02 - 1e-6 && box.x + box.width <= .98 + 1e-6 && box.y >= .02 - 1e-6;
  const fits = (d, box) => legal(box) && concurrent(d).every(p => p.group === "chapter" || !overlaps(p.box, box));
  const ORDER = { chapter: 0, agenda: 0, tag: 1, board: 2, list: 2, main: 3, stamp: 4, label: 5 };
  const pass = [...kept].sort((x, y) => (ORDER[x.group] < 3 || ORDER[y.group] < 3 ? ORDER[x.group] - ORDER[y.group] : 0) || x.at - y.at || ORDER[x.group] - ORDER[y.group]);
  for (const d of pass) {
    const o = d.o;
    if (d.group === "chapter") { d.box = { x: 0, y: 0, width: 1, height: 1 }; placed.push(d); continue; }
    if (d.group === "agenda") { d.box = { x: .64, y: .02, width: .34, height: .14 }; placed.push(d); continue; }
    if (d.group === "tag") {
      d.box = tagBox({ ...o, label: STAMPS[o.stamp].label }, concurrent(d).some(p => p.group === "tag" && p.box.y < 80 * UNIT_H) ? 1 : 0);
      placed.push(d); continue;
    }
    if (d.group === "list") { d.box = frameOf(o.rect); placed.push(d); continue; }
    if (d.group === "board") {
      d.box = frameOf(o.rect);
      // Rows of one board move together: a row after one pushed below the tags goes down by the same amount.
      if (boardDy && !d.strip) { const r = { ...o.rect, y: o.rect.y + boardDy }; r.height = Math.min(r.height, SAFE_BOTTOM - .04 - r.y); o.rect = r; d.box = frameOf(r); }
      // Below the tags, inside the frame's safe area.
      if (!legal(d.box) || concurrent(d).some(p => p.group === "tag" && overlaps(p.box, d.box))) {
        const top = Math.max(.18, ...concurrent(d).filter(p => p.group === "tag").map(p => p.box.y + p.box.height + .01));
        const r = { ...o.rect }; r.y = Math.max(r.y, top); r.height = Math.min(r.height, SAFE_BOTTOM - .04 - r.y);
        if (!d.strip) boardDy += r.y - o.rect.y;
        for (let f = frameOf(r); !legal(f) && r.height > .1 && r.width > .1; f = frameOf(r)) {
          if (f.x < .02) { r.x += .005; r.width -= .005; } else if (f.x + f.width > .98) r.width -= .005; else r.height -= .01;
        }
        o.rect = r; d.box = frameOf(r);
      }
      placed.push(d); continue;
    }
    if (d.group === "main") {
      const strip = concurrent(d).some(p => p.group === "board" && p.strip) || kept.some(p => p.group === "board" && p.strip && p.at < d.until && d.at < p.until);
      const withChip = kept.some(p => p.group === "label" && p.at < d.until && d.at < p.until);
      const tries = strip ? ["strip", "compact"] : withChip ? ["compact", "full"] : ["full", "compact"];
      for (const t of tries) { d.box = mainRect(o.kind, useZone, t); if (fits(d, d.box)) break; }
      // A drawing may ask for more width than an inset picture (six word cards read at 0.76 of the frame): centred in the zone, its shape kept.
      if (d.width) { const w = Math.min(d.width, useZone[1] - useZone[0] - .02), h = Math.min(.6, w * 1920 / 1080 * (o.image.height / o.image.width));
        d.box = { x: d.xAt ?? useZone[0] + (useZone[1] - useZone[0] - w) / 2, y: d.yAt ?? Math.max(.14, .46 - h / 2), width: w, height: h }; }
      // A clip's window keeps the video's shape, so it is not letterboxed in a wide band (bars, source line and caption measured in renders).
      if (o.kind === "clip") {
        const chrome = 88 + (o.frame === "browser" ? 56 : 0) + (o.caption ? 44 * o.caption.split("\n").length : 0);
        // …but no narrower than its source line on one line (a second line runs into the video in the renderer).
        const srcLine = [o.source.publisher, o.source.title, o.source.date, o.source.url?.replace(/^https?:\/\//, "")].filter(Boolean).join(" · ");
        const w = Math.max(.3, (estimateEm(srcLine) * 27 + 160) / 1920, ((d.box.height * 1080 - chrome) * o.video.width / o.video.height + 44) / 1920);
        if (w < d.box.width) d.box = { ...d.box, x: d.box.x + (d.box.width - w) / 2, width: w };
      }
      // A figure shown big (sources.json big: true, ep 2 review 2): the whole page as tall as the frame allows above the TV caption, centred,
      // its window as wide as the page's shape needs (browser bar 56 px, one-row source line ~50 px).
      if (d.big && o.kind === "screenshot") {
        const h = SAFE_BOTTOM - .03, w = Math.min(.92, ((h * 1080 - 56 - 52) * o.image.width / o.image.height + 6) / 1920);
        d.box = { x: (1 - w) / 2, y: .03, width: w, height: h };
      }
      // A board the card lands on gives way: it leaves, or waits for the card to go.
      for (const p of concurrent(d)) if (p.group === "board" && overlaps(p.box, d.box)) { if (p.at <= d.at) p.until = Math.max(p.at + 6, d.at); else p.at = Math.max(p.at, d.until); }
      o.rect = d.box;
      placed.push(d); continue;
    }
    if (d.group === "label") {
      const em = Math.max(estimateEm(o.term) * 40, estimateEm(o.gloss ?? "") * 36), n = o.gloss ? 2 : 1;
      const [u0, u1] = zone, wide = u1 - u0 > .8;
      // A picture with a face where chips would go lists the places its chips may use (episode.json build.labelPlaces: image id → places).
      const usual = wide ? ["top-right", "top", "bottom", "right", "left", "center"] : u0 < .1 ? ["top", "left", "bottom", "center"] : ["top", "right", "bottom", "center"];
      // Listed places are the only ones: the usual ones would put the chip on the face (an older chip gives way instead).
      const places = LABEL_PLACES[pic.usedId]?.length ? LABEL_PLACES[pic.usedId] : usual;
      const inZone = box => box.x >= u0 - .02 && box.x + box.width <= u1 + .02;
      let chosen = places.find(p => { const box = chipBox(p, em, n); return inZone(box) && fits(d, box); }) ?? places.find(p => fits(d, chipBox(p, em, n)));
      if (!chosen) {
        // Make room: a board under it gives way first, then the oldest card.
        const blockers = concurrent(d).filter(p => ["board", "label", "main", "stamp"].includes(p.group)).sort((x, y) => (y.group === "board") - (x.group === "board") || x.at - y.at);
        for (const p of blockers) {
          // A page or quote that just landed keeps its reading time: the label waits for it (and is left out if no time is left).
          if (p.group === "main" && p.at < d.at) {
            const words = plain(p.o.caption ?? p.o.translated ?? p.o.text ?? "");
            const need = p.at + Math.min(165, Math.max(MIN_SOURCE, Math.round((readingSeconds(words) + 1) * FPS)));
            if (d.at < need) {
              p.until = Math.min(p.until ?? Infinity, Math.max(d.at, need));
              d.at = p.until;
              if ((d.until ?? dur) - d.at < 45) { d.skip = true; note("notes", `${s.id} ${d.line}: label "${o.term}" left out so the ${p.o.kind} before it keeps its reading time`); break; }
              chosen = places.find(pl => fits(d, chipBox(pl, em, n)));
              if (chosen) { note("notes", `${s.id} ${d.line}: label "${o.term}" waits for the ${p.o.kind} before it to be read`); break; }
              continue;
            }
          }
          if (p.at < d.at) p.until = Math.max(p.at + 6, d.at); else p.at = Math.max(p.at, d.until);
          chosen = places.find(pl => fits(d, chipBox(pl, em, n)));
          if (chosen) { note("notes", `${s.id} ${d.line}: label "${o.term}" made room by ending/delaying a ${p.o.kind}`); break; }
        }
        chosen ??= places[0];
      }
      o.place = chosen; d.box = chipBox(chosen, em, n);
      placed.push(d); continue;
    }
    if (d.group === "stamp") {
      const w = .14, h = w * 1920 / 1080;
      const cands = [{ x: zone[1] - w - .02, y: .2, width: w, height: h }, { x: zone[1] - w - .02, y: .46, width: w, height: h }, { x: zone[0] + .02, y: .2, width: w, height: h }];
      // A smaller stamp can sit just outside a board's corner (above it, then below it) when the big places are taken.
      const sw = .085, sh = sw * 1920 / 1080;
      for (const p of concurrent(d)) if (p.group === "board" && p.box) {
        const bx = Math.min(p.box.x + p.box.width - sw * .5, .98 - sw);
        cands.push({ x: bx, y: p.box.y - sh - .005, width: sw, height: sh }, { x: bx, y: p.box.y + p.box.height + .005, width: sw, height: sh });
      }
      if (o.rect) cands.unshift(o.rect);
      const box = cands.find(c => c.y >= .07 && c.y + c.height <= .78 && fits(d, c));
      // Never cover a card's words: with no free place the stamp is left out.
      if (!box) { note("dropped", `${s.id} ${d.line}: stamp has no free place (it would cover another card)`); d.skip = true; continue; }
      o.rect = box; d.box = box;
      placed.push(d);
    }
  }
  // Drop what was replaced before it could be seen.
  const shown = kept.filter(d => !d.skip).filter(d => d.until - d.at >= 20 || (note("dropped", `${s.id} ${d.line}: ${d.o.kind} was replaced before it could show`), false));
  // A quoted page that was moved (it waited for a board, made room for a chip…) keeps its marks and zoom at the same times after it lands.
  const retime = d => {
    const dt = d.at0 !== undefined ? d.at - d.at0 : 0;
    if (!dt || d.o.kind !== "screenshot") return d.o;
    return { ...d.o, ...(d.o.highlights ? { highlights: d.o.highlights.map(h => ({ ...h, at: h.at + dt })) } : {}), ...(d.o.zoom ? { zoom: { ...d.o.zoom, at: d.o.zoom.at + dt } } : {}) };
  };
  const out = shown.map((d, i) => ({ id: `${d.o.kind}-${d.line ?? "card"}-${i}`, ...retime(d), at: d.at, ...(d.until < dur ? { until: d.until } : {}) }))
    // …and a mark or zoom that would come after the page has gone is left out rather than shown on nothing.
    .map(o => o.kind !== "screenshot" ? o : { ...o, ...(o.highlights ? { highlights: o.highlights.filter(h => h.at < (o.until ?? dur) - 6) } : {}),
      ...(o.zoom && o.zoom.at >= (o.until ?? dur) - 12 ? { zoom: undefined } : {}) });
  for (const o of out) if (o.kind === "screenshot") { if (o.zoom === undefined) delete o.zoom; if (o.highlights && !o.highlights.length) delete o.highlights; }
  // The film opens on its hook card: cards planned for the first moment of the first shot are already up at frame 0 (ep 2 review 1).
  if (k === 0) for (const o of out) if (o.at <= 30) o.at = 0;
  // Japanese in a card breaks only between phrases: the lines are set here for the card's measured width (padding 56 px a side for a
  // quote, about 30 px for a page's caption), so the renderer never splits a word.
  // Balanced: the narrowest width that keeps the same number of lines, so no line is a two-word orphan.
  const balanced = (l, max) => {
    const n = wrap(l, max).length;
    let lo = estimateEm(l) / n, hi = max;
    for (let k = 0; k < 12 && n > 1; k++) { const mid = (lo + hi) / 2; if (wrap(l, mid).length > n) lo = mid; else hi = mid; }
    return wrap(l, n > 1 ? hi : max);
  };
  const lineBreak = (text, px, size) => text.split("\n").flatMap(l => CJK.test(l) ? balanced(l, Math.floor((px / size) * .96 * 10) / 10) : [l]).join("\n");
  for (const o of out) {
    if (o.kind === "quote" && o.rect) {
      const px = o.rect.width * 1920 - 116;
      if (o.translation) o.translation = lineBreak(o.translation, px, 46);
      if (o.lang === "ja") o.text = lineBreak(o.text, px, o.translation ? 40 : 60);
    }
    if ((o.kind === "screenshot" || o.kind === "clip") && o.caption && o.rect) o.caption = lineBreak(o.caption, o.rect.width * 1920 - 50, 28);
  }
  // A card that was moved later (it waited for a page before it) never has bars or points timed before it lands.
  for (const o of out) {
    if (o.kind === "bars") o.bars = o.bars.map(b => b.at !== undefined && b.at <= o.at ? { ...b, at: o.at + 1 } : b);
    if (o.kind === "list") o.items = o.items.map(x => x.at !== undefined && x.at < o.at + 6 ? { ...x, at: o.at + 6 } : x);
  }
  const { from, to } = camera;

  // Cast: the speaker large; speech with measured mouth levels; the listener nods now and then.
  const castMembers = castIds.map(id => {
    const both = castIds.length > 1;
    const h = both ? .88 : .98;
    const host = HOST_BY_PACK[id];
    const member = { character: id, at: [host.flushRight ? flushX(host, h) : both ? host.x.both : host.x.alone, 1], height: h,
      ...host.facing ? { facing: host.facing } : {}, outline: host.outline };
    const cues = [];
    for (const lid of s.lines) {
      const line = lineById[lid], t0 = lineFrame(T, lid) - a;
      if (who2char(line.who) === id) {
        if (HOST_BY_PACK[id].expressionFromFishTag) cues.push({ at: Math.max(0, t0), expression: expressionFromFishTag(line.fish) });
        const lv = take(lid).mouth.map(v => quantise(v, mouthCount(id)));
        const speak = Math.min(lv.length, dur - t0);
        if (speak > 0) cues.push({ at: t0, speak, levels: lv.slice(0, speak) });
      } else if (take(lid).seconds > 3) {
        const nodAt = voicedEndFrame(T, lid) - a - 12;
        if (nodAt > 0 && nodAt < dur - 20) cues.push({ at: nodAt, action: "nod" });
      }
    }
    return { ...member, cues: cues.sort((x, y) => x.at - y.at) };
  });

  const sub = plain(lineById[s.lines[0]].subtitle);
  return {
    id: s.id, recipeId: "manga-scene", durationFrames: dur,
    content: {
      image: pic.image,
      label: `${s.type === "bust" ? "話し手の大写し" : s.type === "card" ? "解説カード" : "場面"}：${lineById[s.lines[0]].who}「${sub.length > 36 ? sub.slice(0, 36) + "…" : sub}」`,
      camera: { from, to },
      overlays: out,
    },
    ...(castMembers.length ? { cast: castMembers } : {}),
    ...(k ? { transition: { kind: "cut" } } : {}),
  };
}

/** A host expression from the Fish text's leading [tag]. */
function expressionFromFishTag(fish) {
  const tag = (/^\[([^\]]+)\]/.exec(fish ?? "")?.[1] ?? "").toLowerCase();
  if (/puzzl|confus|unsure|doubt|skeptic/.test(tag)) return "confused";
  if (/impress|amaz|admir|wow|excit/.test(tag)) return "impressed";
  if (/surpris|shock|alarm|startl|scared|stunn/.test(tag)) return "shock";
  if (/think|thought|ponder|quiet|serious/.test(tag)) return "thinking";
  return "neutral";
}
/** timing.json levels (0–15) → an index into a pack's mouth drawings (0 = closed). Two drawings: open from level 7. More: level 2 opens. */
function quantise(level, n) {
  if (n <= 1) return 0;
  const t0 = n === 2 ? 7 : 2;
  return level < t0 ? 0 : Math.min(n - 1, 1 + Math.floor((level - t0) * (n - 1) / (16 - t0)));
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Quoted sources (sources/sources.json, written by the capture job). Read defensively: entries name a line (or a shot), a kind
// (screenshot or clip), a file, highlights in capture pixels, a Japanese caption and the source's title, publisher, date and url.
function normaliseSources(doc) {
  if (!doc) { note("notes", "sources/sources.json is not there yet: no screenshots or clips"); return []; }
  const entries = Array.isArray(doc) ? doc : doc.sources ?? doc.items ?? Object.values(doc).filter(v => v && typeof v === "object");
  const out = [];
  for (const [i, e] of entries.entries()) {
    const kind = e.kind ?? e.type;
    const line = e.line ?? e.lines?.[0] ?? (e.shot ? shots.find(s => s.id === e.shot)?.lines[0] : undefined);
    const file = e.file ?? e.src ?? e.path ?? e.image ?? e.video?.src;
    const label = `sources[${i}]${e.id ? ` (${e.id})` : ""}`;
    if ((e.lines ?? [e.line]).every(id => CUT.has(id))) { note("cut", `${label}: not used (its lines are cut)`); continue; }
    if (e.skip) { note("notes", `${label}: not used (skip: ${e.skipReason ?? "no reason given"})`); continue; }
    if (!["screenshot", "clip"].includes(kind) || !line || !lineById[line] || !file) { note("dropped", `${label}: needs kind screenshot/clip, a known line or shot, and a file`); continue; }
    const abs = [join(HERE, "sources", file), join(HERE, file)].find(existsSync);
    if (!abs) { note("dropped", `${label}: ${file} is not there yet`); continue; }
    const src = { ...(e.source ?? {}) };
    // An undated page shows the day it was captured, marked 閲覧, rather than being dropped.
    if (!src.date && typeof e.captured_at === "string" && /^\d{4}-\d{2}-\d{2}/.test(e.captured_at)) {
      src.date = `${e.captured_at.slice(0, 10)} 閲覧`;
      note("notes", `${label}: page has no date; showing capture day ${src.date}`);
    }
    if (!(src.title && src.publisher && src.date)) { note("dropped", `${label}: its source needs a title, a publisher and a date`); continue; }
    const rel = relative(HERE, abs);
    const caption = e.caption_ja ?? e.caption;
    // The source line names the publisher, title and date; the address is in the video description (ep 2 review 2), and the
    // browser bar shows its domain.
    const card = { kind, frame: e.frame === "paper" ? "paper" : "browser", source: { title: src.title, publisher: src.publisher, date: src.date }, ...(caption ? { caption } : {}) };
    if (card.frame === "browser" && !src.url && !e.domain) card.frame = "paper";
    if (e.domain) card.domain = e.domain;
    else if (card.frame === "browser" && src.url) card.domain = src.url.replace(/^https?:\/\/(www\.)?/, "").split("/")[0];
    if (typeof e.sourceLabel === "string") card.sourceLabel = e.sourceLabel;  // 実演 / 作図: shown, not quoted
    const rect = r => (Array.isArray(r) ? { x: r[0], y: r[1], width: r[2], height: r[3] } : r.w != null ? { x: r.x, y: r.y, width: r.w, height: r.h } : r);  // the capture job writes {x, y, w, h}
    if (kind === "screenshot") {
      let size = e.width && e.height ? { width: e.width, height: e.height } : null;
      if (!size && /\.png$/i.test(abs)) try { size = pngSize(abs); } catch { note("dropped", `${label}: ${file} is not a readable PNG`); continue; }
      if (!size) { note("dropped", `${label}: give the capture's width and height`); continue; }
      out.push({ line, frac: e.frac, big: !!e.big, overlay: t => ({ ...card, image: { id: e.id ?? `source-${i}`, src: rel, alt: e.alt_ja ?? e.alt ?? `${src.publisher}「${src.title}」のページ（${src.date}）`, licenseRef: src.url ?? "quoted-source", ...size },
        ...(e.textPx ? { textPx: e.textPx } : {}), ...(e.scroll ? { scroll: e.scroll } : {}),
        ...(e.zoom ? { zoom: { rect: rect(e.zoom.rect ?? e.zoom), at: t + (e.zoom.after ?? 40), ...(e.zoom.frames ? { frames: e.zoom.frames } : {}) } } : {}),
        ...(e.highlights?.length ? { highlights: e.highlights.slice(0, 3).map((h, k) => ({ rect: rect(h.rect ?? h), at: t + (h.after ?? 14 + 18 * k), ...(h.style ? { style: h.style } : {}) })) } : {}) }) });
    } else {
      const v = { ...probeVideo(abs), ...Object.fromEntries(Object.entries(e.video ?? e).filter(([key, x]) => ["width", "height", "fps", "frameCount"].includes(key) && x)) };
      if (!(v.width && v.height && v.fps && v.frameCount)) { note("dropped", `${label}: a clip needs width, height, fps and frameCount (ffprobe could not tell)`); continue; }
      const length = v.frameCount / v.fps;
      // The capture job writes clip.in/out as times in the ORIGINAL video and saves the file already cut to that span
      // (clip.duration ≈ the file's length). Then the whole file is the clip: play it from 0.
      const preCut = e.clip?.duration != null && Math.abs(e.clip.duration - length) < .5;
      const cin = preCut ? 0 : Math.max(0, Math.min(e.in ?? e.clip?.in ?? 0, length - 1));
      let cout = preCut ? length : Math.min(e.out ?? e.clip?.out ?? cin + 8, length);
      if (cout - cin > CLIP_MAX) { note("converted", `${label}: clip ${cin}–${cout} s cut to ${CLIP_MAX} s`); cout = cin + CLIP_MAX; }
      out.push({ line, frac: e.frac, seconds: cout - cin, own: typeof e.sourceLabel === "string", overlay: () => ({ ...card, video: { id: e.id ?? `clip-${i}`, src: rel, width: v.width, height: v.height, fps: v.fps, frameCount: v.frameCount, licenseRef: src.url ?? "quoted-source" },
        in: +cin.toFixed(3), out: +cout.toFixed(3), label: e.alt_ja ?? e.label ?? src.title, ...(e.audioGainDb != null ? { audioGainDb: e.audioGainDb } : {}) }) });
    }
  }
  return out;
}
// A clip's size, rate and length from ffprobe (light; no network). Empty when ffprobe is missing or the file is not a video.
function probeVideo(path) {
  try {
    const j = JSON.parse(execFileSync("ffprobe", ["-v", "error", "-select_streams", "v:0", "-count_packets", "-show_entries", "stream=width,height,r_frame_rate,nb_read_packets", "-of", "json", path], { encoding: "utf8" }));
    const st = j.streams?.[0]; if (!st) return {};
    const [n, d] = st.r_frame_rate.split("/").map(Number);
    return { width: st.width, height: st.height, fps: +(n / (d || 1)).toFixed(3), frameCount: Number(st.nb_read_packets) };
  } catch { return {}; }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// TV captions: a cue per caption chunk, timed across the line's voiced runs in proportion to its characters, cut on pauses.
function captionCues() {
  const cues = [];
  lines.forEach((line, i) => {
    const chunks = cutDoc?.trims?.[line.id]?.captions ?? captionsText[line.id];
    if (!chunks?.length) throw new Error(`${FILES.captions} has nothing for ${line.id}`);
    const tk = take(line.id), v = tk.voiced.length ? tk.voiced : [[0, tk.seconds]];
    const total = v.reduce((x, r) => x + r[1] - r[0], 0);
    const weight = t => [...plain(t)].reduce((x, c) => x + (/[、。，．！？!?…・「」（）\s]/.test(c) ? .3 : 1), 0);
    const ws = chunks.map(weight), W = ws.reduce((x, y) => x + y, 0);
    const toTake = tau => { let rem = tau; for (const r of v) { if (rem <= r[1] - r[0] + 1e-9) return r[0] + rem; rem -= r[1] - r[0]; } return v[v.length - 1][1]; };
    // Each chunk after the first starts at its share of the voiced time, moved to the start of a run when a pause is near.
    const startsAt = [v[0][0]];
    let cum = 0;
    for (let c = 1; c < chunks.length; c++) {
      cum += ws[c - 1];
      let t = toTake(total * cum / W);
      const near = v.slice(1).map(r => r[0]).filter(r0 => Math.abs(r0 - t) < .45).sort((x, y) => Math.abs(x - t) - Math.abs(y - t))[0];
      if (near !== undefined) t = near;
      startsAt.push(Math.max(t, startsAt[c - 1] + .5));
    }
    const L = T.start[line.id], next = lines[i + 1];
    const lineEnd = next ? Math.min(fr(T.start[next.id] + (take(next.id).voiced[0]?.[0] ?? 0)) - 3, fr(L + v[v.length - 1][1] + .8)) : fr(L + tk.seconds + 1.0);
    chunks.forEach((text, c) => {
      const s0 = fr(L + startsAt[c]) - 2, e0 = c + 1 < chunks.length ? fr(L + startsAt[c + 1]) - 2 : lineEnd;
      cues.push({ id: `${line.id}-${c + 1}`, startFrame: s0, endFrame: Math.max(s0 + 8, e0), text, speaker: who2char(line.who), _line: line.id });
    });
  });
  // No overlaps; mouth levels from the take, one a frame.
  for (let c = 0; c + 1 < cues.length; c++) if (cues[c].endFrame > cues[c + 1].startFrame) cues[c].endFrame = cues[c + 1].startFrame;
  for (const cue of cues) {
    const L0 = lineFrame(T, cue._line), m = take(cue._line).mouth, n = mouthCount(cue.speaker);
    cue.levels = Array.from({ length: cue.endFrame - cue.startFrame }, (_, f) => quantise(m[cue.startFrame + f - L0] ?? 0, n));
    delete cue._line;
  }
  return cues;
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Assemble
const pictures = shots.map((s, k) => pictureFor(k));
const scenes = shots.map((s, k) => sceneFor(k, pictures[k]));
// Caption icons step away while their speaker is on screen big: cast in the shot, or drawn large in its picture.
const away = Object.fromEntries(Object.values(HOSTS).map(h => [h.pack, []]));
scenes.reduce((start, sc, k) => {
  const big = new Set([...(sc.cast ?? []).map(m => m.character), ...(DRAWN_BIG[pictures[k].usedId] ? [DRAWN_BIG[pictures[k].usedId]] : [])]);
  for (const id of big) away[id]?.push({ startFrame: start, endFrame: start + sc.durationFrames });
  return start + sc.durationFrames;
}, 0);
const cues = captionCues();
const film = {
  schemaVersion: 1,
  id: EP.id,
  fps: { num: FPS, den: 1 },
  appearance: "light",
  outputs: [{ id: "landscape", preset: "youtube" }],
  // The channel's night palette for cards (paper #141A33, ink #EEF0FF, accent #8B6CFF); the TV captions keep their own ink and accent.
  manga: { theme: SHOW.theme, font: FONT, weight: 800, stamps: STAMPS, quoteLabel: SHOW.quoteLabel },
  scenes,
  captions: {
    timing: { source: "manual", reference: "audio/timing.json voiced runs (tools/audio_timing.py)" },
    style: { variant: "tv", font: FONT, weight: 900, ink: SHOW.captions.ink, accent: SHOW.captions.accent,
      speakers: ["left", "right"].map(side => { const h = HOSTS[side];
        return { character: h.pack, side, name: h.name, pillColor: h.pillColor, ...h.facing ? { facing: h.facing } : {}, away: away[h.pack] }; }) },
    cues,
  },
  audio: {
    lanes: lines.map(line => ({ id: `vo-${line.id}`, kind: "narration", startFrame: lineFrame(T, line.id), assetRef: line.take, gainDb: 0, required: true })),
    // A voice-only mix with large natural peaks needs the limiter to reach the platform loudness (episode.json build.limit).
    master: { profile: "youtube", ...BUILD.limit ? { limit: true } : {} },
    licenseRef: SHOW.voiceLicense,
  },
};
// Sanity: scenes add up; narration inside the film.
const sum = scenes.reduce((x, s) => x + s.durationFrames, 0);
if (sum !== T.end) throw new Error(`scene lengths ${sum} != film length ${T.end}`);
for (const s of scenes) if (s.durationFrames < 15) throw new Error(`${s.id} lasts ${s.durationFrames} frames`);

// A clip card's window keeps the video's shape: without this the video sits between black side bars inside a wide window.
// The card spends about 56 px on its browser bar, 24 px + 39 px per caption line, and ~88 px on its two-row source line
// (kumiki MANGA_SOURCE_CARD: 30 px caption, 24 px source line since ep 2 review 2; was measured on renders/ep1-intro-ch1-check). Clip captions are cut to one short line (CLIP_CAPTIONS) so the
// video gets the height; the window takes the full card height between the tags and the TV caption and is as wide as the
// video's shape allows.
const CLIP_CAPTIONS = readEdit("clipCaptions", "captions", {});
(function fitClipWindows(node, sceneOverlays) {
  if (Array.isArray(node)) { node.forEach(n => fitClipWindows(n, sceneOverlays)); return; }
  if (!node || typeof node !== "object") return;
  if (node.kind === "clip" && node.rect && node.video?.width && node.video?.height) {
    if (CLIP_CAPTIONS[node.video.id]) node.caption = CLIP_CAPTIONS[node.video.id];
    const chars = node.caption ? [...String(node.caption)].reduce((n, ch) => n + (/[ -~]/.test(ch) ? .55 : 1), 0) : 0;
    const top = .17, height = .63, hPx = height * 1080, aspect = node.video.width / node.video.height;
    let wPx = 1300;
    for (let k = 0; k < 4; k++) {
      const lines = chars ? Math.max(1, Math.ceil(chars * 34 / Math.max(200, wPx - 54))) : 0;
      wPx = Math.min(1300, Math.max(560, (hPx - (56 + (lines ? 24 + 39 * lines : 0) + 100)) * aspect));
    }
    const w = wPx / 1920;
    node.rect = { x: +(.5 - w / 2).toFixed(4), y: top, width: +w.toFixed(4), height };
    // A label chip at the top right at the same time: the window moves left, clear of it (A3 review: OSWorld clip over its label).
    const chip = (sceneOverlays ?? []).find(l => l.kind === "label" && ["top-right", "right"].includes(l.place) && l.at < (node.until ?? Infinity) && node.at < (l.until ?? Infinity));
    if (chip) {
      const em = Math.max(estimateEm(chip.term) * 40, estimateEm(chip.gloss ?? "") * 36), box = chipBox(chip.place, em, chip.gloss ? 2 : 1);
      if (node.rect.x + node.rect.width > box.x - .01) node.rect.x = +Math.max(.04, Math.min(node.rect.x, box.x - .02 - w)).toFixed(4);
      if (node.rect.x + node.rect.width > box.x - .01) {
        // Too wide to pass: the chip steps aside while the clip plays (centred again) and comes back after it.
        node.rect.x = +(.5 - w / 2).toFixed(4);
        const back = node.until;
        if (back != null && (chip.until == null || back < chip.until)) sceneOverlays.push({ ...chip, id: `${chip.id}-back`, at: back });
        chip.until = node.at;
        note("notes", `${node.id}: label "${chip.term}" steps aside while the clip plays`);
      }
    }
    note("converted", `${node.id}: clip window ${Math.round(wPx)}×${Math.round(hPx)} px for the video's ${node.video.width}×${node.video.height} shape`);
    return;
  }
  const own = Array.isArray(node.overlays) ? node.overlays : sceneOverlays;
  Object.values(node).forEach(v => fitClipWindows(v, own));
})(film);
writeFileSync(join(HERE, OUT), JSON.stringify(film) + "\n");
const chapterTimes = Object.fromEntries([...new Set(lines.map(l => chapterOf[l.id]))].map(n => { const k = shots.findIndex(s => chapterOfShot(s) === n); const f = T.shotStart[k]; return [n, `${Math.floor(f / FPS / 60)}:${String(Math.floor(f / FPS % 60)).padStart(2, "0")} (frame ${f})`]; }));
const summary = { built: new Date().toISOString(), frames: T.end, seconds: +(T.end / FPS).toFixed(2), shots: scenes.length, captions: cues.length, chapterStarts: chapterTimes,
  shotFrames: Object.fromEntries(shots.map((s, k) => [s.id, [T.shotStart[k], T.shotEnd[k]]])), ...log };
const LOG_OUT = arg("out") ? OUT.replace(/\.film\.json$/, ".build-log.json") : FILES.buildLog;
writeFileSync(join(HERE, LOG_OUT), JSON.stringify(summary, null, 1) + "\n");
console.log(`wrote ${OUT}: ${scenes.length} scenes, ${T.end} frames (${Math.floor(T.end / FPS / 60)}:${String(Math.round(T.end / FPS % 60)).padStart(2, "0")}), ${cues.length} captions, ${lines.length} narration lanes`);
console.log(`fallbacks ${log.fallbacks.length}, dropped ${log.dropped.length}, converted ${log.converted.length}, defaults ${log.defaults.length}, notes ${log.notes.length} (${LOG_OUT})`);
console.log("chapter starts:", JSON.stringify(chapterTimes));

// ---------------------------------------------------------------------------------------------------------------------------------
function gradientSvg() {
  let seed = 11; const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const stars = Array.from({ length: 60 }, () => `<circle cx="${(rnd() * 1920).toFixed(1)}" cy="${(rnd() * 620).toFixed(1)}" r="${(0.6 + rnd() * 1.3).toFixed(2)}" fill="#ffffff" opacity="${(0.15 + rnd() * 0.4).toFixed(2)}"/>`).join("");
  return `<svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080" viewBox="0 0 1920 1080">
<defs><linearGradient id="sky" x1="0" y1="0" x2="0.35" y2="1"><stop offset="0" stop-color="#0b1230"/><stop offset=".55" stop-color="#1a1d4a"/><stop offset="1" stop-color="#2c2058"/></linearGradient>
<radialGradient id="glow" cx="1500" cy="240" r="900" gradientUnits="userSpaceOnUse"><stop offset="0" stop-color="#6d5bd0" stop-opacity=".22"/><stop offset="1" stop-color="#6d5bd0" stop-opacity="0"/></radialGradient></defs>
<rect width="1920" height="1080" fill="url(#sky)"/><rect width="1920" height="1080" fill="url(#glow)"/>${stars}</svg>
`;
}
