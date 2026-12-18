# Deep-dive production toolkit Implementation Plan

> **For agentic workers:** executed natively in the session that wrote it (user: "make this system in place", 2026-12-16). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** make the next 日本が寝てる間のAI話 deep dive faster than ep1 by moving review to cheap stages, catching known problems before a render, reusing pictures and renders, and replacing ep1's one-off scripts with one reusable episode tool.

**Architecture:** a Python toolkit at `tools/deepdive/` (stdlib + numpy + Pillow, already installed) with one CLI, `python3 tools/deepdive/dd.py <command> <episode dir>`. Each episode folder holds an `episode.json` that names its files, characters and style; the film builder (Node, `tools/deepdive/build_film.mjs`) reads it. Rendering still goes through Kumiki (`film:render`, `film:frame`, `film:review`) in a kumiki-ui worktree named by `KUMIKI_UI`; nothing here changes kumiki-ui.

**Tech Stack:** Python 3.13 (unittest), Node 22, ffmpeg, macOS Vision through `swift` (OCR), Kumiki film CLI.

**Spec:** the 2026-12-16 speed review in this session (ep1 cost: 186 images at ~413 s for 51 used = 21 h; draft 1 + six full-film review rounds A2–A7; 53 lines cut after voicing; one-off patch scripts). Channel design: `docs/superpowers/specs/2026-12-10-jp-ai-news-channel-design.md`.

## Global Constraints

- Never publish, schedule or upload; the toolkit makes files only.
- Loopback only; no network calls (Fish voice stays in the existing `voice.mjs`, run by hand).
- One heavy model at a time; image generation stays in `gen.py` (one image at a time).
- Never delete user content: caches are added to, never pruned, by the toolkit; the user prunes.
- Images contain no text (checked by OCR).
- Do not rerun ep1's `scenes/build_plan.py` until the keep-picks guard (Task 7) is in.
- Tests never touch the Keychain, the network or Kumiki (they stub the runner).
- Commit only when the user asks.

## Review Focus

- A board drawn on a dark plate with dark marker ink (ep1 A7 window boards) must fail lint.
- A cached part must never be reused when anything it shows changed: scene JSON, captions in its range, an asset file's bytes, the renderer commit or render flags.
- Scene times shift when an earlier line changes: the change finder must match scenes by content, not by start frame.
- The episode builder must reproduce ep1's current `ep1.film.json` byte for byte.
- Gates go stale when their input changes (script hash, film hash); `status` must say so.

---

### Task 1: episode config, CLI and gates
- Create `tools/deepdive/dd.py`, `tools/deepdive/deepdive/{__init__,episode,gates}.py`, tests.
- `episode.load(dir) -> Episode` reads `episode.json` (`kind: deep-dive-episode`, `schemaVersion: 1`) with defaults for every path.
- Gates: `script`, `storyboard`, `chapter`, `final`. `dd.py approve <gate> <ep>` records the SHA-256 of the gate's inputs (script → script file; storyboard/chapter/final → film file) in `review/gates.json`; `dd.py status <ep>` lists each gate as approved / stale / open and the next step.

### Task 2: lint
- `dd.py lint <ep> [--film F]`: errors and warnings with scene id, time and fix.
- Rules: `board-contrast` (WCAG ratio of the board ink against the picture under its rect at both camera ends; error < 3, warning < 4.5), `image-text` (Vision OCR finds text in a scene picture), `fish-reading` (digit + counter in Fish text without an approved reading: 章, 月, 日, 人, 本, 回, 年, 位…), `acronym` (an all-caps word not in the channel glossary, or its first use with neither the English nor the Japanese name on that line or its cards), `overlay-on-cast` (an overlay rect overlapping a bust's box), plus Kumiki `film:check` problems when `KUMIKI_UI` is set.
- Glossary: `reports/channel/glossary.json`.

### Task 3: cached render
- `dd.py render <ep> [--film F] [--out DIR] [--range A-B]`: parts cut at scene boundaries (~1800 frames), each keyed by SHA-256 of: the film minus scenes/captions/audio, its scenes and their neighbours with times made relative, the caption cues it overlaps (relative), the bytes of every file those reference, the renderer's git HEAD and the flags, **and the part's start frame** (decision 2026-12-16: the TV caption icons blink at seeded intervals counted from film frame 0, so the same scenes moved later draw different icon frames; measured: a scene shifted 30 frames differed only in the two icons, while a longer film with nothing moved was bit-identical. A timing change therefore re-renders the parts after it). Parts live in `reports/.render-cache/<key>/` and are reused across renders and episodes; the join and mix work as in `render_parts.py`.
- `--verify N`: re-render one frame of N reused parts with `film:frame` and compare before trusting the cache: ≥ 35 dB over the frame and ≥ 20 dB in the worst 32×32 block (H.264 loss alone measured 41 / 27.7 dB; a wrong icon 32.6 / 10.5 dB, so a whole-frame threshold alone cannot tell them apart).

### Task 4: change clip
- `dd.py changes <ep> <old film> <new film>`: matches scenes by content, lists added/changed scenes, renders only those (with 1 s handles, through the Task 3 cache) and joins them into `review/changes-<n>.mp4` with a burned label (scene id, film time) and the film's own sound.

### Task 5: storyboard
- `dd.py storyboard <ep>`: runs `film:review` (one audited still per scene) and writes one sheet per chapter, `review/storyboard/ch<N>.png`: each tile has the still, its time, the line(s) it carries, and for a scene whose picture is not made yet, the picture's prompt. Problems from `film:review` go into the lint list.

### Task 6: picture library
- `reports/library/library.json` + files: `dd.py library add <ep> <image ids…>` copies picked pictures with their prompt, kind, cast, tags and SHA-256 after intake checks (OCR text, 1920×1080); `dd.py library find <words>`; `dd.py library use <ep> <lib id> [as <image id>]` places a library picture as a pick in an episode (`images.json` entry `{"from_library": id}`), so `gen.py` skips it. Seed with ep1's plates and reusable scenes.

### Task 7: reusable builder
- `tools/deepdive/build_film.mjs` = ep1's builder with every episode-specific value read from `episode.json` (files, characters, stamps, outlines, drawn-big pictures, bright boards) and per-episode fixes from `edits/*.json` (overlay fixes/adds, shot rework). ep1 gets `episode.json` + `edits/`; acceptance: identical `ep1.film.json`.
- Move the generic tools (`audio_timing.py`, `apply_cut.py`, `make_publish.py`, `render_parts.py` → Task 3) under `tools/deepdive/`; ep1 copies stay until the user approves removing them.
- `build_plan.py` guard: refuses to retire a picked picture.

### Task 8: docs
- `docs/how-to-make-deep-dives.md` (stages, gates, commands, Google app in Production so the YouTube sign-in does not expire weekly); `docs/INDEX.md` row.
