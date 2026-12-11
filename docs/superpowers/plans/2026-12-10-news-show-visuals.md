# Broadcast Graphics (K1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Six reusable kumiki-ui registry items that let any explainer or news film show Japanese-TV-style graphics at 16:9 and 9:16. The graphics are テロップ captions with a corner topic label and date stamp, a めくり reveal board, chapter / 3-line summary / viewpoint / quote cards, an attributed screenshot card with a 引用 frame, and a dated timeline.

**Architecture:** Each item is a pure, Node-safe plan module (`compileX(content, timing) → {plan, problems}`, `xAt(plan, frame)`) plus a React view that takes `frame` from the host and owns no clock. A small shared item holds safe-area metrics, text fitting, cue types and theme variables. A gallery film renders every item at both sizes through `film:review`, which writes the contact sheet and the rendered-text audit.

**Tech Stack:** TypeScript, React, Vitest + Testing Library, Storybook, the kumiki film tools (`npm run film:review`). No new npm dependencies.

**Spec:** `/Users/yukiumetsu/orca/workspaces/content-gen/jp-ai-news/docs/superpowers/specs/2026-12-10-jp-ai-news-channel-design.md` (§5.1, §5.2, §5.4 show grammar, §9 allowed visuals, §11 kumiki-ui, §12 K1 row). Background on Japanese TV grammar: `/Users/yukiumetsu/orca/workspaces/content-gen/jp-ai-news/docs/research/2026-12-10-jp-ai-news-channel-scan.md` §1.

**Repository:** `/Users/yukiumetsu/orca/workspaces/kumiki-ui/news-show`, branch `YukiUmetsu/news-show-visuals`. Never touch the other kumiki-ui worktrees or the main checkout.

## Global Constraints

- **kumiki-ui `AGENTS.md` is binding.** The rules that matter most here:
  - No consumer, channel or industry names in code, docs, stories or demo copy. Demo text is generic Japanese and English about invented products (`Model X 2`, `Acme Labs`).
  - `kebab-case` registry names, `PascalCase` exports, `--km-` CSS variables, `data-km-` attributes. Registry code never imports from `src/`.
  - One absolute-frame clock: views take a `frame` prop. No `setTimeout`, CSS transitions, CSS animations or accumulating state, so seeking backward gives the same pixels.
  - Text never silently truncates. It shrinks by bisection down to a minimum, then the plan or view reports `layout-impossible` / `data-km-overflow="true"`.
  - Each item ships with a spec in `docs/component-specs/<name>.md` (from `templates/component-spec.md`), a story in 16:9 and 9:16 with long Japanese text, unit tests, a `REGISTRY_GROUP` entry `"Video production"` in `src/catalog/catalog-groups.ts`, a `CATALOG_PREVIEWS` entry and a `CATALOG_DOCS` entry in `src/catalog/catalog-metadata.ts`, and a regenerated `docs/component-status.md` (`npm run docs:status`).
- **Show grammar (spec §5.4):**
  - Captions are white with a dark edge (stroke, not a dark band) at one size.
  - Each caption has at most one accent keyword, in the accent colour.
  - The warning style (red with black) is only for a risk.
  - The corner label shows the current topic and stays on screen.
  - The めくり board uses one peel sound for every cell. It warns at more than 6 reveals per 7 minutes, so `reveal-board` refuses more than 6 cells.
- **Motion.** Each element enters fast (≤ 12 frames at 30 fps), then holds while it is read. During a hold something meaningful still moves, such as a slow push of at most 2% over the hold, an underline being drawn, or the next cell's sheet lifting slightly before its peel. Nothing flashes or blinks. Reduced motion turns every enter into a ≤ 6-frame fade and every hold into a still.
- **Sizes.** Designs are authored at 1920×1080 and 1080×1920 and sized in `cqw` inside a `containerType: "inline-size"` box.
  - The safe area is the preset `safeInset`. For portrait, use the intersection of `youtube-shorts` and `tiktok`, taking the larger inset per side.
  - Minimum essential text is 54 px at the output size: `2.8cqw` landscape, `5cqw` portrait.
  - The caption base size is `3.6cqw` landscape and `6cqw` portrait.
- **Sound.** Views never play audio. They return cues `{id, frame, sound?, align?}`. The peel sound id is `paper-peel` (already in `assets/sound/catalog.json`).
- **Fonts.** Text uses `var(--km-bc-font)`, defaulting to `"Hiragino Sans", "Hiragino Kaku Gothic ProN", "Noto Sans JP", "Noto Sans CJK JP", "Yu Gothic", Meiryo, system-ui, sans-serif`, with `lang` set on each text node from content (default `ja`). It is independent of `--km-font-cjk`, whose Korean faces come first.
  - The show face is Hiragino Sans W8. Every view draws at `BROADCAST_FONT_WEIGHT` (800), set on the stage. The gallery pins `--km-bc-font: "Hiragino Sans"` through the slot's `theme`. A host pins one W8 webfont the same way for identical renders.
- **Checks before each commit:**
  - `npx vitest run --project unit tests/<file>`
  - `npx eslint <changed paths>`
  - `npm run registry:validate`
  - `npm run catalog:check`
  - `npm run -s docs:check`
  - The final task also runs `npm run typecheck`, `npm test`, `npm run registry:smoke` and `npm run film:review` on the gallery film.

## Review Focus

1. **Japanese headlines with no spaces that are longer than the box**, for example a 60-character headline in a portrait めくり cell. Expected: the text shrinks to the minimum and wraps at character boundaries without splitting a Latin word such as `GPT-5.5`. Beyond that it reports `layout-impossible`, and nothing is clipped. Test in Tasks 2 and 3.
2. **Seeking backward or jumping to a frame mid-peel.** Expected: the frame looks identical whether reached by playing or by seeking. Pure `xAt` tests in each task compare `at(plan, f)` computed directly against the value reached after visiting other frames first.
3. **Content that breaks a rule the host might not check**: an accent word missing from its caption, a warning caption with an accent, a quote in English with no translation, a source card with no attribution, timeline dates out of order. Expected: an error-level `problem` from `compile*`, and the view renders an explicit error state, never a silent fallback. Tests in each task.
4. **Portrait layout under TikTok's right-hand buttons and bottom caption.** Expected: every essential text box is inside the portrait safe intersection. The gallery `film:review` report shows zero `outside-safe-area` text findings. Task 7.
5. **Reduced motion.** Expected: no transform-based movement and the final state readable on the first frame after the enter fade. Tests compare `xAt(plan, f, {reducedMotion: true})` values. Task 7's gallery includes one reduced-motion output frame per item.

---

## File structure

All new registry files live in `registry/video/broadcast/`:

| Item | Files |
|---|---|
| `broadcast-graphics-core` | `broadcast-core.ts` (metrics, insets, cues, easing, theme defaults), `broadcast-fit.tsx` (`useFitText`, `BroadcastStage`) |
| `telop-layer` | `telop-layer.ts`, `telop-layer.tsx` |
| `reveal-board` | `reveal-board.ts`, `reveal-board.tsx` |
| `briefing-cards` | `briefing-cards.ts` (chapter, summary lines, perspective board, quote plans), `briefing-cards.tsx` |
| `attributed-media` | `attributed-media.ts`, `attributed-media.tsx` (`SourceCard`, `QuotationFrame`) |
| `dated-timeline` | `dated-timeline.ts`, `dated-timeline.tsx` |

Other files:
- Stories go in `src/video/broadcast.stories.tsx`.
- Tests go in `tests/broadcast-core.test.ts`, `tests/broadcast-telop-layer.test.tsx`, `tests/broadcast-reveal-board.test.tsx`, `tests/broadcast-briefing-cards.test.tsx`, `tests/broadcast-attributed-media.test.tsx` and `tests/broadcast-dated-timeline.test.tsx`.
- Gallery film: `examples/film/broadcast-graphics.film.json`, plus the slot cases in `src/film/film-slots.tsx` (`renderBroadcastSlot`, in a new `src/film/broadcast-slots.tsx`).

---

### Task 1: Workspace and `broadcast-graphics-core`

**Files:**
- Create: `registry/video/broadcast/broadcast-core.ts`, `registry/video/broadcast/broadcast-fit.tsx`, `tests/broadcast-core.test.ts`, `docs/component-specs/broadcast-graphics-core.md`
- Modify: `registry.json`, `src/catalog/catalog-groups.ts`, `src/catalog/catalog-metadata.ts`, `docs/component-status.md`

**Interfaces:**
- Produces from `broadcast-core.ts`:
  - `type BroadcastLayout = "landscape" | "portrait"`
  - `layoutFor(width: number, height: number): BroadcastLayout`
  - `type Inset = { left: number; right: number; top: number; bottom: number }` (fractions)
  - `intersectInsets(...insets: Inset[]): Inset` (max per side)
  - `PORTRAIT_SAFE: Inset`, the intersection of the `youtube-shorts` and `tiktok` presets read from `registry/video/platform-presets.json` (registryDependency `video-platform-presets`)
  - `LANDSCAPE_SAFE: Inset`, the `youtube` preset
  - `interface BroadcastCue { id: string; frame: number; sound?: string; align?: "start" | "peak" }`
  - `interface BroadcastProblem { severity: "error" | "warning"; code: string; message: string; path?: string }`
  - `interface BroadcastTiming { fps: { num: number; den: number }; durationFrames: number }`
  - `assertFrame(frame: number): void` (safe non-negative integer, else `RangeError`)
  - `ease.outCubic(t)`, `ease.inOutSine(t)` and `clamp01(t)`
  - `enterProgress(frame, start, frames, reducedMotion): number`
  - `holdPush(frame, start, end, reducedMotion): number`, which returns a scale between 1 and 1.02 that rises linearly over the hold, or 1 with reduced motion
  - `BROADCAST_THEME_DEFAULTS: Record<string, string>` for `--km-bc-ink` `#ffffff`, `--km-bc-edge` `rgba(0,0,0,.88)`, `--km-bc-accent` `#ffd23f`, `--km-bc-warning` `#e8202a`, `--km-bc-warning-edge` `#000000`, `--km-bc-panel` `#14213d`, `--km-bc-panel-ink` `#ffffff`, `--km-bc-paper` `#f4efe4`, `--km-bc-paper-ink` `#1b1b1b`, `--km-bc-muted` `rgba(255,255,255,.72)` and `--km-bc-font`. These are an anonymous demo theme; hosts override them.
  - `MIN_TEXT_CQW = { landscape: 2.8, portrait: 5 }`
- Produces from `broadcast-fit.tsx`:
  - `useFitText(ref, key: string, minRatio: number): void`. It bisects over `--km-fit` (7 steps, as `useFitHeight` does in `registry/video/shodo/shodo-kanji-card.tsx:48`), re-fits on `document.fonts.ready` and ResizeObserver, and sets `data-km-fit` and `data-km-overflow`.
  - `BroadcastStage`, a `forwardRef<HTMLDivElement>` that fills its parent. Props are `{ layout?: BroadcastLayout; safeInset?: Inset; theme?: Partial<Record<string,string>>; className?; style?; children }`. It applies `containerType: "inline-size"`, the theme variables and `data-km-broadcast-layout`, and positions a `data-km-safe` box. When `layout` is not given it is measured once from the element's box.

- [ ] **Step 1: Prepare the worktree without downloading.** Run `cp -cR /Users/yukiumetsu/Documents/projects/services/kumiki-ui/node_modules /Users/yukiumetsu/orca/workspaces/kumiki-ui/news-show/node_modules`. This is an APFS clone; the lockfile is identical to the main checkout's at `dcb8bdf7`. Confirm `git status` stays clean (`node_modules` is ignored). Then run `npm run registry:validate && npm run catalog:check` and record the baseline result.
- [ ] **Step 2: Write the failing tests** in `tests/broadcast-core.test.ts`:
  - `intersectInsets takes the larger inset per side`
  - `PORTRAIT_SAFE covers both short-video presets`: compare with the JSON values, which today give left .08, right .12, top .09, bottom .19.
  - `enterProgress is pure and seekable`: the value at frame 7 is the same computed directly or after visiting frames 30 and 2.
  - `holdPush stays within 1..1.02 and is 1 with reduced motion`
  - `assertFrame rejects negative, fractional and NaN`
  - `BroadcastStage sets layout and safe box data attributes`: an RTL render with `layout="portrait"` asserts `data-km-broadcast-layout="portrait"` and that the safe box style `bottom` is `19%`.
- [ ] **Step 3: Run** `npx vitest run --project unit tests/broadcast-core.test.ts`. Expected: FAIL.
- [ ] **Step 4: Implement** both files. Add the registry item `broadcast-graphics-core` with `registryDependencies: ["video-platform-presets"]`, the spec doc and the catalog entries, then run `npm run docs:status`.
- [ ] **Step 5: Run** the unit test, `registry:validate`, `catalog:check` and `docs:check`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(broadcast): add shared stage, safe area and text fitting for broadcast graphics`.

### Task 2: `telop-layer`

**Files:**
- Create: `registry/video/broadcast/telop-layer.ts`, `telop-layer.tsx`, `tests/broadcast-telop-layer.test.tsx`, `docs/component-specs/telop-layer.md`, and the `TelopLayer` stories in `src/video/broadcast.stories.tsx`
- Modify: registry, catalog and status files as in Task 1

**Interfaces:**
- Consumes: Task 1 exports; `readableCaptionFrames` from `registry/visual/explainer-principles.ts` (registryDependency `explainer-principles`).
- Produces:
  - `interface TelopCaption { id: string; startFrame: number; endFrame: number; text: string; lang?: string; accent?: string; tone?: "normal" | "warning" }`
  - `interface TelopLayerContent { captions: TelopCaption[]; cornerLabel?: { text: string; sub?: string; lang?: string }; dateStamp?: { text: string; lang?: string } }`
  - `compileTelopLayer(content, timing: BroadcastTiming): { plan: TelopPlan | null; problems: BroadcastProblem[] }`
  - Error codes:
    - `caption-overlap`
    - `accent-not-found` (the accent is not an exact substring)
    - `accent-on-warning`
    - `empty-text`
    - `frame-range`
  - Warning code: `caption-too-short`, when a caption is shorter than `readableCaptionFrames`.
  - `telopAt(plan, frame, options?: { reducedMotion?: boolean }): TelopState`
  - `TelopState = { caption: { id; segments: { text: string; accent: boolean }[]; tone; enter: number /*0..1*/ } | null; corner: {...} | null; date: {...} | null }`
  - `TelopLayer` props: `{ plan: TelopPlan; frame: number; layout?: BroadcastLayout; reducedMotion?: boolean; theme?; className?; style? }`
- Rules:
  - A caption enters over 4 frames: opacity 0→1 and a `translateY` from `0.6cqw` to 0. It cuts out at `endFrame`.
  - Caption box: bottom-centred inside the safe box, max width 84% of the safe width, at most 2 lines at full size. White text with `-webkit-text-stroke: .16em var(--km-bc-edge)` and `paint-order: stroke fill`, weight 800.
  - The accent segment uses `--km-bc-accent`. The warning tone uses `--km-bc-warning` fill with a `--km-bc-warning-edge` stroke, and no accent is allowed.
  - Corner label: top-left of the safe box, a solid `--km-bc-panel` box with `--km-bc-panel-ink` text. Font size is `MIN_TEXT_CQW` (2.8 / 5 cqw). The label may take 100% of the safe width and is fitted at ratio 1 with overflow reported. The optional `sub` is on a second line at the same size and weight, in `--km-bc-muted`. `compileTelopLayer` takes the layout and warns `corner-label-long`.
  - Date stamp: top-right of the safe box in landscape; in portrait, directly under the corner label. It uses `--km-bc-ink` with the edge stroke, at `MIN_TEXT_CQW`.
  - Fitting uses `useFitText(minRatio = MIN_TEXT_CQW[layout] / base)`.
  - Each caption sets `data-km-telop-caption=<id>`, and the warning tone sets `data-km-tone="warning"`.

- [ ] **Step 1: Write the failing tests:**
  - `splits the accent once`: `"OpenAIが新モデルを発表"` with accent `"新モデル"` gives 3 segments with the middle one accented. Demo text uses `Acme Labsが新モデルを発表`.
  - `missing accent is an error`
  - `warning with accent is an error`
  - `overlapping captions are an error`
  - `too-short caption is a warning`: a 40-character Japanese caption shown for 30 frames.
  - `enter is 0, .5 and 1 at caption frames 0, 2 and 4`; with `reducedMotion` the same 4-frame ramp drives opacity only, and `translateY` is always 0.
  - `telopAt is identical after seeking backward`
  - `renders corner label and date stamp in portrait below each other`: RTL, asserting DOM order and `data-km-*` attributes.
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Implement** the item, spec, stories and catalog entries. The stories are `TelopLayer/Landscape`, `TelopLayer/Portrait` and `TelopLayer/LongJapanese`, each with a frame control.
- [ ] **Step 4: Run** the unit test, `registry:validate`, `catalog:check` and `docs:check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(broadcast): add telop captions with accent, warning, corner label and date stamp`.

### Task 3: `reveal-board` (めくり)

**Files:**
- Create: `registry/video/broadcast/reveal-board.ts`, `reveal-board.tsx`, `tests/broadcast-reveal-board.test.tsx`, `docs/component-specs/reveal-board.md`, and the stories
- Modify: registry, catalog and status files

**Interfaces:**
- Produces:
  - `interface RevealCell { id: string; marker: string /*e.g. "1"*/; cover?: string /*text on the sheet before reveal*/; value: string; lang?: string; revealFrame: number; tone?: "normal" | "accent" | "warning" }`
  - `interface RevealBoardContent { title?: string; lang?: string; cells: RevealCell[] }`
  - `compileRevealBoard(content, timing): { plan; problems }`
  - Error codes:
    - `too-many-cells`, for more than 6 cells
    - `too-many-cells-portrait`, for more than 4 cells in a portrait plan; the timing carries `layout`
    - `reveal-out-of-range`
    - `duplicate-id`
    - `empty-text`
  - Warning code: `reveals-too-close`, when two reveals are less than 0.75 s apart.
  - `revealBoardAt(plan, frame, { reducedMotion? }) → { cells: { id; peel: number /*0..1*/; settled: boolean; anticipation: number /*0..1, a corner dog-ear lifts in the frames before the peel*/ }[]; settle: number; underline: number; push: number }`
  - `revealPeelGeometry(state, width, height, reducedMotion?) → { travel, maxTravel, cover, flap, shadow }`. Anticipation lifts a corner dog-ear, not the sheet. `push` is on the board.
  - `revealBoardCues(plan) → BroadcastCue[]`: for every cell, `{id: "<id>/peel", frame: revealFrame, sound: "paper-peel", align: "start"}` and `{id: "<id>/landed", frame: revealFrame + 12}`.
  - `RevealBoard` props: `{ plan; frame; layout?; reducedMotion?; theme?; className?; style? }`
- Rules:
  - **Layout.** Rows of cells, each with the marker in a square on the left and the value on the right. Landscape uses 1 column for ≤ 3 cells and 2 columns for 4–6. Portrait uses 1 column. Cells share equal heights and fill the safe box under an optional title.
  - **Sheet.** A `--km-bc-paper` cover over the value, inside its cell.
  - **Peel.** An in-plane corner peel over 12 frames from the top-right corner, with a straight diagonal fold. The cover is clipped behind the fold (clip-path polygon). The folded flap is in `--km-bc-paper-back`, shaded toward the fold. A narrow contact shadow sits ahead of the fold. Everything is clipped to the cell. The ease is `t²`. There is no highlight and no value scale.
  - **Anticipation.** A small corner dog-ear (0.2 of the cell height) in the frames before the peel.
  - **Headline entrance.** Settle over the last 8 frames of the peel (0.4 em rise and opacity, masked by the cell); then the accent underline over 8 frames.
  - **Reduced motion.** A 6-frame fade of the cover, no fold.
  - Minor 3: `reveal-out-of-range` when `revealFrame + 12 > durationFrames - 1`.
  - **Text fitting.** Each value uses `useFitText`. Latin words stay whole: use `overflow-wrap: anywhere` for CJK and wrap each Latin run in a `<span style="white-space:nowrap">`, from a pure `segmentForWrap(text)` helper that is exported and tested.

- [ ] **Step 1: Write the failing tests:**
  - `seven cells is an error`
  - `five cells in portrait is an error`
  - `peel runs 0→1 over 12 frames and is seekable`
  - `anticipation rises only in the 10 frames before the reveal`
  - `cues name peel and landed frames with paper-peel`
  - `reveals 10 frames apart at 30 fps is a warning`
  - `segmentForWrap keeps Model-X.5 and Model X 2 whole`: `"Acme LabsのModel X 2が登場"` gives the Latin runs `Acme Labs` and `Model X 2` as nowrap spans.
  - `reduced motion has no fold`: no fold geometry is computed, and the cover fades over 6 frames.
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Implement** the item, spec, stories and catalog entries. The stories are `RevealBoard/Headlines3Landscape`, `RevealBoard/Headlines3Portrait` and `RevealBoard/SixCellsLandscape`.
- [ ] **Step 4: Run the checks.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(broadcast): add a めくり reveal board with peel cues`.

### Task 4: `briefing-cards`, chapter card and summary-lines card

**Files:**
- Create: `registry/video/broadcast/briefing-cards.ts`, `briefing-cards.tsx`, `tests/broadcast-briefing-cards.test.tsx`, `docs/component-specs/briefing-cards.md`, and the stories
- Modify: registry, catalog and status files

**Interfaces:**
- Produces:
  - **Chapter card.**
    - `interface ChapterCardContent { kicker?: string /*e.g. "そもそも"*/; index?: string; question: string; lang? }`
    - `compileChapterCard(content, timing)` returns errors `empty-text` and `too-short` (needs at least `readableCaptionFrames(question) + 12` frames).
    - `chapterCardAt(plan, frame, opts) → { kicker: number; wipe: number /*question mask 0..1*/; push: number }`
    - Timing: the kicker enters over frames 0–6, the question is wiped left to right over frames 4–16, then `holdPush` runs.
  - **Summary-lines card.**
    - `interface SummaryLinesContent { title: string /*e.g. "今日の3行"*/; lines: { text: string; accent?: string; frame: number }[]; lang? }`
    - Errors: `too-many-lines` (more than 3), `accent-not-found`, `line-order`.
    - `summaryLinesAt(plan, frame, opts) → { title: number; lines: { enter: number; check: number /*a check mark is drawn after enter*/ }[] }`
    - Each line slides in over 8 frames, then a check mark stroke draws over 8 frames.
    - `summaryLinesCues(plan)` gives `{id: "line-<n>/in", frame}` for each line.
  - Views: `ChapterCard` and `SummaryLinesCard`, each with props `{ plan; frame; layout?; reducedMotion?; theme?; className?; style? }`. Both fill a `BroadcastStage` panel on `--km-bc-panel`, and the question / line text uses `--km-bc-panel-ink` with the accent segment.

- [ ] **Step 1: Write the failing tests:**
  - `four summary lines is an error`
  - `line frames must ascend`
  - `chapter wipe is 0 at 4 and 1 at 16`
  - `check mark starts only after the line has entered`
  - `chapter card too short for its question is an error`
  - `both cards seek identically`
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Implement** both cards, with stories in both layouts and long Japanese questions.
- [ ] **Step 4: Run the checks.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(broadcast): add chapter and summary-lines cards`.

### Task 5: `briefing-cards`, perspective board and attributed quote

**Files:**
- Modify: `registry/video/broadcast/briefing-cards.ts`, `briefing-cards.tsx`, `tests/broadcast-briefing-cards.test.tsx`, `docs/component-specs/briefing-cards.md`, and the stories

**Interfaces:**
- Produces:
  - **Perspective board.**
    - `interface PerspectiveColumn { id: string; lens: string /*display label, e.g. "米メディア"*/; stance: string; source: { publisher: string; date?: string }; tone?: "neutral" | "concern" | "favour"; frame: number; lang? }`
    - `interface PerspectiveBoardContent { question?: string; columns: PerspectiveColumn[]; contrast?: { a: string; b: string; label?: string /*default "≠"*/ }; lang? }`
    - Errors: column count outside 2–4 (`column-count`), `missing-source` (empty publisher), `unknown-contrast-id`, `empty-text`, `duplicate-id`, `column-out-of-range` and `question-long`.
    - Warning: `stance-long`, for a stance over 60 characters, which then needs the minimum text size.
    - `perspectiveBoardAt(plan, frame, opts) → { question: number; columns: { enter: number }[]; contrast: number; push: number }`, where `push` starts at the first column's entrance per Minor 9
    - Layout: landscape puts the columns side by side; portrait stacks them as rows.
    - Each column shows the lens label as a chip, the stance (large), and a source line `出典: {publisher}{ · date}` at no less than the minimum text size.
    - The contrast marker draws once both its columns have entered: a connector between them with the label in the accent colour.
    - Tone: `concern` uses the warning colour only on the chip border, never on the text body. `favour` uses the accent.
  - **Attributed quote.**
    - `interface AttributedQuoteContent { quote: string; quoteLang: string; translation?: string; displayLang?: string /*default "ja"*/; speaker: { name: string; role?: string }; source: { publisher: string; date?: string } }`
    - Errors: `missing-translation` (when `quoteLang` differs from `displayLang` and there is no translation), `missing-source`, `empty-text`.
    - `attributedQuoteAt(plan, frame, opts) → { quote: number; translation: number; byline: number }`
    - With a translation: the original appears small, at 1× the minimum text size, and the translation large, with a `訳` chip. Without one, the quote itself is large.
  - Views: `PerspectiveBoard` and `AttributedQuote`, with the same prop shape as Task 4.

- [ ] **Step 1: Write the failing tests:**
  - `one column is an error, five is an error`
  - `missing publisher is an error`
  - `contrast waits for both columns`
  - `English quote without translation is an error in ja display`
  - `Japanese quote needs no translation`
  - `portrait stacks columns`: RTL, asserting `data-km-direction="column"`.
  - `source line is present for every column`
- [ ] **Step 2: Run the test.** Expected: FAIL.
- [ ] **Step 3: Implement** both components, with stories that include a 4-column landscape board, a 3-row portrait board, and a quote with a translation.
- [ ] **Step 4: Run the checks.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(broadcast): add perspective board and attributed quote`.

### Task 6: `attributed-media` and `dated-timeline`

**Files:**
- Create: `registry/video/broadcast/attributed-media.ts`, `attributed-media.tsx`, `dated-timeline.ts`, `dated-timeline.tsx`, `tests/broadcast-attributed-media.test.tsx`, `tests/broadcast-dated-timeline.test.tsx`, two spec docs, and the stories
- Modify: registry, catalog and status files

**Interfaces:**
- `attributed-media`:
  - **Source card.**
    - `interface SourceAttribution { publisher: string; url: string; title?: string; capturedAt: string /*ISO 8601*/ }`
    - `interface SourceCardContent { image: { src: string; alt: string; width: number; height: number }; attribution: SourceAttribution; focus?: { x: number; y: number; w: number; h: number; frame: number } /*0..1 of the image*/; label?: string }`
    - Errors: `missing-attribution` (any empty field, or `capturedAt` not parseable), `focus-out-of-bounds`.
    - Warning: `low-resolution`, when `image.width` is under half the rendered width (checked in `compileSourceCard(content, timing & { outputWidth })`).
    - `sourceCardAt(plan, frame, opts) → { enter: number; pan: { scale: number; x: number; y: number }; highlight: number }`
    - The card enters with a scale from 0.96 to 1 over 10 frames, then pans toward the focus region (at most 1.35× scale) by `focus.frame + 20`, and a highlight box stroke draws over 8 frames.
    - Attribution bar under the image: `{publisher} · {host of url} · {YYYY/MM/DD} 取得`, formatted with `Intl.DateTimeFormat("ja-JP")` when `lang` is `ja`.
  - **Quotation frame.**
    - `interface QuotationAttribution { owner: string; title: string; url: string; date: string }`
    - `QuotationFrame` props: `{ attribution: QuotationAttribution; label?: string /*default "引用"*/; frame: number; children: ReactNode /*the host's media, which owns its own media timing*/; layout?; theme?; className?; style? }`
    - It draws a frame around `children` with the label chip and a single attribution line.
    - With a missing or empty attribution field it renders `data-km-status="error"` and a visible message `引用元が不明です` instead of `children`. It never shows unattributed media.
- `dated-timeline`:
  - `interface TimelineEvent { id: string; date: string /*YYYY-MM-DD*/; label: string; detail?: string; kind?: "past" | "now" | "future"; frame: number }`
  - `interface DatedTimelineContent { events: TimelineEvent[]; lang?: string; dateStyle?: "short" | "long" }`
  - Errors: `invalid-date`, `unsorted-dates`, `duplicate-id`, `too-many-events` (more than 8).
  - `datedTimelineAt(plan, frame, opts) → { axis: number; events: { enter: number }[]; scroll: number }`
  - Layout: landscape uses a horizontal axis and portrait a vertical one.
  - Visible capacity is 5 events landscape and 4 portrait. When there are more, `scroll` eases over 12 frames to keep the newest entered event in view.
  - `future` events have dashed connectors and an outline marker. `now` gets a filled accent marker.
  - Dates are formatted with `Intl.DateTimeFormat(lang)`: `"short"` gives `12/9` for ja, `"long"` gives `2026年12月9日`.

- [ ] **Step 1: Write the failing tests:**
  - `source card without capturedAt is an error`
  - `focus outside the image is an error`
  - `low resolution is a warning at 1920 wide with a 700 px image`
  - `attribution line shows publisher, host and capture date in ja`
  - `quotation frame without owner renders the error state and not its children`
  - `timeline rejects unsorted dates`
  - `timeline scrolls once a sixth landscape event enters`
  - `ja short date is 12/9`
  - `future events render dashed connectors`
- [ ] **Step 2: Run the tests.** Expected: FAIL.
- [ ] **Step 3: Implement** both items, specs, stories and catalog entries. Story images are local placeholder SVG files drawn for the demo, never real screenshots.
- [ ] **Step 4: Run the checks.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(broadcast): add attributed source card, quotation frame and dated timeline`.

### Task 7: Gallery film, contact sheets and final checks

**Files:**
- Create: `src/film/broadcast-slots.tsx`, `examples/film/broadcast-graphics.film.json`
- Modify: `src/film/film-slots.tsx` (add `case "broadcast": return renderBroadcastSlot(content, context);`)

**Interfaces:**
- `renderBroadcastSlot(content: SlotContent, context: SlotContext): ReactNode`. `content.props.item` selects one of `"telop" | "reveal-board" | "chapter" | "summary-lines" | "perspective" | "quote" | "source" | "quotation" | "timeline"`, and `content.props.content` holds that item's content JSON. It compiles with `{fps: context.fps, durationFrames: context.durationFrames, layout}` and throws a `RangeError` that lists the problems when any is an error. It renders inside `BroadcastStage` with `layout = layoutFor(context.width, context.height)`.
- Film: `schemaVersion 1`, fps 30. Outputs are `landscape` 1920×1080 and `portrait` 1080×1920. Use one scene per item, 90–150 frames each, with demo Japanese copy about invented products. It needs at least:
  - a 3-headline めくり board with long titles;
  - a telop sequence with an accent and a warning caption;
  - a 4-lens perspective board with a contrast;
  - a translated quote;
  - a source card with focus;
  - a quotation frame around a plain placeholder panel;
  - a 6-event timeline with future events;
  - a 今日の3行 card;
  - a chapter card.
  Copy the scene format from `examples/film/ink-brush-studies.film.json`.

- [ ] **Step 1: Run** `npm run film:review -- examples/film/broadcast-graphics.film.json`. Expected: FAIL (unknown slot).
- [ ] **Step 2: Implement** `broadcast-slots.tsx` and the case.
- [ ] **Step 3: Run `film:review` again.** Expected: it writes `dist/film-review/<id>/landscape.png` and `portrait.png` plus `report.json`.
- [ ] **Step 4: Read `report.json`.** It must have zero rendered-text findings of kind collision, clipped, outside-safe-area or small-type. Fix every finding at its cause (layout or fit), never by loosening the audit. Re-run until clean.
- [ ] **Step 5: Inspect both contact sheets** and at least one full-size frame per scene with `npm run film:frame -- examples/film/broadcast-graphics.film.json --frame=N`. Check that Japanese wraps without orphaned single characters on a line, the accent is on one keyword, the portrait layout stays clear of the right and bottom app areas, and nothing overlaps. Fix and re-run.
- [ ] **Step 6: Run the full checks:** `npm run typecheck && npm run lint && npm test && npm run registry:validate && npm run registry:smoke && npm run catalog:check && npm run -s docs:check`. Expected: all pass. Record any pre-existing failure with the output and evidence that it also fails on `origin/main`.
- [ ] **Step 7: Commit** `feat(broadcast): add gallery film and contact-sheet review for broadcast graphics`.

---

## After merge (not part of this branch)

Pinning in content-gen happens only after the user approves the kumiki-ui merge:
1. Add the six item names to `apps/web/kumiki.config.json` `items`.
2. Move `commit` to the merged SHA.
3. Run `pnpm kumiki:update` and then `pnpm kumiki:verify`.

That pin is its own small content-gen PR, which N3 needs.
