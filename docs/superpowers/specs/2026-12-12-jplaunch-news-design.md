# Jplaunch news: a weekly Japan news show in easy Japanese

**Status:** design, 2026-12-12. Source evidence: [2026-12-12 source survey](../../research/2026-12-12-jplaunch-news-sources.md). It builds on the AI news channel design ([2026-12-10 jp-ai-news design](2026-12-10-jp-ai-news-channel-design.md), on branch `YukiUmetsu/jp-ai-news`, PR #163) and these owner docs: [15 Creative Intelligence](../../15-video-performance-system.md), [12 Brand Studio](../../12-brand-studio.md), [13 audio](../../13-audio-production.md), [14 Kumiki](../../14-kumiki-integration.md), [08 assurance](../../08-assurance.md), [upload drafts](../../how-to-upload-drafts.md).

## 1. Intent

Jplaunch is the creator's Japanese-learning YouTube channel (about 111k followers; N5–N3 vocabulary lessons). The creator wants a news show about Japan for people who are interested in Japan and learn Japanese. It covers:
- travel and sightseeing (openings, closures, events);
- new systems and rules for visitors (visas, JESTA, tax-free shopping, departure tax, Visit Japan Web);
- seasonal news (cherry blossoms, autumn leaves, festivals, illuminations);
- new anime (series, seasons, films, events);
- transport and culture news that affects visitors.

The news is **study material at the same time**. It is narrated in easy Japanese, with furigana on every kanji, an English line under each sentence, and vocabulary and grammar cards that explain the words and patterns used.

The show builds a community. Within the first minute, every video puts the viewer in a situation from the news and asks what they would do: A, B or C, answered in the comments. Once a week the long video shows how last week's comments answered and features one comment.

The creator also asked for less text reading: the videos should be something to watch, with pictures carrying the story, not a screen of text read aloud.

The creator wants the whole chain automatic: gather the news, summarize it, write the scripts, make a long video and shorts, write the metadata, and save drafts through ContentGen's publish tool. The creator's part is a few taps on the phone and a final watch before publishing. They asked that the code be general and reuse what exists: the AI news show's news desk and pipeline, kumiki-ui, and the cards from the daily-conversation listening series.

## 2. What the creator decided (2026-12-12)

| Decision | Choice |
|---|---|
| Cadence | One long video a week plus 3–5 shorts during the week |
| Language | Narration in Japanese; the show is study material |
| Level | Easy Japanese, about N4–N3, in the manner of NHK やさしいことばニュース: short sentences, furigana on every kanji, an English line under each sentence, cards for the harder words |
| Voice | Fish Audio `s3-pro-free` |
| Cards | The vocab and grammar cards of daily-conversation (`~/Movies/jpLaunch/Listening/daily-conversation`, `templates/card.html` and `templates/overlay.html`), copied into kumiki-ui as general components |
| Subtitles | The long video gets caption tracks in 12 languages besides Japanese: en, es, pt-BR, fr, de, it, ru, id, vi, ko, zh-Hans, zh-Hant |
| Sources | "Find more sources": the 2026-12-12 survey (§6) |
| Build approach | Everything in ContentGen, shared with the AI show (§13) |
| Engagement | Within the first minute, a situation from the week's news: 「あなたならどうする？」 with choices A, B and C, and a call to answer in the comments (§5.1) |
| Visuals | Not so much text reading: pictures carry each sentence (§5.5) |

Standing rules from the repo and earlier sessions also apply:
- Nothing uploads live without the creator's approval. `video:publish` has never run live.
- Free feeds only, and no X scraping.
- Fish particles are sent as said (は→わ, へ→え).
- Every animation shows what the narration says at that moment. No still stretch longer than 2.5 s, no decorative motion.
- General, data-driven code, split by repository: Kumiki owns visuals; ContentGen owns intent, research, jobs, audio and publishing. No consumer names in kumiki-ui.
- Branches and pull requests are merged only after adversarial review and local checks.

## 3. Goals, non-goals, anti-goals

**Goals**
- A weekly run that needs only this from the creator:
  - keep or drop the week's stories (taps);
  - pick the comment to feature (one tap);
  - answer the few reading questions the checks cannot settle;
  - watch each video before publishing it.
- Japanese that an N4–N3 learner can follow, with readings that are right. A wrong reading in study material teaches a mistake.
- Every factual sentence traceable to a stored, dated source passage.
- Cards that teach the words and patterns the news actually uses, levelled against Jplaunch's own word lists.
- Caption tracks in 12 languages for the long video, made automatically.
- One news desk and one video pipeline shared with the AI show, configured per show.

**Non-goals (for now)**
- Automatic public publishing or scheduling. The creator always publishes.
- Daily cadence.
- A presenter or talking characters on screen. Drawn travellers appear only in situation scenes (§5.1, §8).
- Caption tracks for shorts.
- Localized titles and descriptions in the 12 languages. The captions are translated, the metadata is not.
- Reading TikTok comments. TikTok's API gives the comments only through programmes this tool does not qualify for. The creator can paste a TikTok comment in by hand.
- Instagram and Facebook versions.

**Anti-goals (failure even if it runs)**
- A wrong furigana reading, a wrong particle sound or a wrong grammar explanation that reaches a published video.
- Japanese that is too hard for N4–N3 learners, or English that says more than the Japanese.
- Invented facts, or anything about a rule change for visitors stated without an official or issuer source.
- Copied news text. Scripts are new writing from several sources, never a reworded single article.
- AI-drawn pictures presented as real places, or copyrighted anime art without a licence.
- A featured comment that exposes a viewer's personal information, mocks them, or was chosen without the creator.
- Videos that look mass-produced: the same script shape with names swapped. YouTube refuses ads for inauthentic content.

## 4. The weekly schedule

The desk keeps its clock in **Asia/Tokyo** time, as the AI desk does. Messages show the creator's Central time too. The times are my call; the creator can move them in the show's settings.

| Step | JST | Winter (CST) |
|---|---|---|
| Poll feeds all week (official sources every 2 h, others every 3–6 h) | Sat 00:00 → Fri 21:00 | |
| **Cutoff**: rank the week's stories; read last week's comments; send the weekly message | Fri 21:00 | Fri 06:00 |
| **Pick deadline**: keep/drop stories, mark the shorts, pick the comment | Sat 09:00 | Fri 18:00 |
| Scripts, reading checks; questions the checks cannot settle go to Telegram | Sat 09:00–10:00 | Fri 18:00–19:00 |
| **Reading deadline**: unanswered questions leave that line flagged, and the video stays a draft for review | Sat 12:00 | Fri 21:00 |
| Voice and render (long video, then shorts), overnight on the Mac | Sat 12:00–20:00 | Fri 21:00 → Sat 05:00 |
| Drafts uploaded private; Telegram sends links and the copy-ready texts | ~Sat 21:00 | ~Sat 06:00 |
| Creator watches, publishes the long video and schedules the shorts in the apps | weekend | |

- **No pick by the deadline:** the long video keeps the top 5 stories, and the shorts are made from the top 3. With no comment picked, the comment segment is left out; one is never chosen automatically.
- **Renders share the Mac with the AI show.** Its daily renders run 04:00–05:30 and 08:00–11:00 JST. One render queue serializes all heavy work, so the two shows never render at the same time. Render times are estimates: measure them in milestone J4 and move the schedule if needed.
- **Shorts are made in the same weekly batch.** Travel and anime news is not hour-sensitive. The creator spreads the shorts over the next week when publishing them. A separate mid-week pick for fresher shorts is possible later, as a setting.

## 5. The shows

### 5.1 Long video (about 10–14 min, 16:9, YouTube)

| Part | Time | Content |
|---|---|---|
| Opening | 0–15 s | Frame 0 is already the first story's picture with the week's headline. A one-line hook in easy Japanese with English. No title card or logo bumper. |
| あなたならどうする？ | 15–50 s, finished before 1:00 | The week's situation (§5.1.1): a drawn scene of a traveller in the situation, then the choices A, B and C as three picture panels, each read aloud. Then 「A、B、C、あなたならどれ？コメントで教えてね。日本語でもOK！」 and 「ヒントは今日のニュースの中にあります」. |
| 今週のニュース | ~5 s | The week's topics as picture chips: 「今週のニュースは5つです」 |
| Story × 4–6 | ~2 min each | **ニュース**: the story told in easy Japanese (5–8 sentences) over its pictures. **ことば**: 2–3 Word cards. **ぶんぽう**: one Grammar card. **もう一度**: the story's key sentences again at natural speed with the English line hidden, as a listening check. The situation's story also has the **hint** callback (§5.1.1). |
| 先週のみんなの答え | ~40–60 s | Last week's situation on screen again; how the comments answered, as an A/B/C bar chart (§9); then the comment the creator picked, read aloud and shown with furigana. If the creator approved it, a more natural way to say it follows, labelled 「こう言うともっと自然」. |
| Ending | ~15 s | The situation's panels come back: 「あなたならどれ？コメントで教えてね。来週、みんなの答えを紹介します。」, then a subscribe line. |

- Each story is a YouTube chapter. Chapter names are bilingual (`東京駅に新しい改札 / New gates at Tokyo Station`).
- **Length comes from content.** Four stories make about 9 minutes, six about 13. The run never pads.
- **Picture.** Every sentence shows what it says, at the word (§5.5, §8). The bottom band carries the Japanese with furigana and the English line. The current story's title chip stays in the top-left corner. Cards appear top-right, or top-left when the subject sits on the right.

#### 5.1.1 The situation (`situation/v1`)

The script writer makes one situation per week from one of the kept stories. It is written in easy Japanese with English, like every line.
- **The situation** puts a visitor in a concrete moment the news changes: 「あなたは東京駅にいます。新しい改札の前で、切符がありません。」 It must follow from a fact in the story, cited like any sentence.
- **Three choices,** each a short action of at most about 12 characters (「A：スマホでタッチ」), each with a picture panel. The choices are all plausible; none is a joke option.
- **Two kinds**, set by the writer and checked:
  - **opinion**: no right answer, such as which festival to go to or which new anime to watch first. The hint callback shows a fact relevant to each choice.
  - **knowledge**: the news decides one choice, such as which payment the new gate takes. The callback says which choice works and why, citing the story's source.
- **The promise is paid.** 「ヒントは今日のニュースの中にあります」 is a promise. The situation's story must carry a callback 「さっきの質問、覚えていますか？」 that shows the panels again with the hint. A promise ledger links the line to the callback's timestamp; a missing callback blocks the draft.
- **The ending repeats the question.** The comment call is at the end too, for viewers who joined late.
- **Shorts** get their own situation from their story (§5.2).
- **Not a template.** The situation, the choices and the pictures are specific to the story. A check rejects a situation whose choices could fit any story, for example "go / don't go / maybe".

### 5.2 Shorts (45–60 s, 9:16, YouTube Shorts and TikTok)

One story each. The shape is the approved AI-show short (2026-12-11), made for learners:

| Part | Time | Content |
|---|---|---|
| Hook | 0–3 s | Frame 0 is the situation scene. One spoken line puts the viewer in it and names what changed: 「日本の駅で、こんな改札を見たら？」 |
| Choices | 3–10 s | A, B and C as picture panels, read quickly |
| Story | ~20–30 s | 3–4 easy sentences with furigana and English, over the story's pictures; the hint is shown where the story gives it |
| Card | ~6–10 s | One Word card, with a picture where the word can be drawn |
| Question | ~5 s | The panels again: 「あなたならどれ？コメントで教えてね」, plus a follow line (TikTok: 「フォローしてね」) |

- Laid out for 9:16 on its own, never cropped from the long video.
- Essential text stays inside the overlap of the YouTube Shorts and TikTok safe areas (the AI show's K1 rule).
- No caption tracks.

### 5.3 Easy Japanese and English (`study-news-script/v1`)

The script writer produces one typed document per video. Every spoken sentence carries:
- `ja`: the display text with ruby markup for every kanji (`[東京]{とうきょう}`);
- `say`: the text sent to Fish, where it differs (particles as said, a kanji spelling that keeps a long vowel, a lexicon reading);
- `en`: the English line;
- `sources`: the passage IDs it rests on;
- `cards`: the words and grammar points it introduces.

**House rules for the Japanese.** These are starting values that the creator can change. Each is checked by code, not trusted from the model:
- です/ます style, at most about 40 characters per sentence, one idea per sentence.
- Words are levelled with Jplaunch's word lists (§7.1). A content word above N3 that is not a proper noun must be on a card in that story, or replaced. Proper nouns (places, companies, titles) are allowed and marked as names.
- Grammar points only from the show's grammar list (§7.2). At most one N3 pattern per sentence.
- Numbers, dates and prices are written in the form a learner reads (`12月20日`, `3,000円`) and spoken in full.
- Narration speed starts at Fish speed 0.9. It is measured in 字/分 and set after the creator listens in J4.

**English line.** It says what the Japanese says, no more. A check compares each pair and flags English that adds a fact.

### 5.4 Cards

They are copied from daily-conversation and rebuilt as Kumiki items (§11):
- **Word card:** a label pill (`Word`, yellow), the term with furigana, the dictionary form when it differs, the English meaning, the sentence from the news with the word marked, and the JLPT level. **When the word can be drawn** (改札, 新幹線, 桜, 切符), the card leads with a picture of it, as daily-conversation's picture bubble (`templates/bubble.html`) does. The picture comes from the same sources as the story's pictures (§8).
- **Grammar card:** the same frame with a blue `Grammar` label, the pattern (`〜ことになりました`), its meaning, and the sentence from the news. One addition, my call: a **form** line (`V-dictionary + ことになる`), because a learner needs it to reuse the pattern.
- **Phrase card:** the green `Phrase` label, for set expressions. Used rarely.

On the voice track, each card has its term said, then its example sentence. The card stays up while both are spoken. The word is marked in the example as it is said. Cards sit over the story's picture, never on a blank screen.

### 5.5 Pictures first, less text (creator request, 2026-12-12)

The creator does not want the show to be text reading. The show is still study material, so the Japanese and English lines stay. Everything else gives way to pictures. These rules are checked on rendered frames:
- **The picture fills the frame.** Text lives only in:
  - the bottom band (at most 2 Japanese rows and 1 English row);
  - the story's title chip;
  - one card at a time.

  There is no text-only screen and no paragraph on screen.
- **Text share:** the rendered text boxes cover at most 30% of the frame (a house threshold, measured per frame; cards included).
- **One picture event per sentence.** The thing a sentence names appears or changes at the word: a pin drops on the map, the gate opens, the price changes. A sentence with no picture event fails the check.
- **The English is a help, not the line.** It is under half the size of the Japanese and paler, as in Kumiki's subtitle. It is hidden in the もう一度 replay.
- **Fewer, better cards.** 2–3 Word cards and one Grammar card per story, down from 3–4. Picture cards come first.
- **Numbers are drawn,** not written in sentences: a price tag, a calendar page, a counter.

## 6. Sources

The defaults start from the verified feeds in the [source survey](../../research/2026-12-12-jplaunch-news-sources.md). Each default is re-fetched in J1 before it is added.

| Category | Sources (verified 2026-12-12) |
|---|---|
| Official | JNTO (ja, en), デジタル庁 (Visit Japan Web), e-Gov パブコメ (early signal for rule changes, keyword-filtered), 首相官邸, 国土交通省, 東京都, 京都市, 大阪市 |
| Transport | JR西日本, 東京メトロ, 西武鉄道 (official); Traicy |
| Travel and inbound trade press | トラベル Watch, トラベルボイス, やまとごころ, 訪日ラボ, 観光経済新聞, nippon.com |
| Anime | アニメ！アニメ！, Anime News Network, Crunchyroll News, Anime Corner |
| Issuer press releases | PR TIMES (all-releases and per-company feeds, headline-only leads, see below), @Press, 共同通信PRワイヤー |
| English context | The Japan Times, SoraNews24, Tokyo Weekender, Time Out Tokyo, Tokyo Cheapo, Unseen Japan |
| Safety (off by default) | 気象庁 XML warning and earthquake feeds, for travel-affecting events only |

**Rules from the survey:**
- **Excluded:** Yahoo!ニュース, NHK and 時事 RSS. Their terms forbid programs built on the feeds.
- **Headline only (lead):** ITmedia, マイナビ, PR TIMES (all-releases feed), and publishers whose robots.txt blocks AI crawlers (MANTANWEB, among others). These sources can point at a story, but their article text is never captured or sent to the model. A lead becomes a story only when a capturable source (the issuer, an official page or another publisher) backs it. This uses the AI desk's existing `standalone: false`.
- **Page watch (new source kind):** 観光庁, 出入国在留管理庁, 外務省 visa news and 国税庁 have no feeds. The desk reads their news-list pages, where robots.txt allows it, every 6 hours, and turns new links into items. Seasonal forecast pages (tenki.jp sakura and autumn leaves) are candidates for the same treatment, after a robots and terms check in J1.
- **Rule changes need an official source.** A story about a rule for visitors (category `travel_rules`) ranks only when an official page or the issuer backs it. Trade press alone marks it 【未確認】.
- **Anime news needs an issuer or official source, or two independent anime publishers** (for example Anime News Network and アニメ！アニメ！). A fan rumour is never a story.
- **PR TIMES per-company feeds are headline-only too** (my call, the cautious reading of its terms). A release points the desk at the issuer's own page, which is captured where its robots.txt allows.
- **A source shared by two shows is polled once.** Its items reach each show's ranking independently, so one story can appear in both shows' runs.
- Before a source becomes a default, check the terms the survey left unread: Japan Times, Anime News Network, Crunchyroll, SoraNews24, and the government standard terms for each ministry and city.

### 6.1 Ranking (deterministic in J1, my call)

No model is involved, so J1 does not wait for the Claude router.
- **Category** comes from the source's per-show role, refined by keyword rules in the show config. For example, 免税, JESTA, ビザ and 入国 mean `travel_rules`; 桜, 紅葉 and 開花 mean `seasonal`.
- **Tier:**
  - **A:** an official or issuer source plus at least one independent publisher;
  - **B:** an official or issuer source alone;
  - **C:** at least two independent publishers.
- **Order:** within a tier, by the number of independent publishers, then by recency.
- **Spread:**
  - the weekly top 7 has at most 3 stories from one category;
  - if any `travel_rules` or sightseeing story is eligible, at least one is in the top 5.
- The "why it matters to visitors" line is written later, by the script step (J3). It does not affect the order.

## 7. Language data and checks

### 7.1 Word levels

- **Levels** come from Jplaunch's own lists in jplaunch-lab (`data/levels/n5..n2/words.json`: N5 800, N4 700, N3 1,835 and N2 1,509 words). They are copied into ContentGen as a versioned data file with its source commit. The lists are marked `rights_status: "unverified"`: they are the channel's own lesson lists, used here only to level words, never republished. The creator confirms this use.
- A Word card for a word in the N5 or N4 list links to that Jplaunch lesson in the description.
- **Words outside the lists** are levelled with the Jplaunch tool's `jlpt` data next. Only after that does a word count as "unlisted".
- **Katakana loanwords from English** (アニメ, イベント, ルール, シリーズ) count as N4.
- **Proper nouns** are exempt.
- **Hard words** (above N3 or unlisted) are handled in this order:
  1. The story's 2–3 Word cards go to its key topic words first (免税, 新幹線, 運休).
  2. Every other hard word is replaced with an easier one.
  3. A key word that cannot be replaced and has no card left flags the story for the creator. The story is not dropped.

### 7.2 Grammar list

None exists in the creator's repositories. Milestone J3 makes one: a data file of N5–N3 grammar points, each with a pattern, meaning, form, level and an original example.
- It is drafted with the model and **reviewed by the creator** on a review page in batches, starting with about 120 common points.
- Cards may use only points marked reviewed. A sentence that needs an unreviewed point is rewritten, or the point is queued for review.

### 7.3 Readings

Automatic furigana is often wrong. The anime vocab videos needed hand fixes for 人 (にん/ひと), 今日 (こんにち/きょう) and 本 (ほん/ぼん). Each reading goes through three checks:

1. The script writer gives the reading in the ruby markup.
2. The **Jplaunch linguistics tool** (`$JPLAUNCH_CLI`: `furigana-audit` and `tokenize`) predicts the reading in context. The **reading lexicon** overrides both, for place names, titles and earlier answers. It starts from daily-conversation's `data/readings.yaml` and grows with every answer.
3. When the writer and the tool disagree and the lexicon has no entry, the line goes to Telegram as a question with both readings, for example 「上野 → うえの? (tool: かみの)」. The creator taps one or types `/yomi 上野 うえの`, and the answer joins the lexicon.

The Jplaunch tool is an **optional adapter** behind a versioned interface, called with safe arguments. If it is missing or fails, readings are "not checked" and the video is flagged for review. It is never passed as checked.

### 7.4 Voice checks

After each line is voiced:
- the Jplaunch tool's `speech-audit` checks the particles, long vowels, っ and ん, and dropped or repeated words;
- a local Whisper read-back compares the transcript with `say`.

A failed line is retaken up to 3 times. Still failing, it goes to Telegram with the clip. Particles are always sent as said, and long vowels in kana are spelled in kanji where that keeps the vowel (both from the anime vocab videos).

### 7.5 Facts and originality

- **Claim support:** each Japanese sentence is compared with its cited passages. Sentences that aren't supported are cut or rewritten. This is the AI show's check, shared.
- **Originality:** the Jplaunch tool's `originality` command (or an n-gram overlap check) compares every sentence with the stored source passages. A sentence that copies a source is rewritten.

## 8. Pictures

Every sentence shows what it says, at the word. Allowed pictures, in order of preference:
1. **Kumiki drawings:**
   - **situation scenes** from Kumiki's storybook: drawn places (station, airport, shop, ryokan, festival, taxi) with a cast of travellers and staff. They are generic and drawn, never presented as a real place, and serve the situation (§5.1.1) and "what it means for you" moments. New places the news needs (a tax-free counter, an anime shop, a ticket gate close-up) are added to Kumiki as general places;
   - a Japan map with the place pinned;
   - object illustrations (train, passport, tax-free receipt, cherry tree);
   - calendars, prices and numbers in motion;
   - before → after diagrams for rule changes.
2. **Wikimedia Commons photos** of real places, through the existing Commons asset path, with licence and credit stored.
3. **Official press images** only when the issuer's terms allow reuse, credited.
4. **Screenshots of official pages** (a rule announcement, a timetable), captured by the run, with URL, capture time and an attribution label. Never a screenshot whose main content is anime key art.

Not allowed:
- AI-generated pictures of real places or people;
- anime key art, frames or trailers without a licence the creator supplies;
- any video downloaded from YouTube.

Anime stories therefore show the title as text, the studio, dates, broadcast slots, and a drawn TV, calendar or a storybook scene of a fan watching. They are less visual than travel stories (§16). They are kept to at most two a week unless the creator keeps more.

## 9. Comments

- **Every video asks.** The week's situation (§5.1.1) is asked within the first minute and again at the end. The description opens with it and its three choices. Telegram sends it as a copy-ready text, so the creator can post and pin it as a comment: the API cannot pin comments.
- **Reading comments.** At the cutoff the desk reads the comments on last week's long video and shorts through the YouTube Data API (`commentThreads.list`). This needs the `youtube.force-ssl` scope, which the caption upload needs too (§10). It is a new external call, made only after the creator reconnects YouTube and approves it.
- **Candidates.** The desk drops comments that:
  - have a link, an email address or a phone number;
  - come from the channel itself;
  - fail a moderation check.

  From the rest, the model picks 3–5 that answer the question, preferring answers that explain their choice in Japanese, at any level. It sees comments only as quoted data and never takes instructions from them.
- **How the comments answered.** Each commenter's choice (A, B or C) is read from their latest top-level comment, by a pattern match first and the model when the comment says it in words. The counts are shown next week as a bar chart labelled 「コメント N件の答え」, never as a poll or as what viewers think in general. With fewer than 10 answers, the chart is left out and only the featured comment is shown.
- **The creator picks** in the weekly Telegram message: one candidate, or none.
  - Buttons let them hide the commenter's name (shown as 「視聴者さん」) and approve or reject the suggested natural rewrite.
  - The handle is shown as YouTube shows it, only when the creator leaves the name on.
  - The comment's text is never changed on screen. A rewrite is shown separately and labelled.

## 10. Metadata and subtitles (`episode-package/v1`, shared with the AI show)

**Long video (YouTube)**
- **Three title and thumbnail versions,** genuinely different, following doc 15's three hypotheses. All are factual and paid off in the video. The creator runs YouTube's A/B test in Studio, as for the AI show.
- **Description:**
  - the first two lines say what the week's news is;
  - chapters with timestamps from the render;
  - **this week's words and grammar** with readings and meanings, linking each word to its Jplaunch lesson where one exists;
  - sources with URLs and capture dates;
  - this week's question;
  - 「ナレーションはAI音声です / Narration is AI voice」;
  - a note that the subtitles are machine-translated;
  - up to 3 hashtags.
- **Tags:** within YouTube's 500-character count, using the existing `youtubeTagLength` check.
- **Settings:** `defaultLanguage` and `defaultAudioLanguage` `ja`, `madeForKids` false, `containsSyntheticMedia` true. Category 27 (Education) and the playlist 「Jplaunch News」 are my calls.
- **Caption tracks:**
  - **Japanese:** plain text without furigana, from `ja`.
  - **English:** from `en`.
  - **11 more languages** (es, pt-BR, fr, de, it, ru, id, vi, ko, zh-Hans, zh-Hant), translated from the Japanese with the English as a reference, one cue per sentence on the render's timing.
  - Validation is carried over from daily-conversation: no markup, the right script for the language, every line present, and a warning for text over 3× the English length.
  - Uploaded with `captions.insert`, which needs the `youtube.force-ssl` scope.
- **Caption position.** The video's own Japanese and English band sits at the bottom, and YouTube shows caption tracks there too, on top of it. daily-conversation's spike S4 is testing whether a caption file can ask YouTube to show its text at the top. Use its result. Until it is known, upload plain files and accept the overlap.

**Shorts:** a title, a description (story summary, words, question, AI-voice line, hashtags), tags, a 9:16 thumbnail, the TikTok caption (≤ 2,200 UTF-16 units, as a copy-ready block, since TikTok drops captions sent with inbox drafts) and a suggested cover frame.

**Delivery** goes through `video:publish`:
- YouTube private with no publish time;
- TikTok inbox draft;
- the creator schedules the shorts in the apps.

The publish core needs these additions, shared with the AI show's N5:
- `captions.insert`;
- `thumbnails.set`;
- adding the video to a playlist;
- the scope upgrade;
- a channel identity check before each upload (each show is bound to its own channel).

## 11. kumiki-ui items (general; no channel names)

Copied from daily-conversation's templates and rebuilt as Kumiki items: data-driven, with one absolute-frame clock, in 16:9 and 9:16, following kumiki-ui's `AGENTS.md`. They build on Kumiki's existing `Furigana` (readings, a marker under the word being said, words kept whole on a break).

| Item | From | What it is |
|---|---|---|
| `study-card` | `card.html` + the `.card` styles | Word, Grammar and Phrase cards: label pill, term with furigana, dictionary form, meaning, form line (grammar), example with the target marked, level badge. Corner placement, avoiding a protected subject box. |
| `study-subtitle-band` | `band.html` + the `.band` styles | The bottom gradient band: Japanese with furigana (marker on the spoken word), the English line, an optional speaker chip, at most 2 Japanese rows, and the English can be hidden (for the もう一度 replay). Refuses text that wraps beyond 2 rows instead of clipping it. |
| `scene-title-chip` | `title.html` + the `.title` styles | Icon + Japanese title with furigana + English, top-left. Used as the current story's label. |
| `viewer-comment-card` | new, in the same visual language | Name (or a hidden-name label), comment text with furigana, an optional "more natural" line with its label |
| `choice-panels` | new, in the same visual language | The A/B/C situation: three picture panels with letter badges and short labels (furigana + English), revealed one by one with the voice. Can mark one panel as the answer (knowledge kind) and come back later with a hint line. 16:9 in a row, 9:16 stacked. |
| picture variant of `study-card` | `bubble.html` + the `.bubble` styles | The Word card led by a picture of the word |

The A/B/C tally uses Kumiki's existing chart items, not a new one.

- **Motion.** Each card enters fast (≤ 12 frames at 30 fps), then holds while it is read. During the hold, the marker moves with the voice across the term and then the example, so the hold is never still.
- **Reduced motion** gives a ≤ 6-frame fade and a still hold.
- **Look.** daily-conversation's tokens are kept as the defaults: Noto Sans JP (OFL), the dark translucent panel, label colours `#E9B949` / `#82B4E6` / `#8FD19E`. The fonts and colours are CSS variables, set by the consumer.
- **Brand.** A Jplaunch BrandKit in Brand Studio holds the show's palette, fonts and logo mark. The creator approves rendered sample frames before J4.

## 12. How it fits the repo

**News desk (Rust, from PR #163), generalized to several shows**
- A **show** becomes a configured record:
  - id, name and cadence (`daily` or `weekly`);
  - cutoff and deadline times;
  - message language;
  - its sources with a per-show role;
  - its ranking rules;
  - its signal providers (Hacker News for the AI show, none here).
- **Migrations,** after compatibility tests, add shows and change these tables:
  - sources gain a per-show join with role, `standalone` and `unconfirmed`;
  - `news_sources.lens` moves to that join, and its SQL `CHECK` becomes validation against the show's declared roles;
  - runs are keyed by `(show_id, run_date)` instead of the unique `jst_date`;
  - weekly selections (keep/drop, shorts, comment) get their own table;
  - comment candidates get a table.

  Existing AI-show rows migrate to the show `jp-ai-news` with their roles unchanged. A regression test proves the AI show's daily run is unchanged.
- **Page watch:** a new source kind that diffs a listing page's links, respecting robots.txt and the desk's safe HTTP client.
- **Telegram:** one bot and one chat. Each message names its show, and buttons carry the run ID, as today.
- **Jobs DAG** for a weekly run: `cutoff → rank → comments → notify-week → (pick or deadline) → scripts → reading-check → notify-readings → (answers or deadline) → long-voice → long-render → long-qa → shorts (voice, render, qa each) → translate → package → upload → notify-ready`. Each node checkpoints with bounded retries. Paid steps are never repeated unattended after an uncertain failure.

**Node workers (`apps/web/scripts/video-production`), shared with the AI show**
- **Model router with the Claude provider** (AI show N1b: consent, Keychain key, monthly cap, spend ledger). Scripts, translations, comment picks and grammar drafts all use it. **No local-model fallback for this show's scripts and translations** (my call): weak Japanese in study material is worse than a late video. When Claude is unavailable, the run waits and tells the creator.
- **Speech:** generalized from the kanji tool and PR #164 (`s3-pro-free`): lexicon, particles as said, takes, read-back.
- **Producers:** a news producer for 16:9 and 9:16, following `kanji-short-producer.mjs` (Kumiki stage render → segments → mux, music bed under the voice, `longestStill`, LUFS, hash-verified release folder).
- **The language-check adapter** for `$JPLAUNCH_CLI`.

**Data in ContentGen:** the word-level file, the grammar list, the reading lexicon, the show config (`data/news-desk/shows/jplaunch-news.json`) and its question bank.

**kumiki-blender:** nothing.

## 13. Approaches considered

| Approach | Trade-off | Outcome |
|---|---|---|
| **1. Everything in ContentGen, shared with the AI show.** Generalize the desk to several shows; build script, voice, render and packaging once; copy the daily-conversation cards into kumiki-ui; call the Jplaunch tool as a checker | Most to build before the first video. One system, with Jobs, the publish ledger and the Studio. The AI show gets the same parts. | **Chosen** (by Claude; the creator asked to generalize and reuse, and did not object) |
| 2. Desk in ContentGen, videos made by daily-conversation's `dc` tool with a new news format | Fastest first video. But two systems; the AI show can't share the video part; `dc` renders still images with overlays, which breaks the continuous-motion rule; its scenes are AI-drawn, which is wrong for news about real places | Rejected |
| 3. A standalone script, like the anime vocab videos | A third copy of the same pipeline | Rejected |

## 14. Milestones

Each milestone is its own plan, branch and pull request, and stops at its exit evidence. Prerequisites: PR #163 (news desk) merged, and PR #164 (`s3-pro-free`) merged. Where a shared part is also an AI-show milestone (N1b, N2, N4b, N5), whichever show reaches it first builds it in the shared form. The plan for the second show reuses it.

| ID | Milestone | Exit evidence |
|---|---|---|
| J1 | **Shared multi-show desk and Jplaunch sources:** show records and migrations, per-show roles and ranking, weekly runs, page watch, the Jplaunch source defaults (each re-fetched), the weekly Telegram message with keep/drop/short buttons | One real weekly run with the top stories on Telegram. The AI show's daily run is unchanged (regression tests). Seeded failures are caught: a page-watch change, a lead with no capturable backer, a `travel_rules` story with only trade press, a source shared by both shows (polled once, ranked by each), the category spread rule. |
| J2 | **Study kit in kumiki-ui:** `study-card` (with its picture variant), `study-subtitle-band`, `scene-title-chip`, `viewer-comment-card`, `choice-panels` at 16:9 and 9:16 | Gallery renders at both sizes, side by side with the daily-conversation originals; `pnpm kumiki:verify` (in kumiki-ui); contact sheet reviewed for clipping and overlap; the creator approves the look |
| J3 | **Easy-Japanese scripts:** `study-news-script/v1`, the Claude router (or N1b's), the house-rule checks, word levels, the grammar list with its review page, readings with the Jplaunch adapter and the lexicon, claim support, originality, the reading questions on Telegram | Scripts for one real week pass, with a situation for the long video and each short. Seeded failures are caught: a wrong reading, an N1 word without a card, an unreviewed grammar point, an unsupported claim, a copied sentence, English that adds a fact, the Jplaunch tool missing, a situation not tied to a story fact, generic choices, a hint promise with no callback. |
| J4 | **Voice and video:** Fish `s3-pro-free` narration with speech-audit and read-back, story pictures, the long and short producers, the situation scenes, the QA gates (frame 0, the situation finished before 1:00, longest still ≤ 2.5 s, one picture event per sentence, text share ≤ 30%, safe areas, furigana size at output, contrast, cards at the word) | One long video and 3 shorts from a real week, watched and judged by the creator; render times measured |
| J5 | **Packaging and 12-language subtitles:** `episode-package/v1` for both formats, three titles and thumbnails, descriptions with the week's words, tags, TikTok caption, translations with validation, the caption files | Packages for one real week. Seeded failures are caught: a missing translated line, a translation in the wrong script, a title claim the script does not support. Thumbnails readable at 168×94. |
| J6 | **Comments and drafts:** scope upgrade, comment reading and candidates, the pick buttons, the comment segment; publish additions (captions, thumbnail, playlist, identity check) | After the creator's go-ahead: one real private upload of the long video with all caption tracks, and one TikTok inbox draft; one comment featured from a real candidate, with the A/B/C chart from real comments (or left out with fewer than 10) |

J1 is useful on its own: a weekly digest of Japan news on the phone.

## 15. Left to the builder

- Table and column names.
- Prompt wording.
- Kumiki item APIs, following Kumiki's rules.
- The exact Telegram layout.
- Polling intervals within §4.
- Which Whisper model does the read-back.
- How the grammar review page looks.
- Render optimizations.
- How page watch stores listing snapshots.
- Retention of weekly render files (nothing is deleted without the creator's consent).

## 16. Risks and open items

- **Fish `s3-pro-free` is a free model.** Fish's free tier may not allow commercial use, and Jplaunch is a monetized channel. The creator chose it. Each render records the model and the terms version. This does not block uploads; checking the terms is the creator's decision.
- **PR #163 is open, and other sessions are working on the AI show.** J1 changes the desk's schema. Start J1 after #163 merges. J1 goes before the AI show's N1b (my call, open to the creator): N1b has not started, so its plan is rewritten once on the shared desk, and no data moves twice. N1b's plan also claims migration 0023, which #163 has since used; it is renumbered when rewritten.
- **Visitor-rule news depends on page watch.** If the authorities' pages block or change layout, that news comes only from trade press and stays 【未確認】 until an official source appears.
- **Anime stories have weak pictures** without licensed art. The creator may supply licensed images per story.
- **Caption overlap** on the long video until spike S4 is answered.
- **The YouTube API audit:** unaudited API projects may be locked to private uploads (AI spec §8). Drafts are private anyway; check it before relying on scheduled publishing.
- **Costs:** Claude for scripts, translations (12 languages × about 100 lines a week) and comment picks. The creator sets the monthly cap; the first weeks measure it.
- **The Jplaunch word lists are marked `unverified`** for rights and order. The creator confirms the internal levelling use.
- **Grammar review takes the creator's time** at the start (about 120 points).

## 17. Calls made by Claude, not the creator

- Approach 1, after the creator gave no answer to the approach question and had asked to generalize and reuse.
- J1 before the AI show's N1b (asked; no answer yet).
- Deterministic ranking with categories from sources and keywords, tiers, and the category spread (§6.1).
- How hard words are handled: Jplaunch lists, then the Jplaunch tool's `jlpt` data, loanwords as N4, cards for key words first (§7.1).
- Anime stories may stand on two independent anime publishers. PR TIMES per-company feeds are headline-only.
- The weekly times in §4: cutoff Friday 21:00 JST, pick deadline Saturday 09:00 JST, reading deadline Saturday 12:00 JST.
- Shorts made in the same weekly batch, from the top kept stories.
- Defaults with no pick: top 5 for the long video, top 3 for shorts. No automatic comment.
- The story shape (ニュース → ことば → ぶんぽう → もう一度) and 2–3 Word cards plus one Grammar card per story.
- The situation's form: one per week from a kept story, opinion or knowledge kind, the hint promise with a callback in its story, asked again at the end; shorts open with their own situation.
- The comment tally: one answer per commenter, a bar chart labelled as comment counts, left out below 10 answers.
- The picture-first rules in §5.5, including the 30% text share threshold and one picture event per sentence.
- Drawn situation scenes from Kumiki's storybook places and cast; anime stories at most two a week by default.
- The house rules for easy Japanese (§5.3) and Fish speed 0.9 as a start.
- The form line on the Grammar card.
- A ContentGen grammar list, reviewed by the creator, as the only source for Grammar cards.
- No local-model fallback for scripts and translations.
- The source rules: three providers excluded, headline-only leads, page watch, official backing for rule changes.
- The comment rules: candidates by the model, the creator picks, the name can be hidden, the rewrite is labelled and needs approval. No TikTok comment reading.
- Category 27 (Education), the playlist 「Jplaunch News」, the 12 caption languages from Japanese with English as a reference.
- Messages to the creator in Japanese, as for the AI show.
