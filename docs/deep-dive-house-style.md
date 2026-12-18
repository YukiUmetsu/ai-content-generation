# Deep-dive house style (日本が寝てる間のAI話)

Every rule here was asked for by the creator in a review of ep 1 or ep 2. Read this page before the outline and again before
the script. **Auto** means `dd.py check` (script) or `dd.py lint` (film) flags it. The rest the agent checks by eye before
asking for a review.

## Topic and research

| Rule | Source | Auto |
|---|---|---|
| Research from several angles: government data and papers, cited, with any problems in a source said out loud | ep 1 plan | – |
| Pick an angle Japan has not covered yet; say "then what" (what happens after, what to do about it, including a playbook for job loss) | ep 1 plan | – |
| Show the topic plainly. It is content, not a staged plot. | ep 1 draft 1 | – |
| Use real, dated AI news and show the AI being used: a demo clip, an app, a source page | ep 1 A2 | – |
| A dull scene gets a visual (a drawn gag, an app clip, the source page or figure). Never drop the information. | ep 1 A3 | – |
| Use the people the audience knows: US insiders, named companies and people, not "an expert" | ep 1 A2 | – |

## Opening, chapters, ending

| Rule | Source | Auto |
|---|---|---|
| Chapter 0 is called **Intro** | ep 1 plan | opening |
| Hook at 0:00: the strongest dated source on screen, then the question. No greeting and no show name first. | ep 2 review 1 | opening |
| Title opens a loop that only the end of the film closes | ep 1 plan | – |
| Chapter cards say what the chapter is about, the same words as the plan | ep 2 review 3 | chapter-title |
| On a numbered run (four futures, five threats) keep a small corner agenda showing where we are | ep 2 review 3 | – |
| End with a voiced まとめ of 4–6 earned points | ep 1 A2 | ending |
| Target length about 26 min; cut before voicing, not after | ep 1, ep 2 | length |

## Words on screen

| Rule | Source | Auto |
|---|---|---|
| Card words name the thing: 開発のスピード制限, not スピード; 富の分け方, not 持ち分; 国どうしの約束; 選挙を守る. Say what 物 are. | ep 2 reviews 1, 3 | vague-word, vague-spoken |
| Acronyms appear in English and Japanese on first use (RSI = Recursive Self-Improvement = 再帰的自己改善) | ep 1 draft 1 | acronym |
| Big quote cards are Japanese only. A screenshot gets a small source line, and its caption stays one short line. | ep 2 review 2 | caption-width |
| A card holds one or two easy words (ep 2's six-cards scene); boards are big, flat and pointed | ep 2 review 1, ep 1 A2 | – |
| Captions are outlined with an accent colour, broken at phrase boundaries and timed to the phrase | ep 1 draft 1, ep 2 | – |
| No write-on text animation. No caption icon while a host is drawn big. | ep 1 draft 1, A3 | – |
| No generated text inside pictures | ep 1 | image-text |
| Board ink must read against the picture under it | ep 1 | board-contrast |

## Pictures and motion

| Rule | Source | Auto |
|---|---|---|
| Something new on screen every few seconds (a card, a zoom onto what is named, a point, a cut) | channel rule | still-stretch |
| The picture shows the action the line says, with no odd anatomy or physics ("weird pictures"); show the figure the line talks about | ep 2 review 1 | – |
| Graphs carry no picture behind them; arrows point the way the story goes; clocks read right | film review 2 | – |
| Hosts keep their face shape across drawings; ヨル and ハルト packs only | character review | – |
| Cards never cover a host | ep 1 | overlay-on-cast |
| Manga-scene style (フェルミ漫画大学-like), not slides | ep 1 draft 1 | – |

## Voice (Fish)

| Rule | Source | Auto |
|---|---|---|
| Voice at 1.1× (up to 1.3× for fast stretches); write 1.1倍 in kana in the Fish text | ep 2 review 2 | times-decimal |
| Readings: 種 = しゅ, 側 = がわ, 生物学, 3月 not さんつき, 未来A → 未来エー; listen for flat or question-like intonation | ep 1, ep 2 review 1 | reading, fish-reading, letter |
| Write the particles は / へ as わ / え in the Fish text | jplaunch | particle |
| Two わ must not touch (Fish swallows one) | ep 2 | wawa |
| Do not say exact dates; say the month or 先週 and let the tag on screen carry the date | ep 2 review 2 | spoken-date |
| A reaction line needs its own point; ハルト does not just repeat the numbers | ep 2 review 2 | filler |
| Pauses between thoughts; mouths use four levels | ep 1 A3 | – |

## Publishing

| Rule | Source | Auto |
|---|---|---|
| Thumbnail: a plain topic label (「2026年AIの進歩を深掘り！」), ヨル close-up on the right, text on the left | thumbnail review | – |
| Three packaging ideas (title + thumbnail + where the premise is shown and paid off), each factual | AGENTS.md | – |
| Description: no 「■ 字幕（AI翻訳）」 list and no 「■ 制作について」 section | after ep 2 | – |
| Subtitles in 12 languages (by the foreign population in Japan), machine-translated | ep 2 | `dd.py subs check` |
| Shorts are cut from marked runs of lines; each stands alone in its first two seconds | ep 2 | short-mark |
| Upload private; nothing goes public without the creator's say | always | – |

To add a rule: put the spelling in `reports/readings.json` (`risky`, with any `except` words), or a word in
`reports/house-rules.json` (`vagueCardWords`, `vagueSpoken`, `greetings`, `targetMinutes`). Then add a row here with its
source.
