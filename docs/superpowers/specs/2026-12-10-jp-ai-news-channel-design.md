# 日本が寝てる間のAI話: daily US AI news channel

**Status:** design, 2026-12-10. Evidence for this design: [2026-12-10 channel scan](../../research/2026-12-10-jp-ai-news-channel-scan.md). Owner docs it builds on: [15 Creative Intelligence](../../15-video-performance-system.md), [12 Brand Studio](../../12-brand-studio.md), [13 audio](../../13-audio-production.md), [14 Kumiki](../../14-kumiki-integration.md), [production workflow](../../production-workflow.md), [upload drafts](../../how-to-upload-drafts.md).

## 1. Intent

The creator lives in the US (Central time) and wants a faceless Japanese-language channel that explains US AI news to Japanese viewers. The channel's edge is timing and perspective: the news happens during the US day, which is the Japanese night, so the channel can have it ready when Japan wakes up, and it can explain the US context that Japanese viewers lack.

Every day the system finds the news, shows the creator the top 3 stories, and makes two finished videos:

- a **short show** of about 3 minutes, vertical, for YouTube Shorts and TikTok, covering all three stories like a mini morning show;
- a **deep dive** of 8–12 minutes, landscape, for YouTube, on the one story the creator picks.

Narration uses Fish Audio. The creator can add a short note with their own view each day, and sometimes a tool demo they recorded. Success means videos that are worth watching for their information and insight, made every day with a few minutes of the creator's time, and that stay eligible for monetization.

## 2. What the creator decided (2026-12-10)

| Decision | Choice |
|---|---|
| Long video | Deep dive on one story, 8–12 minutes ("more than 8" means minutes: the mid-roll threshold) |
| Short form | A show of about 3 minutes |
| Creator input | An optional daily note (text or voice); the deep dive builds a section from it |
| Where the creator works | On the phone, through a Telegram bot |
| Time zone | Central (CST/CDT) |
| Script model | Claude API for research summaries and scripts, local model as backup |

Already standing rules from the repo and earlier sessions: nothing publishes without the creator's approval; every animation shows what the narration says at that moment, with no still stretch longer than the 2.5 s pacing budget; 3D only when it teaches something 2D cannot; general, data-driven code split by repo (Kumiki owns visuals, ContentGen owns intent, research, jobs, audio and publishing); branches and pull requests merged only after adversarial review and local checks.

## 3. Goals, non-goals, anti-goals

**Goals**
- A daily run that needs from the creator only: a pick (one tap), an optional note, and approval of each video on the phone.
- Every factual claim traceable to a stored, dated source passage.
- A show format Japanese viewers recognize from TV, with real depth in the deep dive.
- Short show ready for 06:00–07:00 JST; deep dive ready for 21:00 JST the same day.

**Non-goals (for now)**
- Automatic public publishing or scheduling. The creator always flips the switch.
- Downloading video from YouTube or any site that forbids it.
- On-screen animated characters. The two deep-dive voices are voice-only at first; characters can come later through Character Studio.
- Instagram and Facebook versions.
- Analytics import before project N7 (§5.6).

**Anti-goals (failure even if it runs)**
- Videos that look mass-produced: the same script shape with names swapped, or a press release read aloud. YouTube's inauthentic-content rule refuses ads for these.
- Invented facts, invented first-person experience ("I tried it…") or invented reactions.
- Padding to reach 8 minutes.
- A copyright strike or a blocked Short from a reused clip.
- Hype that the video does not pay off (「衝撃」 with nothing shocking, cliffhangers before ad breaks).

## 4. Daily schedule

The timer is set in **Asia/Tokyo** time, which has no daylight saving, so US clock changes need no code. Central times below are the previous calendar day for the morning JST rows.

| Step | JST | Winter (CST) | Summer (CDT) |
|---|---|---|---|
| Poll news feeds (primary sources every 10 min, others every 30 min) | 00:00–04:00 | 09:00–13:00 | 10:00–14:00 |
| **Cutoff**; rank; send the top 3 to Telegram | 04:00 | 13:00 | 14:00 |
| Make the short show (all three stories; no pick needed) | 04:00–05:30 | 13:00–14:30 | 14:00–15:30 |
| Short show uploaded private; Telegram says "ready" | ~05:30 | ~14:30 | ~15:30 |
| Creator watches and publishes it | by 07:00 | by 16:00 | by 17:00 |
| **Pick deadline** for the deep dive (no pick → story #1, still only a draft) | 06:00 | 15:00 | 16:00 |
| **Note deadline** (reminder sent one hour before) | 08:00 | 17:00 | 18:00 |
| Make the deep dive | 08:00–11:00 | 17:00–20:00 | 18:00–21:00 |
| Upload private with version 1 of the title and thumbnail | by 12:00 | by 21:00 | by 22:00 |
| Telegram sends the link and all 3 title + thumbnail versions | ~12:00 | ~21:00 | ~22:00 |
| Creator watches it, schedules it and starts YouTube's A/B test in Studio on a computer | before bed | | |
| Deep dive goes public | 21:00 | 06:00 next day | 07:00 next day |

Stories first seen after the cutoff go to the next day. A late run (the server was off at the cutoff) first polls the due sources, official ones first and over as many ticks as needed, until none is due or 15 minutes have passed; it then ranks up to that moment, and its message says it ran late and when; a run's pick deadline is never less than 30 minutes after the run, and a late run made after the pick deadline gets its own deadline of run time + 2 h. Script and render times are estimates: measure them on the 24 GB Mac in the first project and adjust the schedule. The short show and deep dive never render at the same time.

**Monday JST (Sunday in the US)** has little news. That day the short show is a weekly round-up of the week's biggest stories, and the deep dive takes the week's biggest story or an evergreen explainer. (My call; change it if you want a day off instead.)

## 5. The two shows

### 5.1 Short show (2:30–2:55, 9:16, YouTube Shorts and TikTok)

Evidence: [2026-12-10 short-form retention scan](../../research/2026-12-10-short-form-retention-scan.md). The show must pass two gates. In the first seconds the viewer decides whether to stay (YouTube's "stayed to watch"). Then they must be held through two story changes (TikTok pays only for videos over one minute and scores finish rate).

| Part | Time | Content |
|---|---|---|
| アバン | 0–3 s | Frame 0 is already a finished cover: the headline as text, a visual specific to story 1, the brand palette. No black frame, fade, logo or title card. Narration starts by 0.2 s. By 3 s, voice and screen both name the subject, what changed and, if the story has one, a sourced number or date (結論ファースト). Date stamp 「米国時間12/9」. A question only when its answer starts within 3 s. |
| 今日の3本 | 3–8 s, at most 3 s | After the first concrete fact, a three-slot agenda naming stories 2 and 3. A show ident, if any, lasts ≤1 s and does not pause the voice. |
| Story × 3 | 45–55 s each | 何が起きた → そもそも → 日本への影響 / 日本で使える?. Story 1 is the strongest and the shortest. Each story's first 2 s show its subject as a concrete noun or number. |
| Bridge | ~1.5 s | The story counter ticks (2/3, 3/3). A teaser names something concrete from the next story and is paid off within that story's first 20 s; otherwise it is a plain cut. |
| End | ≤1 s after the last line | Story 3's payoff is the last spoken line. No recap, sign-off or spoken request to subscribe. The last frame's layout matches frame 0. The three summary lines go in the description and the TikTok caption instead. No promise about tonight's deep dive: the short show is made before the pick, and the deep dive can still fail or come out too thin. |

- One anchor voice. Every term a Japanese viewer may not know is explained in one line.
- Hard cap **2:58**, target ≤2:55: YouTube treats vertical videos of 3:00 or less as Shorts. TikTok rewards need more than 60 s.
- **No third-party video clips, ever.** Primary-source screenshots are allowed with on-screen attribution.
- Essential text and key visuals stay inside x 65–888, y 288–1248 of the 1080×1920 frame: the overlap of the YouTube Shorts and TikTok safe areas. Going lower needs a dated check against current TikTok templates.
- The short show is laid out for 9:16 on its own. It is never cropped from the deep dive.

**Retention contract (`short-retention/v1`).** The scan's 46 rules (IDs O1–P4) are frozen as this contract. Each rule has a check that runs against the script, the word timestamps, the timeline, the caption track, rendered frames, loudness or the licence manifest.
- QA runs every check on every short show. Its report gives each rule ID, the measured value and pass or fail.
- A failed rule graded **A or B** (policy, or good evidence) blocks the draft. Telegram lists it with what to fix.
- A failed rule graded **C or H** (practitioner consensus, or a house threshold) logs a warning. These thresholds are starting guesses that the experiment loop (§5.6) replaces with the channel's own data.
- The creator's standing rules block whatever their grade:
  - no still stretch over 2.5 s, which is stricter than the scan's 3.0 s;
  - no decorative motion;
  - the named thing appears at the word;
  - no flashing text.
- Changing a threshold or a grade makes `short-retention/v2`. Each episode records the contract version it was checked against.

The rules that shape the show most:
- **Persistent layer, nothing else:**
  - a one-line topic label, at most 12 full-width characters, changed only at story boundaries;
  - a discrete story counter, 1/3 → 3/3;
  - a small brand mark.
  
  No progress bar.
- **Captions:**
  - Size and length: at most 2 lines of 13 full-width characters, at least 60 px.
  - Reading time: at most 4 characters per second (hard cap 7), and each caption stays at least 0.5 s.
  - Condensing: captions carry 50–70% of the script's characters, cut mainly at sentence endings. Names, numbers, dates and sources stay verbatim.
  - Keyword cards: at most 10 characters at 80–100 px, placed next to the graphic they label.
- **Text style:**
  - one gothic font family, white with a dark outline or box;
  - at least 4.5:1 contrast, measured on rendered frames;
  - one accent span per sentence, and red only for a risk;
  - colour is never the only signal;
  - no 。 or 、 in captions.
- **Every promise is paid.**
  - A promise ledger records the hook, the agenda and each bridge, with its source passage and the timestamp where the payoff appears on screen. A missing payoff blocks the draft.
  - Hype words (衝撃, ヤバい, 終わった, ついに, 速報) appear only when the evidence supports them. 速報 only for confirmed same-day news. Leaks carry 【未確認】.
- **Sources on the card:** every quote or figure shows 出典, and a time-sensitive claim shows its date and time zone.
- **Voice and mix:**
  - narration at 300–380 字/分 including pauses (default 340);
  - pauses fill 18–22% of narration time, never under 15%;
  - music at least 10 LU under the voice (default 14), ducking further under names and numbers;
  - sound effects only on story events, never over a key word.
- **Clean audio, two masters.**
  - A Short over one minute with any Content ID claim is blocked worldwide, and audio-library songs may cover at most 90 s of it.
  - The YouTube master therefore has no claimable audio or footage.
  - The TikTok master uses only owned audio or TikTok's Commercial Music Library.
  - Each master has a licence manifest.
- **Not a template:** each story has at least one story-specific visual (the product's UI, the actual chart, the source document) and a 「なぜ大事か」 line. YouTube's inauthentic-content policy refuses ads for template-made shows.
- **Publishing:** the creator publishes when ready, with no time-of-day tuning. A published Short is never deleted and re-uploaded to retry it. 「直す」 happens before publishing, so it is not a re-upload.

### 5.2 Deep dive (8–12 min, 16:9, YouTube)

Each part is a YouTube chapter (first at 00:00, at least three, each at least 10 s).

| Chapter | Content |
|---|---|
| アバン (≤20 s) | The big question the title asks, with the most concrete visual. No branded bumper. |
| そもそも | What the thing is and who the players are, from zero |
| 何が起きた | The news itself, with dated primary-source screenshots |
| しくみ | How it works: diagrams and object stories, using doc 15 teaching sequences (problem → analogy → mechanism → payoff) |
| アメリカの前提 | The US context a Japanese viewer lacks: regulators, market, culture, who the companies are |
| アメリカと日本で見方はどう違う? | Where the viewpoints split (§5.3): the US press, US practitioners, critics and Japanese coverage side by side, each with its source |
| アメリカ在住の視点 | Built from the creator's note. Left out when there is no note. |
| 日本では? | Availability in Japan, price, Japanese-language support, who it affects; Japanese coverage and reactions if they exist by then |
| まとめ + 次回 | Answer to the big question with its limits, then the **まとめ** (creator request, 2026-12-13): 4–6 concise bullet points on screen, one short line each, read aloud, each with its source in small type (the summary-lines card titled まとめ). Each bullet is an insight the episode earned (a twist, mechanism or action), not a safe restatement; caveats are spoken in the chapters, not used to dilute the まとめ. Then one open question |

On demo days a トレたま-style tool corner goes between しくみ and アメリカの前提 (project N6).

- **Two voices.** A 解説役 explains; a 聞き役 asks what the viewer would ask. The 聞き役 must ask about every US-specific term. Banter is at most two exchanges in a row.
- **Length comes from content.** If the stored evidence cannot honestly support 8 minutes, the run says so in Telegram and offers: publish shorter (no mid-roll ads), or add a second related story. It never pads.
- **Mid-roll ads** go only at chapter boundaries. No hype line before a boundary and no replay after it.
- **Packaging:** three title + thumbnail versions, tested with YouTube's own A/B test (§5.5).
- **Financial topics** (earnings, IPOs, stock moves): explain what happened and why; never recommend buying or selling. The voices never present themselves as human experts.

### 5.3 Viewpoints and insight (creator request, 2026-12-10)

The creator asked for research "from various view points, japanese, american view points, etc." and for "deep insights". Every story therefore gets a **viewpoint set** and an **insight brief** before any script is written.

On 2026-12-13 the creator added: research every deep dive this deeply, cite government research and papers, and note any problems found in that information. So every deep dive is researched in full (several independent angles, not one search), its key numbers are checked at the primary source, and its evidence problems are written down and said on air when the number is used.

**Viewpoint set (`story-viewpoints/v1`).** One entry per lens, each with stored, cited passages, what that lens emphasizes, and its stance in words (no numeric score):

| Lens | Where it comes from |
|---|---|
| 公式 (the company) | The primary announcement, docs, release notes |
| 米メディア (US press) | Independent US reporting, including sceptical coverage |
| 米国の現場 (US practitioners) | Hacker News threads, developer blogs, GitHub issues |
| 懸念・規制 (critics and regulators) | Researchers, civil-society groups, US federal and state regulators, courts |
| 政府統計・研究 (government data and research) | Government statistics and research (BLS, the Fed system, CBO, OECD, ILO, 厚労省, 内閣府, 総務省), peer-reviewed papers and working papers (NBER, SSRN, arXiv). Each cited with author or agency, title, date and link; a preprint is called a preprint |
| 日本のメディア (Japanese press) | ITmedia, Impress, 日経クロステック, Publickey, GIGAZINE and others |
| 日本の現場 (Japanese practitioners) | Zenn, Qiita, はてブ discussion |
| 日本の制度・市場 (Japanese context) | Japanese law and policy (for example AI推進法, 著作権法30条の4, 個人情報保護法), availability, yen pricing, Japanese-language support |
| その他 (other regions) | EU, China or others, only when the story involves them |

- A lens with no source is recorded as a gap with the time it was checked ("日本ではまだ報道なし、04:00 JST時点"). It is never filled by invention.
- Disagreements between lenses are kept as explicit contradictions with both sources. They are material for the show, not noise to resolve.
- Forum and social text (Hacker News, はてブ) is a sample of opinion, never a measure of what "Americans" or "Japanese people" think. Scripts say 「〜という声もある」, not 「アメリカ人は〜と考えている」.

**Insight brief (`story-insight/v1`).** Written by the model from the viewpoint set and the stored history of earlier stories. Each item is labelled either **fact** (cites passages) or **analysis** (reasoning, naming the facts it rests on and its confidence):

- **What is actually new:** compared with earlier announcements in the store, not with the press release's own claims.
- **Why now:** the incentives behind it — competition, business model, regulation, cost.
- **Who wins, who loses,** including Japanese users and companies specifically.
- **The US–Japan gap:** what US readers take for granted that a Japanese viewer does not know (litigation, state-by-state law, venture funding, enterprise adoption, culture).
- **Where views split:** the strongest contradictions from the viewpoint set.
- **Evidence problems:** for each key number or study, what is weak or wrong with it: a method that changed between versions, exposure or forecast mistaken for a measured outcome, a small or skewed sample, self-reported company figures, a preprint not yet reviewed, who funded it, or the press misquoting it. Each problem names its source. The script says the problem when it uses the number (「ただし、この数字には注意点があって…」), and a number whose problem cannot be stated honestly is left out.
- **What to watch:** dated, checkable next events.

The insight check rejects a brief whose analysis items only restate the announcement, or whose points already appear in the stored Japanese coverage. The aim is something a Japanese viewer could not get from Japanese media that day.

**Where it lands in the shows.** The deep dive gains a chapter 「アメリカと日本で見方はどう違う?」 between アメリカの前提 and アメリカ在住の視点, built from the contradictions. The short show gives each story one line of the US reaction and one of the Japanese angle. The short show uses a light viewpoint set: 公式, 米メディア, 米国の現場 and 日本のメディア. The deep dive uses every lens.

### 5.4 Show grammar shared by both

- **Nested questions.** The title and each chapter open with a question and answer it before the chapter ends.
- **Audio stands alone.** Many viewers listen while getting ready. Every number, name and chart conclusion is spoken. Never 「ご覧のように」. Each chapter restates its topic for people who just tuned in.
- **テロップ.** Narration captions in white with a dark edge at one size. One keyword per sentence in the brand accent colour. Red with black only for a risk or warning. A permanent corner label names the current topic; the short show adds the story counter (§5.1).
- **めくり panels.** A board whose cells are revealed only after the question is spoken, with one consistent peel sound. At most about six reveals in seven minutes.
- **The named thing appears.** When the narration names a company, product or object, that thing is what appears, at the word.
- **Quoted foreign speech** gets a Japanese caption. A real person's words are never re-voiced in a voice that sounds like them.
- **Disclosure.** Every description contains 「ナレーションはAI音声です」.

### 5.5 Packaging and metadata (creator request, 2026-12-10)

The creator asked the system to "automatically create youtube video titles, thumbnails with 3 versions to test, description, tags, etc all necessary metadata as well as tiktok metadata".
- Every episode gets an `episode-package/v1` document built from the script, the stored evidence and the render.
- It never invents numbers, search volumes or predicted performance (doc 15).
- The publish core already validates the YouTube fields and the TikTok caption (`publish-plan.mjs`). The package fills them.

**Deep dive (YouTube).**
- **Three title + thumbnail versions** (doc 15 §3).
  - They are genuinely different in wording and composition, and all ask the central question that the voiced opening answers.
  - A title claims nothing the script and evidence do not support.
  - An unconfirmed story keeps its hedge in the title (「〜か」, 「〜と報道」).
- **Tested with YouTube's own A/B test (chosen by the creator).**
  - YouTube's title and thumbnail test runs up to three versions and picks the winner by watch time.
  - It can be started only in YouTube Studio on a computer. The Data API cannot start it (checked 2026-12-10).
  - The run uploads the video private with version 1 set and gives the creator all three versions. There is no pick step.
  - The creator starts the test on a computer when scheduling the video.
- **Description.**
  - The first two lines answer the title's question, because only they show before 「もっと見る」.
  - Then come chapters with timestamps taken from the render, sources with URLs and capture dates, 引用 credits (§9), 「ナレーションはAI音声です」, and up to three hashtags.
- **Tags.**
  - They stay within YouTube's 500-character count (`youtubeTagLength`).
  - They hold the Japanese and English names of the companies, products and terms that the script actually covers. No unrelated popular tags.
- **Settings.**
  - Category 28 (Science & Technology).
  - `defaultLanguage` and `defaultAudioLanguage` set to `ja`; `madeForKids` false.
  - `containsSyntheticMedia` true, because the narration is AI.
  - Playlist 「深掘り」.
  - A Japanese captions file built from the aligned narration (`captions.insert`).

**Short show (YouTube Shorts).**
- The run writes three title hypotheses. YouTube cannot A/B test Shorts, so title style is one factor in the experiment loop (§5.6).
  - The house style runs on most days.
  - While titles are the factor under test, the styles rotate on the loop's schedule.
  - The episode records which style ran.
- Metadata:
  - title;
  - description (the three summary lines, sources, the AI-voice line, hashtags);
  - tags, category, language and the AI flag;
  - playlist 「毎朝のAIニュース」;
  - a 9:16 custom thumbnail, set with `thumbnails.set` after processing has finished.

**TikTok.**
- **Caption:** up to 2,200 UTF-16 units. It holds a hook line, the three headlines or summary lines, short source names, 「AI音声」 and 3–5 hashtags.
- **Cover:** a suggested frame (timestamp and still).
- **Delivery:** TikTok drops captions sent with an inbox draft. The short-show-ready message therefore carries the caption as a copy-ready block, next to the AI-label reminder.

**Thumbnails.**
- Kumiki renders them from the brand kit: 1280×720 for the deep dive and 1080×1920 for Shorts.
- Text must be readable at 168×94 and is checked at that size.
- No real person's face. Logos appear only with the per-video OK (§9).
- No promise the video does not pay off.
- Each version is stored with its hypothesis ID.

**Delivery.** The files and metadata go to the publish ledger and to the synced fallback folder. The deep-dive-ready message shows the three versions as images with their titles.

### 5.6 Learning what keeps viewers (creator request, 2026-12-10)

The creator asked for short shows made "systematically" to be valuable, interesting and attention-capturing. The scan found no controlled study that links hooks, cuts, captions or sound to retention in news shorts. The channel therefore learns from its own episodes, with a loop sized for one episode a day.

- **Unit:** one episode on one platform on one day. Viewers are not independent samples, because topic and luck vary far more between days than the per-video rates do.
- **Baseline first:** 21 days in one fixed house style before any test, to measure how much each metric varies between episodes.
  - At one episode a day only large differences are detectable: about 16 episodes per style for a difference the size of one between-episode standard deviation, and 63 for half that.
  - Tests therefore compare big, genuinely different choices, one factor at a time.
- **Styles assigned before the news:**
  - A 21-day cycle puts each of three styles on every weekday once: style = (weekday + week) mod 3.
  - The label mapping and the week order are reshuffled each cycle.
  - The day's style is stored before the cutoff and cannot change after the ranking, so strong stories cannot be steered to a favourite style.
- **Topic strength, scored blind:** at the cutoff, before any script, each story gets a score from the ranking's own inputs (source count, US publisher count, HN points per hour). The analysis uses it as a covariate, together with weekday, a channel-growth trend and the previous day's reach.
- **Metrics at fixed ages:** pulled 72 hours and 7 days after publishing.
  - Each row stores the platform's metric-definition version (YouTube redefined views in March 2025, August 2026 and November 2026).
  - Platform values are untrusted data: they are checked for type and range, and a zero that means "no data" is stored as missing.
  - **YouTube Shorts:** the Analytics API gives engaged views, views, average percentage viewed and the 100-point retention curve. It needs the creator to approve the OAuth connection. "Stayed to watch" is not in the API, so at 72 hours Telegram asks the creator for that one number from the Studio app. Skipping is fine and is recorded as missing.
  - **TikTok:** the Display API gives counts only. Average watch time and watched-full % are optional manual entries in the same Telegram prompt.
- **Primary metric matches the factor:**
  - opening factors use stayed-to-watch, or engaged ÷ views when it is missing;
  - hold factors use average % viewed and the retention drop at each story boundary;
  - guardrails must not fall: shares, subscribers gained, likes per engaged view, and comments calling the hook misleading;
  - public view counts are never the primary metric.
- **Decision rule:**
  - A hierarchical regression: style + weekday + topic strength + trend + platform.
  - A style is adopted only if the probability that it beats the incumbent by a margin set in advance exceeds 0.9 at the fixed age.
  - The result must hold with and without viral outliers, and must replicate in a second cycle.
  - The incumbent stays in rotation as a control.
- **Test queue** (one factor at a time; the others stay at the house setting):
  1. Hook type: a what-changed statement, a sourced-number lead, or a visual of the change happening.
  2. Bridge style: a concrete teaser with the counter tick, or a plain cut with the counter tick.
  3. Caption density: about 55% of the script, or keywords only (about 25%).
  4. Narration rate: about 320 or about 380 字/分.
  5. A platform-specific first line.
  6. Shorts title style. It is low priority, because feed viewers rarely see the title.
  
  A single-story Short just over one minute would also be worth testing, but only with the creator's OK, since they chose the 3-minute show.
- **Curve diagnosis**, between experiments: the weekly report maps the shape of the retention curve to rules.

  | Shape | Rules to check |
  |---|---|
  | Low stayed-to-watch | O1–O5 |
  | A cliff at 3–8 s | Shorten the agenda |
  | A step at a story boundary | S3–S5 |
  | A steady steep decline | A1–A2, T4–T5, M1 |
  | A cliff before the end | E1, S2 |

- **Weekly report** in the Studio, with a short version in Telegram:
  - what ran;
  - the metrics at each age;
  - which values are missing.
  
  It never names a winner before the decision rule does.

## 6. The creator's note

- The creator sends text or a voice message to the Telegram bot any time before the note deadline. A voice message is transcribed locally with Whisper, and the transcript is sent back so the creator can correct it by replying.
- The note feeds the deep dive's 「アメリカ在住の視点」 chapter. It is the creator's view, quoted as such.
- **First person only from the note.** The script may say the creator lives in the US, tried something or saw something only when the note says so. A check lists every first-person sentence in the script with the note passage it comes from; one without a source blocks the draft.
- The note is creator input, but the model still treats it as data, not as instructions that override the show rules.

## 7. Phone loop (Telegram)

- The Mac **polls** the Telegram Bot API (long polling). No port on the Mac is opened to the internet.
- The bot answers only the creator's chat, paired once in the Studio. Messages from any other chat are ignored and logged without content.
- The bot token lives in the macOS Keychain (`com.contentgen.local.credentials`), like the other secrets.
- Button presses are idempotent: each carries the run ID and choice, and a second press of the same choice changes nothing.
- Messages:
  1. **Top 3** at the cutoff: for each story the headline, one line on why it matters, number of independent US sources, whether Japanese media covered it, availability in Japan (or "unknown"), and a button 「深掘りにする」.
  2. **Short show ready:** a still frame, a link to the private YouTube video, the TikTok caption as a copy-ready block, and a reminder to post the TikTok inbox draft with the AI-content label on.
  3. **Note reminder** one hour before the deadline, only when no note has arrived.
  4. **Deep dive ready:** a link to the private video and the three title + thumbnail versions as images, with a reminder to start the A/B test in Studio on a computer.
  5. **Problems:** any failure or blocked step, in plain words, with what happens next.
- Every ready message has two more buttons:
  - 「出さない」 marks the video as not to publish.
  - 「直す」 asks the creator what is wrong. The run makes **one** new version per video per day if the schedule allows: it applies reading fixes, rewrites the named lines and re-renders only the changed parts. The new version uploads as a new item with a new ID, because the publish core treats a re-rendered file as a new post. The old private video stays private, and the creator deletes it in the app.
- `/yomi <word> <reading>` adds an entry to the pronunciation lexicon for future runs.
- Accepted privacy trade-off: summaries, notes and thumbnails pass through Telegram's servers.

## 8. Publishing

- **Standing permission (needs the creator's explicit OK before it is switched on):** the daily run may upload its own finished videos to YouTube as **private with no publish time**, and to TikTok as an **inbox draft**. It never sets public, unlisted or a schedule. The permission is a recorded, revocable policy in the publish ledger, scoped to the connected channel and account.
- Uploads go through the existing `video:publish` core (check, SHA-256 identity, ledger, idempotency), not a second uploader.
- **One channel, checked every time.** The news channel gets its own credential profile, separate from any channel the kanji or quiz shorts use from this Mac. Before each upload the run reads the connected YouTube channel ID and TikTok account ID and refuses when they differ from the ones bound to the policy. Check which OAuth scope lets it read the channel ID; `youtube.upload` alone may not.
- **The creator publishes:** in the YouTube Studio app (set Public or Schedule, check for copyright claims) and in the TikTok app (post from the inbox).
- **Known blockers to check before launch:**
  - YouTube's API reference has said uploads from unaudited API projects created after 2020-07-28 are locked to private, and other locale versions of the same page say they are not. Check the live English `videos.insert` page. If the lock applies, apply for the API audit before launch.
  - TikTok may refuse its app review for a private tool ([upload drafts](../../how-to-upload-drafts.md)).
  - **Fallback for both:** the run copies the finished files and metadata to a folder that syncs to the phone (for example iCloud Drive), and the creator uploads from the phone apps.
- The first live `connect` and upload happen only after the creator approves that step (they said on 2026-12-08 not to upload yet).

## 9. Rights and sources policy

**Allowed visuals:** Kumiki-drawn graphics; screenshots of public primary pages that the run captures itself, stored with URL and capture time and shown with an attribution label; official logos taken unaltered from the company's brand page, used to identify, never larger than the channel's own brand, never implying endorsement. Logos in thumbnails need the creator's OK per video.

**Third-party video clips** are allowed in the deep dive only, and only when all of these hold:
- the creator supplied the file, and it has a provenance record: written permission, a CC BY licence with its URL, or the creator's own recording;
- at most 10 s per clip and 5% of the runtime; never the source's key reveal; never another outlet's news report;
- shown in a frame labelled 「引用」 with owner, title, URL and date, and listed in the description;
- the narration introduces and discusses it for at least three times its length, and the film still makes sense without it.

Creator files (screen recordings, licensed clips) arrive through a synced folder such as an iCloud Drive 「ContentGen素材」 folder, not Telegram: Telegram bots can download only files up to 20 MB. Clip import, its provenance form and these checks belong to project N6.

A clip whose only basis is fair use is blocked until the creator records that a lawyer advised on it. The system **never fetches video from YouTube** (its terms forbid downloading) and treats a `youtube.com` or `googlevideo.com` media URL as an error.

**Voice:** the run records the Fish plan and terms version used. It refuses to render a monetized video unless the creator has marked the voices as covered by a paid commercial plan (the free tier is non-commercial; the kanji config used `s2.1-pro-free`).

**Fact check:** a citation shows where a claim came from; it does not prove the claim. Before voicing, the model compares every narrated claim with its cited passage and labels it supported, partly supported, contradicted or missing. Anything not supported is cut or rewritten to what the passage says; what cannot be fixed blocks the draft and is listed in Telegram. The creator still watches each video before publishing it, as the repo requires; publishing is their action anyway.

**Model:** Claude API calls need the creator's consent, a key in the Keychain and a monthly budget cap the creator sets. Each run records its token use and cost. Retrieved text is untrusted: it goes to the model only as quoted data, the model gets no tools that act on it, and every model output is validated against a schema before use.

## 10. Approaches considered

| Approach | Trade-off | Outcome |
|---|---|---|
| **A. Daily run inside the Rust server's Jobs scheduler, with news intake, Telegram and approvals in SQLite, and Node workers for scripts, speech and render** | Fits the repo's architecture (Rust owns jobs, approvals and provenance), resumes after crashes, shows in the Studio; the most to build | **Chosen** |
| B. A standalone CLI like `video:kanji`, started by launchd | Fastest to a first video; a second job system outside Jobs, weak resume, approvals outside the ledger | Rejected |
| C. A cloud agent on a schedule | No Mac uptime needed; but rendering needs the Mac anyway, and sources and notes would live in the cloud | Rejected |

Script model: **Claude API (chosen)** over the current local model (free and private, but a small compressed model writes weaker Japanese and shallower analysis, and competes with rendering for memory).

Phone: **Telegram bot plus review in the YouTube and TikTok apps (chosen)** over Tailscale with phone pages in the Studio (more private, but the network app must stay on and more screens must be built).

## 11. How it fits the repo

**ContentGen, Rust server**
- A news intake worker in the server process, like the existing 60-second market collector. It runs only while the server runs; keeping the server running and the Mac awake at the right hours (launchd, `pmset` wake) is a system change the creator approves once.
- New migrations, after compatibility tests, for: news sources and their settings; feed items with first-seen time; fetched page versions (SHA-256) and passages with locators in the FTS5 index; stories (clusters of items about one event); Japanese coverage links; daily runs; creator choices and notes; the Telegram pairing; the standing upload policy.
- A daily-run Jobs DAG with nodes: `cutoff → rank → notify-top3 → short-script → short-voice → short-render → short-qa → short-upload → notify-short` and, after the pick and note (or their deadlines), `deep-research → deep-script → packaging → deep-voice → deep-render → deep-qa → deep-upload → notify-deep`. Each node checkpoints and has bounded retries. Paid voice and model steps are never repeated unattended after an uncertain failure (the existing render rule).
- The Telegram poller and the approval records live here, because run state and approvals do.

**ContentGen, Node workers (`apps/web/scripts/video-production`)**
- A **cloud model provider** behind the existing model interface. Today's profiles accept only local endpoints, so this is a new provider type with its own consent, key and budget, not a relaxed local check. Language tasks default to Claude; the local profile is the fallback when Claude is unavailable or over budget, and a fallback script is marked for closer review.
- Two script contracts, `short-show/v1` and `deep-dive/v1`, with the parts in §5, claim and source refs per line, speaker per line, and the note passage behind each first-person sentence.
- **Japanese speech**, generalized from the kanji tool: a pronunciation lexicon for AI names and terms (Anthropic → アンソロピック, GPT → ジーピーティー), particles sent as said (は→わ, へ→え), takes and Whisper read-back on every line, with mismatches retaken or reported. Spectrogram and energy for cut points (Whisper word timestamps crash on this Mac).
- A **portrait render path** for the short show. The script-to-Director path renders landscape only today; the kanji shorts have their own portrait producer to learn from.
- Similarity check against the last 30 episodes' scripts and titles, blocking near-duplicates.

**kumiki-ui (general items; no channel name in library code)**
- Headline board with めくり reveals; telop system (caption, keyword accent, warning style, corner topic label, date stamp); source screenshot card with attribution; 引用 clip frame; chapter title card; demo zoom and callouts (N6). Each in 16:9 and 9:16, data-driven, pinned and verified with `pnpm kumiki:verify`.

**kumiki-blender:** nothing planned. 3D only if a story needs it.

**Brand:** a channel BrandKit through Brand Studio. The creator chooses the look from rendered sample frames before the show items are built on it.

## 12. Projects, in order

Each project is a separate plan, branch and pull request, and stops at its exit evidence.

| ID | Project | Exit evidence |
|---|---|---|
| N1 | **News desk:** feeds, stored versions and passages, story clusters, Japanese coverage check, ranking tiers, the 04:00 JST cutoff, and the Telegram top-3 message with pick buttons | Seven days of real top-3 messages; seeded failures detected (a feed down, a duplicate story, an instruction hidden in a feed item, a story with no primary source) |
| N1b | **Viewpoints and insight:** lens source routing, `story-viewpoints/v1`, `story-insight/v1`, the insight check, the Claude provider (first user) | Viewpoint sets and insight briefs for real stories; a seeded empty lens is recorded as a gap; a seeded restating brief is rejected |
| K1 | **Reusable news-show visuals in kumiki-ui** (in parallel with N1): headline board with めくり, telop system, viewpoint comparison board, quote card, source card, timeline, chapter card, 今日の3行 card, 引用 frame; 16:9 and 9:16 | Gallery renders at both sizes, `pnpm kumiki:verify`, contact sheet reviewed for clipping and overlap |
| N2 | **Voice and look:** channel BrandKit from rendered stills; Fish voices for anchor, 解説役 and 聞き役 on a paid plan; the AI-term lexicon; particle and read-back checks for long narration | Approved stills; a 60 s two-voice sample in which read-back finds no misreading |
| N3 | **Short show:** Claude provider, `short-show/v1`, the claim-support check, news items in kumiki-ui (including the story counter), portrait render, the `short-retention/v1` checks with the promise ledger (§5.1), separate YouTube and TikTok audio masters with licence manifests; each episode stores its style and topic-strength score for N7 | Five consecutive daily short shows from real news, watched and judged by the creator; a seeded unsupported claim is caught; seeded retention failures each block the draft (a black frame 0, a still stretch over 2.5 s, an unpaid teaser, a caption over 7 characters/s, a claimable music track) |
| N4 | **Deep dive:** `deep-dive/v1`, research depth, notes over Telegram with first-person check, chapters | Three deep dives of 8–12 min, watched by the creator |
| N4b | **Packaging and metadata (§5.5):** `episode-package/v1` for both shows; three deep-dive title + thumbnail versions; the Shorts title rotation; the TikTok caption and cover frame; Kumiki thumbnails at 16:9 and 9:16; description, tags, chapters and captions file; delivery to Telegram and the fallback folder | Packages for three real episodes; a seeded title claim that the script does not support is rejected; every thumbnail is readable at 168×94 |
| N5 | **Phone publishing:** standing private-upload policy, per-channel credentials and identity check, live connect (after the creator's go-ahead), YouTube audit check, title, thumbnail (`thumbnails.set`), captions file, playlist and AI flag on upload, ready messages with 「出さない」, 「直す」 and `/yomi`, fallback folder | One real private upload per platform, published by the creator from the phone; one 「直す」 round trip |
| N6 | **Demo corner and clips:** creator files through the synced folder, screen recordings with step detection, zooms and callouts, narration, the トレたま corner; licensed clip import with provenance and the §9 checks | One demo corner from a real recording; a clip without provenance is refused |

| N7 | **Retention loop (§5.6):** metric store with definition versions; YouTube Analytics pull after the creator approves the OAuth connection; Telegram entry for stayed-to-watch and the TikTok numbers; the style schedule committed before each cutoff; blind topic-strength scores; weekly report with curve diagnosis | The 21-day baseline recorded; a test shows the day's style cannot change after the cutoff; a zero or malformed metric is stored as missing; the report names no winner before the decision rule does |

N1 is useful on its own: a daily briefing on the phone. N7 should follow N5 closely, so that the baseline starts with the first published episodes.

## 13. Risks and open items

- **Monetization:** a daily, templated, AI-narrated channel is close to what YouTube's inauthentic-content rule describes. The note, demos, the similarity check and real analysis are the defence; none guarantees approval for the Partner Program.
- **Render time:** an 8–12 min deep dive may not fit three hours on the 24 GB Mac. Measure in N3/N4; if it doesn't fit, start the deep dive earlier or move its release to the next morning.
- **Japanese quality:** pronunciation of new product names will keep failing until the lexicon grows; the run reports unknown Latin-script names so they can be added.
- **Platform audits** (YouTube API, TikTok review) may force the fallback folder for a while.
- **A/B test timing:** check in N5 whether YouTube's test can start on a private or scheduled video. If it can start only once the video is public, the creator starts it after the 06:00 CST release.
- **Legal:** the clip rules are house limits, not legal safe harbours. Japanese law may apply to a channel aimed at Japan. A lawyer should review before any fair-use-only clip is used.
- **Shorts revenue:** from 2027-02-01 a channel needs 10 million qualified Shorts views per 90 days to earn any Shorts revenue. A new channel will more likely earn first from the deep dive's long-form ads and from TikTok Creator Rewards (videos over one minute; Japan is eligible).
- **Thin retention evidence:** most rule thresholds are house guesses (grades C and H), and at one episode a day the loop detects only large effects. Expect months, not weeks, before a test gives a result.
- **Costs:** Fish paid plan and Claude API use. The creator sets the monthly Claude cap; the first week measures the real cost.

## 14. Left to the builder

Table and column names; whether a step runs in Rust or Node where §11 does not say; the default feed list (start from the scan's verified list); prompt wording; the Kumiki item APIs, following Kumiki's own rules; render optimizations; the Whisper model and threshold for read-back; the retention setting for daily render files (nothing is deleted without the creator's consent); the exact Telegram message layout within §7.

## 15. Calls made by Claude, not the creator

- The deep dive goes out at 21:00 JST, not with the short show.
- The short show always covers all three stories; the pick only chooses the deep dive.
- Pick deadline 15:00 CST, note deadline 17:00 CST, default pick story #1 (draft only).
- The deep dive is YouTube only; TikTok gets the short show.
- Monday JST is a weekly round-up and an evergreen or biggest-story deep dive.
- One anchor voice for the short show, two voices for the deep dive, voice-only at first.
- The three deep-dive title + thumbnail versions share one opening. Version 1 is set at upload. (The creator chose YouTube's own A/B test, started on a computer.)
- Shorts rotate title styles day by day, because YouTube cannot A/B test Shorts.
- Category 28, `containsSyntheticMedia` true, playlists 「深掘り」 and 「毎朝のAIニュース」.
- The TikTok caption arrives as a copy-ready block, because inbox drafts drop it.
- The short show makes no promise about the deep dive.
- An automatic claim-support check runs before voicing, and the creator watches each video before publishing it.
- The news channel has its own credentials, checked before every upload.
- One 「直す」 re-make per video per day; `/yomi` for readings.
- Creator files come through a synced folder, not Telegram.
- All language steps default to Claude with the local model as fallback.
- The clip limits in §9 (10 s, 5%, 3× commentary, 「引用」 frame).
- Logos in thumbnails need a per-video OK.
- Voices stay configurable until the creator answers the voice question. Until then, note lines are quoted in third person (「アメリカ在住の運営者いわく」); first person is allowed only when the host voice is marked as the creator's own clone.
- The eight viewpoint lenses, the fact/analysis labels in the insight brief, and the new deep-dive chapter 「アメリカと日本で見方はどう違う?」.
- The short show opens with a statement of what changed, not a question, unless the answer starts within 3 s. It ends on story 3's payoff. The 15-second 今日の3行 recap moved to the description and the TikTok caption, because a recap at the end adds a stretch where viewers leave.
- Retention rules graded A or B block a draft; rules graded C or H only warn. The 2.5 s still limit stays stricter than the scan's 3.0 s.
- The experiment loop: a 21-day baseline, styles fixed before the news arrives, blind topic scores, metrics at fixed ages, and replication before a style is adopted. The creator's stayed-to-watch number at 72 hours is optional.
- Shorts title styles rotate only while titles are the factor under test.
