# How to make a deep-dive episode

A deep dive (日本が寝てる間のAI話) is a long manga-style film with two hosts, built by Kumiki from files in one episode folder.
Ep 1 took seven full-film review rounds. Most of that time went on problems a machine can find, and on whole renders for small
changes. This guide is the faster path: **the creator approves each stage once, checks run before a render, and a review
clip shows only what changed.**

Everything runs from the repository root with `python3 tools/deepdive/dd.py <command> <episode folder>`. Commands that render
need `KUMIKI_UI` set to a kumiki-ui **worktree** (never the shared checkout), with PRs #719–#722 in it, for example
`export KUMIKI_UI=~/orca/workspaces/kumiki-ui/source-card-label`. Nothing here uploads anything.

## The episode folder

`reports/episodes/<nn-name>/episode.json` names the episode's files. A key it leaves out takes the default:

| Key | Default | What it is |
|---|---|---|
| `script` | `script.md` | lines as `\| id \| who \| subtitle \| fish \| … \|` rows under `## N. title` chapters |
| `plan` | `episode-plan.md` | chapter table `\| N \| m:ss \| title \|` |
| `captions` | `captions.json` | caption chunks per line |
| `film` / `buildLog` | `film.json` / `build-log.json` | what `dd.py build` writes |
| `lines`, `timing` | `audio/lines.json`, `audio/timing.json` | voiced takes and their measured timing |
| `shots`, `images`, `imageDir`, `boardRects` | `scenes/…` | shot plan, picture queue, pictures, measured whiteboards |
| `sources` | `sources/sources.json` | captured pages and clips |
| `channel` | `../..` | the channel folder (`reports/`): `show.json`, `glossary.json`, `readings.json`, `library/`, `.render-cache/` |

`"build"` holds the episode's build settings: `brightBoards` (plates that are a straight-on whiteboard), `drawnBig` (picture
id → host pack, for pictures with a host drawn large, so the caption icon steps away), and `edits`: JSON files of corrections
made after review: `overlayFixes`, `overlayAdds`, `overlayReplace`, `rework` and `clipCaptions`. Ep 1 is the worked example.

The channel's `reports/show.json` holds what every episode shares: the two hosts (who, pack, name, outline, placement), the
font, the source stamps and the caption colours. Change the show there, not in an episode.

## Stages and gates

Ep 2 needed about a dozen edit scripts after voicing. Most of the notes were about the angle, the words or the pictures, which
are cheap to change before anything is voiced. So the creator now looks at three things **before** voicing, then the
storyboard, then one full render. Every look happens on the review page (below), and [the house style](deep-dive-house-style.md) lists the
rules the agent checks first.

1. **Outline** (checkpoint 1). The agent writes `review/outline.json` (format below): the angle, why now, what Japan has not
   covered, the chapter order, what is cut, three packaging ideas and the first 60 seconds.
2. **Script** (checkpoint 2, `script` gate). `dd.py check <ep>` runs every house rule on the script (below). The review page
   shows the length per chapter and the script a few lines per screen, each with its flags. Mark Shorts here (`[short:name]`).
3. **Pictures** (checkpoint 3). Look in the library first (below), generate only what is missing, then review every chosen
   picture next to its line on the review page. A redraw now costs one picture, not a re-render.
4. **Voice and timing.** Make the takes (`voice.mjs`), then apply any cut with `python3 tools/deepdive/apply_cut.py <cut.json> <ep>`,
   then `python3 tools/deepdive/audio_timing.py <ep>`.
5. **Build and lint.** `dd.py build <ep>` writes the film and runs the lint. Fix every error before rendering.
6. **Storyboard** (`storyboard` gate). `dd.py storyboard <ep>` renders one still per scene (1280×720) and one sheet per chapter
   in `review/storyboard/`. The review page shows each still with what is said over it.
7. **Chapter** (`chapter` gate). Optional: `dd.py render <ep> --range=m:ss-m:ss` to check one chapter's motion and sound.
8. **Final** (`final` gate). `dd.py render <ep>`; the review page plays it chapter by chapter. After a round of fixes,
   `dd.py changes <ep> <old.film.json> <new.film.json>` makes `review/changes-<old>-<new>.mp4` with only the scenes that
   changed, and the page shows it first.
9. **Publish.** `make_publish.py metadata` and `shorts`, and `dd.py subs` (below), in one pass. Then the review page shows the
   title, thumbnail options, description and each Short. Uploads happen only after the creator approves
   ([how-to-upload-drafts](how-to-upload-drafts.md)).

`dd.py status <ep>` shows each gate as **open**, **approved** or **stale**, plus the next step. The approval stores the SHA-256
of the file it covers, so it turns stale when the file changes. For the film gates that includes every picture, clip and
character pack the film uses, so a picture redrawn under the same name also turns them stale. A gate is approved on the review
page (when every item of that stage is OK) or with `dd.py approve <ep> <gate> [--note=…]`.

### The outline file

`review/outline.json`. `**word**` shows in the accent colour. Every key but `angle` is optional:

```json
{"kind": "deep-dive-outline", "schemaVersion": 1,
 "angle": "超知能は2027年に来るのか。作っている会社が、なぜ**自分でブレーキ**を踏んだのか。",
 "whyNow": "2026年12月10日、アンソロピックが…次の学習を1月まで遅らせた。",
 "fresh": "日本の報道は「AGIはいつ」止まり。…",
 "chapters": [{"title": "Intro", "beat": "会社が自社AIに書いた一文", "minutes": 1}],
 "cuts": [{"what": "60 Minutes の専用パート", "why": "引用だけ各章で使う"}, "孫正義の発言"],
 "packaging": [{"title": "…を深掘り！", "thumbnail": "超知能 2027年？", "premise": "0:00 の会社発表の一文",
                "payoff": "8章：人間が決められること", "evidence": "Anthropic Alignment Risk Update (2026-12-10)"}],
 "opening": [{"who": "ヨル", "text": "「このAIが…**確実には見つけられない**」"}]}
```

Write three `packaging` entries that are really different, each factual, each with the place the opening shows the premise
and the place the film pays it off.

## The review page

`dd.py review <ep>` opens every checkpoint of the episode in one browser tab, one item per screen, with no scrolling. The
footer says what to check on each screen.

| Key | Does |
|---|---|
| **Enter** (or K) | looks good: saves OK and goes to the next item that still needs a look |
| **X** (or F) | needs change: type a note, Enter saves it (Shift+Enter for a new line, Esc to cancel). On a video the note starts with the time you are at (`at 12:34:`) |
| **G** | overall note on the whole episode, not on one item (also on each stage summary) |
| **E** | copy every note from every stage, ready to paste into the chat (also the **Copy feedback** button, top right) |
| ← / → | previous / next item |
| Space | play or pause the video (a chapter stops at its end) |
| U | first item still to look at |
| S | the stage summary: counts, every note, and the gate |
| A | approve the stage's gate (only when every item is OK) |
| 1–6 | Outline, Script, Pictures, Storyboard, Final, Publish |
| C | clear this item's verdict |
| ? | the key list |

Verdicts are kept in `review/decisions.json` with the SHA-256 of what was shown. If an item changes after a verdict, the page
shows it as "changed since you looked" and it needs a new look. A stage with nothing to look at yet says which command makes
it. The page runs on 127.0.0.1 only, with a random port and a session token, and serves only the files the items name.

After a review, press **E** (or **Copy feedback**) and paste into the chat. Each note comes with where it is: the stage, the
item, its line ids, the picture file or the scene and time, and the item id. `dd.py review <ep> --notes` prints the same notes
in the terminal. The agent turns them into an edits file (below) for the script, or into picture and film fixes.

A script page is cut by line count, so an edit that adds or removes lines can move a page's start and give it a new id. A note on
the old page is never dropped: it stays in the copy and in `--notes` marked "gone from the page", and shows dashed in that
stage's summary. Click it there to remove it once it is done.

## The script check

`dd.py check <ep>` runs on `script.md` before anything is voiced. It writes `review/check.json` and exits 1 on errors. It
prints the estimated length (Fish characters ÷ 5.6 a second at 1.1× × 1.044 for pauses; ep 2's estimate was 28.9 min for a
29.1 min film), each chapter's length and each marked Short. Its rules come from past reviews, and each finding says how to
fix it:

- **reading:** a spelling Fish has misread (`reports/readings.json` `risky`, with `except` words such as 種類 for 種).
- **fish-reading, letter, times-decimal, wawa, particle, spoken-date:** counters, a lone A/B, 1.1倍, わわ, は/へ left as written,
  an exact date in the voice.
- **filler:** a ハルト line that only repeats the numbers just said.
- **vague-word, vague-spoken:** card words from `reports/house-rules.json` `vagueCardWords` (in 「」 in the scene column), and
  vague phrases such as いろんなもの.
- **acronym, opening, ending, chapter-title, length, short-mark:** see the house style.

When a flagged reading is right after listening, add the phrase to `readings.json` `approved`. To make a new rule from a
review, add its word to `readings.json` or `house-rules.json` and a row to [the house style](deep-dive-house-style.md).

## Review edits as data

A round of script edits is a JSON file, not a Python script. `dd.py edit <ep> <edits.json> --dry-run` prints the diff, and
without `--dry-run` it writes the script. If any edit does not apply (text not in the cell, unknown or duplicate id), nothing
is written and the error names the edit.

```json
{"kind": "deep-dive-script-edits", "edits": [
  {"op": "sub", "id": "c101", "col": "fish", "from": "種", "to": "しゅ"},
  {"op": "set", "id": "c815", "subtitle": "…", "fish": "…"},
  {"op": "cut", "id": "c107"},
  {"op": "insert_after", "after": "c815", "rows": [{"id": "c815a", "who": "ハルト", "subtitle": "…", "fish": "…", "scene": "…"}]},
  {"op": "move_before", "ids": ["c845", "c846"], "before": "c839"}]}
```

`sub` replaces every match in the cell (`"once": true` for the first only). Columns are `who`, `subtitle`, `fish`, `scene`.
Keep each round's edits file in `review/` so the history can be read.

## Shorts, subtitles and other helpers

- **Shorts:** put `[short:name]` in the scene column of every line of a Short while writing the script; `dd.py check` errors if
  a mark skips a line and prints each Short's length. In the publish spec, a Short item can say `"mark": "name"` instead of
  `"lines": [first, last]`.
- **Subtitles:** `dd.py subs <ep> source` writes `subs/source.json` from the film's caption cues. Translate each line into
  `subs/tr/<lang>.json` (one segment per phrase cue), then `dd.py subs <ep> srt` writes `subs/out/<name>.<lang>.srt` and
  `dd.py subs <ep> check` checks each track's script and segment counts. On ep 2 it gives the same files as ep 2's own
  `make_subs.py`, byte for byte.
- **Times:** `dd.py at <ep> 12:34 …` says which scene, line and picture are on screen at a time the creator names.

## The lint

`dd.py lint <ep>` (also run by `build`) writes `review/lint.json` and exits 1 on errors. It checks for the problems that cost
ep 1 review rounds:

- **board-contrast:** board ink against the picture under it. A board's rect is in fractions of the picture and moves with it,
  so the camera does not change what is under the words. Under 3:1 is an error, under 4.5:1 a
  warning. Ep 1's old window board scored 1.3:1.
- **image-text:** text that Apple Vision can read in a generated picture. Pictures must have none.
- **fish-reading:** counters that Fish may misread (月, 章, 日 always; 人, 本, 時, 階, 歳 by the number's last digit, as in 14人, 11本,
  24時, 18歳, plus 1人, 2人, 20歳). Write them in kana, or listen once and
  add the spelling to `reports/readings.json` `"approved"`.
- **acronym:** the first use of an acronym in `reports/glossary.json` must show or say its English and Japanese names
  (OCR = Optical Character Recognition = 光学文字認識) on that line or the next two.
- **overlay-on-cast:** a card covering more than 15% of a host; a board is checked where the camera carries it at both ends.
- **still-stretch:** more than `stillSeconds` (6) with no new card, point, zoom or cut (ep 2 had 40; most were host talk).
- **caption-width:** a screenshot caption or quote line wider than its card.
- **vague-word** on the built film's cards, and every per-line rule of `dd.py check` on `audio/lines.json`.
- `--kumiki` also runs Kumiki's own `film:check`.

## The picture library

`reports/library/` keeps approved pictures for later episodes; ep 1's 50 full-frame picks seed it.

- `dd.py library find office night [--kind=plate] [--cast=none]` lists matches with their descriptions and file paths.
- `dd.py library use <ep> <library id> [<image id>]` copies one into the episode as a pick. Its `images.json` entry is
  marked `from_library`, so the generator and the storyboard skip it.
- `dd.py library add <ep> <image id>… [--tags=a,b]` (or `--all-picked`) adds an episode's picks. A picture must be
  1920×1080 with no readable text. A batch with a bad picture adds nothing, except under `--all-picked`, which skips it
  and says why.

Any planner that rewrites `images.json` must keep picks: use `deepdive.picks.carry_picks` (ep 1's `build_plan.py` does).

## Generating pictures locally

- An episode's picture planner (ep 2: `scenes/plan_images.py`) writes `scenes/images.json`. Each picture's caption comes
  from `deepdive.prompts.caption_for`. That is the same wording as ep 1, so the hosts and the style match. On
  2026-12-16 it produced the same caption as ep 1's builder for all 36 library pictures that builder still names.
- `python3 tools/deepdive/gen_images.py <scenes> run --first-seed-only` makes one draft per picture with local ComfyUI
  (Ideogram 4.6 int8, about 7–9 minutes a picture on this Mac). It runs one picture at a time and makes no network calls.
- To review drafts, use `contact <out.png>`; for each draft, `pick <id> <seed>` (upscales to 1920×1080) or
  `reject <id> <seed> <reason>`, then `run --ids <id> --attempt 1` for a re-roll. `<scenes>/comfy/in` must hold the four
  host reference images.

## Rendering and the cache

`dd.py render` cuts the film into parts of about 1800 frames at scene boundaries. It renders only the parts whose inputs
changed, with three jobs, and joins them with the audio mix. Parts and mixes are kept in `reports/.render-cache/`. Nothing
deletes them on its own: `dd.py render <ep> --cache` shows the size, and you delete old part folders by hand.

A part's key covers its scenes and their neighbours, the caption cues and speaker ranges near it, every file they name (by
SHA-256), the character packs, the Kumiki commit and its uncommitted diff, the render flags and **the part's start frame**.
The start frame is in the key because the caption icons blink at seeded times counted from the start of the film.

So fixes that do not change timing reuse every untouched part: board text, pictures, cards, colours. A change in length (a
cut, a new take) re-renders everything after it, so make timing changes in one batch, early. `--verify=N` re-renders one
frame of N reused parts and compares them. It stops if the whole frame scores under 35 dB or any 32×32 block under 20 dB:
H.264 loss alone scores about 41 dB and 28 dB, and a wrong icon scored 10 dB in its worst block.

## Publishing notes

- `python3 tools/deepdive/make_publish.py metadata <ep>/publish/<id>.publish.json` writes the descriptions, chapters and the
  publish plan; `shorts` cuts the Shorts.
- **Description:** no 「■ 字幕（AI翻訳）」 language list and no 「■ 制作について」 section (the creator removed them after ep2).
  Leave `long.outro` out of the spec, or keep it to lines other than these. The AI disclosure goes in the plan's
  `containsSyntheticMedia`, and YouTube lists the caption languages by itself. Put `long.thumbnail` and `long.captions` in
  the spec so the upload sets them.
- **Put the Google OAuth app in Production** (Google Cloud console → OAuth consent screen → Publish app). In Testing, Google
  ends the YouTube refresh token after 7 days, so every weekly episode needs a new `connect youtube`. With the app in
  Production, the sign-in screen still says the app is unverified (click Advanced → continue) until Google verifies it.
  That is fine for the channel's own account.
- Mark the AI-made-media flag (`containsSyntheticMedia: true`) for every deep dive.

## Known gaps

- The particle, filler and still-stretch rules are heuristics: read each warning, do not obey it blindly.
- Storyboard stills need a render of the parts (`dd.py storyboard`); the chapter gate is approved with `dd.py approve`.
- Ep 2's own `tools/` stay in its folder. `dd.py edit`, `subs`, `at`, `check` and the lint replace its `edit_*`, `make_subs`,
  `at_time`, `caption_width` and `still_stretches`; its animation and chart makers (`make_copy_anim`, `make_robot_anim`,
  `make_chart_ja`, `make_drawings`) are still one-offs.
- Picture review is still by eye. The library's intake catches only size and text, not wrong hands or off-model faces.
- Kumiki's `film:review` takes 45+ minutes for 480 frames, so the storyboard uses `film:render` stills instead.
- Ep 1's own scripts (`build-film-ep1.mjs`, `tools/*.py`, `scenes/build_plan.py`) stay in its folder. The copies under
  `tools/deepdive/` are the ones to use from now on.
