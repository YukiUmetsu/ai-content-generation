# Run the news desk

The news desk reads AI news feeds through the Japanese night, ranks the day's stories at **04:00 JST** and sends you the top 3 on Telegram. You press a button to pick the story for the deep dive. If you do not pick by **06:00 JST**, the desk picks #1.

It runs inside the ContentGen server (`cargo run -p contentgen-server`). It does nothing while the server is stopped.

The desk can run two shows: this daily AI show (`jp-ai-news`) and the weekly **Jplaunch News** (`jplaunch-news`), which ranks the week's Japan travel, rules, seasonal, transport and anime news on Friday night. Both share one bot and one chat. Every message names its show. See [The weekly show](#the-weekly-show-jplaunch-news).

## What it does each minute

1. Polls up to 8 due feeds, official feeds first. Between 00:00 and 04:00 JST, official feeds are polled every 10 minutes and the others every 30. Outside that window they are polled every 1 to 2 hours. A feed that fails is retried at its normal interval once, then waits twice as long after each further failure. If 3 feeds in a row cannot be reached (the network is down), the rest wait for the next minute's tick. An entry published more than 48 hours before the desk first sees it (a new feed's old entries) is stored but never ranked.
2. Saves up to 10 article pages, with 2 seconds between pages from one site, and only where the site's `robots.txt` allows it. If `robots.txt` answers with a server error, no page from that site is saved, and `robots.txt` is asked again after 15 minutes. Each page gets 3 tries. A try is used only when `robots.txt` was asked for that page, so other pages from the site keep waiting with their tries unused.
3. At 04:00 JST it ranks the stories once:
   - **A:** an official source and either 2 US outlets or 10 Hacker News points an hour.
   - **B:** an official source.
   - **C:** press only.
4. Picks #1 at 06:00 JST if you have not picked. You always get at least 30 minutes: a run made at 05:50 JST has until 06:20. A run made at 06:00 JST or later (a late start) gives you 2 hours from the run instead. The message shows the run's deadline.
5. Sends queued Telegram messages.

If the server starts more than 15 minutes after the cutoff but within 8 hours, the run is late. It first polls every due feed, 8 a minute and official feeds first, until none is due or 15 minutes have passed. A network outage only pauses that minute's polls. It then ranks everything seen up to that moment, and the message gives the time it ran (「サーバー停止のため 14:10 CST に遅れて集計」). `pnpm news status` shows `draining` while it waits. If it starts more than 8 hours after the cutoff (after 12:00 JST), the day is recorded as missed. You get a message saying so.

## It is off until you turn it on

With no config file, or with every show's `"enabled": false`, the desk makes **no** network request. It does not poll feeds, pages, Hacker News or Telegram, even when a bot token is saved.

Turning a show on (`"enabled": true`) is your approval for these external calls:

| Where | Why |
|---|---|
| The feeds in [`jp-ai-news.json`](../crates/server/src/news/shows/jp-ai-news.json) (AI show) or [`jplaunch-news.json`](../crates/server/src/news/shows/jplaunch-news.json) (weekly show), plus any you add | Read headlines and links |
| The watched news-list pages in `jplaunch-news.json`, and each site's `robots.txt` | Read the links a page lists (weekly show) |
| Article pages from those feeds, and each site's `robots.txt` | Keep the source text and its links |
| `hn.algolia.com` | Hacker News points for each candidate at the AI show's cutoff. The weekly show never asks. |
| `api.telegram.org` | Send the messages and read your button presses |

The server only fetches public addresses, and its API answers only on `127.0.0.1`.

## 1. Write the config file

The file is `news-desk/config.json` next to the database. With the default database `data/contentgen.db`, that is `data/news-desk/config.json`. You can set another path with `CONTENTGEN_NEWS_CONFIG`.

```json
{
  "schema": "news-desk-config/v1",
  "enabled": true,
  "showName": "AI news",
  "creatorTimeZone": "America/Chicago",
  "cutoffJst": "04:00",
  "pickDeadlineJst": "06:00",
  "topN": 3,
  "activeWindowJst": { "start": "00:00", "end": "04:00" },
  "sources": { "disable": [], "add": [] }
}
```

- Every field except `sources` is required. An unknown field is an error.
- `topN` is 1 to 5.
- `pickDeadlineJst` must be later than `cutoffJst`.
- `creatorTimeZone` is used only to show times. Messages show your local time and JST.
- A file that cannot be read keeps the desk off. `pnpm news status` shows the error.

### Config v2: one entry per show

`news-desk-config/v2` sets each show on its own. A `news-desk-config/v1` file like the one above still loads: it sets the AI show, and the weekly show stays off.

```json
{
  "schema": "news-desk-config/v2",
  "creatorTimeZone": "America/Chicago",
  "shows": {
    "jp-ai-news": {
      "enabled": true,
      "showName": "AI news",
      "cutoffJst": "04:00",
      "pickDeadlineJst": "06:00",
      "topN": 3,
      "activeWindowJst": { "start": "00:00", "end": "04:00" },
      "sources": { "disable": [], "add": [] }
    },
    "jplaunch-news": {
      "enabled": true,
      "cutoffWeekday": "fri",
      "cutoffJst": "21:00",
      "pickDeadlineJst": "09:00",
      "topN": 7
    }
  }
}
```

- `creatorTimeZone` is shared by the shows. Inside a show every field is optional; a missing one takes the show file's default, and a missing show is off.
- The show ids are `jp-ai-news` and `jplaunch-news`. Any other id is an error.
- `cutoffWeekday` belongs to the weekly show only. Its `topN` is 5 to 9.
- An unknown field is an error, as in v1. A copy of this file is [`fixtures/news/config.v2.example.json`](../fixtures/news/config.v2.example.json), with both shows off.

**Sources.** `disable` lists ids from the show's file (`crates/server/src/news/shows/<show id>.json`) to stop polling them for that show. `add` lists new sources. In v2 an added source names its `role`, one of the roles the show file declares (`lens` is the v1 spelling and still reads). A source id used by both shows is one source, polled once: its URL, kind, link prefix, language, page capture and poll intervals must be the same in both, and each show keeps its own role. A source disabled for one show is still polled for the other, and only that show ranks it.

An `add` entry with the id of a default **replaces that whole source**. It does not merge with the default. Restate every field you want to keep. If you leave out `standalone` or `unconfirmed`, they fall back to `true` and `false`. For example, replacing `testingcatalog` without `"unconfirmed": true` would make its leak reports look confirmed.

```json
{
  "id": "testingcatalog",
  "name": "TestingCatalog",
  "url": "https://www.testingcatalog.com/rss/",
  "lens": "other",
  "language": "en",
  "capturePages": false,
  "pollActiveMinutes": 10,
  "pollIdleMinutes": 60,
  "standalone": true,
  "unconfirmed": true
}
```

- `standalone: false` means the feed's items support a story but never make one alone, as with version-only release feeds.
- `unconfirmed: true` means a story the feed starts is marked 【未確認】 until an official source appears.

## 2. Create a bot

1. In Telegram, open a chat with **@BotFather** and send `/newbot`.
2. Give the bot a name. Then give it a username that ends in `bot`.
3. BotFather replies with a **token** like `123456789:AA...`. Anyone who has it can control the bot, so keep it secret.

The desk accepts only a token shaped like that: digits, a colon, then at least 30 letters, digits, `_` or `-`. Settings refuses to save a token of another shape. A token of another shape in `CONTENTGEN_TELEGRAM_BOT_TOKEN` is not used: `pnpm news status` shows `bad-token` on its **Telegram polling** line, even before you pair.

## 3. Save the token

In Studio, open **Settings → API connections & secure credentials → Telegram bot**. Paste the token into **Telegram bot token** and select **Save to Keychain**.

The token is stored only in the macOS Keychain. It is never written to the database, a log line or an API response. You can use `CONTENTGEN_TELEGRAM_BOT_TOKEN` instead, but the Keychain wins when both are set.

## 4. Pair your chat

With the server running and the desk enabled, run this from `apps/web`:

```sh
pnpm news pair
```

The command prints a code. Within 10 minutes, send `/start CODE` to your bot in a private chat.

From then on, the desk:

- sends only to that chat;
- reads only that chat's button presses;
- ignores messages from any other chat and never stores them.

To move the desk to another chat, run `pnpm news pair --replace`, then send `/start CODE` from the new chat. The old chat keeps receiving messages until the new chat sends `/start`. A code that is never used changes nothing: the old chat stays paired. Buttons work only in the paired chat, so when a new chat pairs mid-week, the open weekly list is sent again to the new chat with the marks chosen so far. Press there from then on. A week that is closed or past its deadline is not sent again. If you re-pair while the desk is sending the Friday list, that week's list can still end up in the old chat only. Its presses are then refused, and the week falls to the defaults. Re-pair away from the Friday send to avoid this.

Two more commands:

- `pnpm news status` shows:
  - whether this show is on (「この番組: オン / This show: on」), and how to turn it on: `shows.<id>.enabled: true` in a v2 config (`enabled: true` in a v1 file);
  - whether the desk is on: it is on while any show is on. Only when every show is off does it say 「外部への通信はしません / no external calls」. A show that is off can share the desk with one that polls feeds and Telegram. The API field is `deskEnabled`, beside the show's own `enabled`;
  - whether Telegram is paired;
  - failing sources;
  - today's item count;
  - the last run;
  - the next cutoff;
  - any message that could not be sent;
  - the last Telegram poll: ok, or why the bot cannot be read (`no-token`, `bad-token`, `token-unreadable`, `unauthorized` for a token Telegram rejects, `conflict` when another program reads the bot, or a network error);
  - what the last minute's tick did, and any step that failed.
- `pnpm news preview` shows what a cutoff now would rank. It uses only stored data: it sends nothing and asks nothing of Hacker News.

Both take `--show <id>` for the weekly show, for example `pnpm news status --show jplaunch-news`. Without it they show the AI show, as before. An id must be lowercase letters, digits and `-` (at most 40), or the command prints its usage. Pairing has no `--show`: the bot and chat are the desk's. The same choice is `?show=<id>` on `GET /api/news/status`, `/api/news/runs/latest` and `/api/news/preview`; an unknown id gets `404 {"error": "unknown-show"}`. Each show's status counts only its own sources, items, runs, failed messages and failed steps. A weekly show's status adds `weekRun`, its latest cutoff and what became of it: `waiting`, `due`, `draining`, `ranked`, `missed`, `skipped` (nothing was read that week, so there is nothing to report) or `off` (the show is turned off and no run is stored for that cutoff).

The commands call `http://127.0.0.1:8787`. You can set `CONTENTGEN_API` to another loopback address, but the commands refuse any address that is not loopback.

If the server runs on another port, for example with `CONTENTGEN_BIND=127.0.0.1:9000`, start it with `CONTENTGEN_STUDIO_ORIGIN=http://127.0.0.1:9000` too, or it refuses the request. Then run the commands with `CONTENTGEN_API=http://127.0.0.1:9000`.

## The 04:00 JST message

The message looks like this. Bold text is shown here as plain text. The times are for America/Chicago in winter.

```
AI news 今日の3本（12/11(金)）
米国時間 12/10 13:00 CST 締め

1. Introducing GPT-6
一次情報: openai.com / 米メディア 2社 / HN 288pt/時
日本の報道: まだなし（04:00 JST時点）
日本での提供: 不明

2. Claude 5 is here
一次情報: anthropic.com / 米メディア 0社
日本の報道: あり「Anthropic、Claude 5を発表」
日本での提供: 不明

3. 【未確認】Leaked: a new voice mode
一次情報: なし（リーク・未確認） / 米メディア 1社
日本の報道: まだなし（04:00 JST時点）
日本での提供: 不明

深掘りの締め切り: 12/10 15:00 CST（06:00 JST）。選ばなければ #1。
取得できないソース: Down Feed
[1を深掘り] [2を深掘り] [3を深掘り]
```

How to read it:

- 「一次情報: なし（報道のみ）」 means no official source was found for that story.
- Headlines join one story when they share a link, or a version such as `GPT-5.5` or `Gemini 3`, or two other names such as `NotebookLM` and `PyTorch`. One common product name, such as ChatGPT, is not enough. 「日本の報道: あり」 counts a Japanese post only when it shares a link or a version with the story, not when it only names the same product.
- Headlines and names come from the feeds. They are shown as plain text, and each is cut to fit 120 Telegram text units after escaping (about 120 characters, fewer when it contains `&`, `<`, `>`, `"` or emoji).
- 「取得できないソース」 lists feeds that have failed 3 times in a row. It names the first 5 and counts the rest (「ほか12件」).

When you press a button, you see 「#2を深掘りします。」, and a confirmation follows. You can change your pick until 06:00 JST. After 06:00 JST, a press is refused and the pick stays.

**Failed sends.** A message that fails to send is tried again after 1 minute, then after 5 minutes. After the third failure it stays failed, and `pnpm news status` lists it with a short reason, such as `network error`.

## The weekly show: Jplaunch News

Turn it on with `"jplaunch-news": { "enabled": true }` in a v2 config. It ranks easy Japan news for learners once a week, with no model calls: the ranking follows fixed rules.

### The weekly schedule

| What | JST | Chicago (CST, winter) |
|---|---|---|
| Cutoff: the week is ranked and the message is sent | Fri 21:00 | Fri 06:00 |
| Selection deadline: your choices are final | Sat 09:00 | Fri 18:00 |

In summer (CDT) the Chicago times are an hour later. The message shows both zones.

If the Mac is asleep or the server is off at the cutoff, the run is **late** until Sat 09:00 JST (12 hours). It first polls the due sources for up to 15 minutes, then ranks what it has, and you get at least 2 hours to choose. After Sat 09:00 JST the week is recorded as **missed**, and you get a message saying 「12/11(金) 21:00 JST の締めの時間に実行されませんでした。今週のランキングはありません。」 (the server may have been off, or the show switched off over the cutoff). A missed week is reported only when the show read items in the week before the cutoff. If you turn the show on after a Friday cutoff and it read nothing that week, there is nothing to report and nothing is said.

Items still count when the Mac was off for days in mid-week: an entry is news when the desk first sees it within 7 days of its publication (the AI show allows 48 hours). Such a backlog is first seen in one poll, so when two outlets are checked against each other, each entry is timed by its publication (see below).

### Sources and ranking

- Official sources are polled every 2 hours, other feeds every 3 to 6 hours, and watched pages every 6 hours. A source shared with the AI show is polled once for both.
- **A:** an official or issuer source plus at least one independent outlet. **B:** an official or issuer source alone. **C:** at least two independent outlets. Within a tier: more outlets first, then the newest.
- Two outlets back one story when they link to the same page, when their titles share a version name (`GPT-5.5`), or when their titles share two distinctive words (姫路城, ライトアップ) and the two happened within 72 hours of each other (`cluster.termCorroborationHours`, 1 to 168; only for a show with `japaneseTerms`). An entry happened at its publication time when its feed gives one earlier than when the desk first saw it, and otherwise when the desk first saw it. So two entries read in one poll after days off, but published 5 days apart, are 5 days apart. Titles that share words but happened further apart are grouped, but each outlet then counts alone: real coverage of one event comes together, and the same words days later are usually another event. Generic words (ホテル, ツアー, オープン, Season 2) never count.
- Each story gets one category: ルール (travel rules), 季節 (seasonal), アニメ, 交通 (transport), 観光 (sightseeing) or その他. A category's `excludeKeywords` hide a keyword inside a longer word: 免税店 is not a ルール story, and neither are 入国者数 or 出入国者 statistics.
- **Spread.** The top 7 holds at most 3 stories of one category. If any ルール or 観光 story ranks, at least one is in the top 5.
- An anime story needs an official or issuer source, or two independent anime outlets.
- Headline-only feeds (ITmedia, マイナビ, PR TIMES, MANTANWEB) back up a story but never start one, and their pages are never saved. Yahoo!ニュース, NHK and 時事 are never default sources.

### The 【未確認】 list

A ルール story (a visa, tax-free or entry rule) ranks only with an official source. With trade press alone it is listed under 「未確認（公式発表待ち）」 as 【未確認】 with its headline, at most 3 of them, and it has no buttons.

### The Friday message and its buttons

```
Jplaunch News 今週のニュース（12月11日）
締め: 12/11 06:00 CST （金 21:00 JST）

1. 【ルール】免税制度の見直しについて
公式: mlit.go.jp / 報道 1社 / A
動画 ✓  ショート ✓
...
7. 【季節】表参道のイルミネーション点灯
公式: mlit.go.jp / 報道 0社 / B
動画 –  ショート –

未確認（公式発表待ち）
【未確認】JESTA導入へ、訪日客に電子渡航認証

選択の締め切り: 12/11 18:00 CST（12月12日(土) 09:00 JST）。選ばなければ上位5本を動画に、上位3本をショートに。
[1 動画] [1 ショート]
...
[7 動画] [7 ショート]
```

- **Defaults.** If you press nothing, the long video keeps the top 5 stories and the shorts are the top 3.
- **[N 動画]** puts story N in or out of the long video. The long video holds 4 to 6 stories.
- **[N ショート]** makes story N a short or not. There are 3 to 5 shorts.
- A short is always in the long video: making a dropped story a short also keeps it, and dropping a short also unmarks it. A press that would break a limit is refused with the reason (「ショートは3本より少なくできません。」), and nothing changes. So with the defaults, to drop #2 (a short) you first make another story a short.
- Each press is answered with what changed and the current lists, such as 「#2を動画から外しました。動画: 1,3,4,5 / ショート: 1,3,4」.
- A press that changed something also updates the list message itself, so its 動画 ✓ / ショート ✓ marks show the current choice. Presses that arrive together make one edit with the final marks, not one per press. If Telegram refuses that edit, the press still counts; the reply and the final confirmation show the real lists.
- At Sat 09:00 JST the desk sends a confirmation with the final list. It names its week, 「Jplaunch News（12月11日の週）」, and is marked 「あなたの選択」 or 「既定」. A press after the deadline, a press on last week's message, or a weekly button on a daily message is refused and changes nothing.
- A week with no ranked stories (the list said 「今週は候補がありません。」) closes at its deadline with no confirmation.
- If the show is switched off when its deadline passes, the week closes then with no confirmation, keeping your choices so far. Turning the show on later sends no confirmation for that week. One exception: the silent close runs only while the server runs. If the server did not run at any time between the deadline and the moment you turned the show back on, the old week is closed as usual when the server next runs, and its confirmation is sent. That confirmation names its week, for example （12月11日の週）.

### Watched pages

Some official offices (観光庁, 出入国在留管理庁, 国税庁, 外務省 visa news) publish news lists with no feed. The desk reads the list page every 6 hours, only where `robots.txt` allows it.

A watched page you add under `sources.add` (`"kind": "pageWatch"`) needs a `linkPrefix` on the page's own host, like the built-in ones. Without one, or with one on another host, the config is refused.

- The first read records the links already listed. They are not news.
- A link that appears later, under the page's own prefix, becomes an item. Its text is stored as plain text.
- A removed link changes nothing.
- A relisting is not news. The desk stores what the page lists now as a new baseline and makes no item when any of these holds:
  - the source's `linkPrefix` differs from the one the stored links were read with;
  - more than half of the listed links are new, and under 20% of the links the previous read listed are still listed (a redesign or a new URL scheme); or
  - the page was last listed longer ago than the show's backlog (7 days for a weekly show, 48 hours for a daily one), for example because the show or the source was off. Its new links may be that old. A `304 Not Modified` answer counts as a listing.
- A burst of real notices is still news. If six notices appear on a ten-link list while the Mac is off for less than the backlog, the four old ones that stay listed keep it from being a relisting, and the six become items.
- A relisting is not a failure. The read succeeds, and the time is stored on the source if the new baseline held a new link that it did not report. A page read after a long gap that lists only links it listed before is not named. A relisting shows in two places:
  - `pnpm news status --show <id>` lists it under 「再取得したページ / Relisted pages」 with the page's name and the time, from the read until the show's next cutoff passes. A normal read in between does not hide it. The API field is `relistedPages` (`[{name, at}]`), left out when empty.
  - The weekly list message and its `pnpm news preview` have the line 「再取得したページ: 観光庁 新着」 for each page that relisted in the week before the cutoff: at most 5 names, the rest counted as 「ほかN件」. The stored week document has it as `relisted`.
- A notice that appeared in the same read as a relisting is not reported. So check the page by hand after a redesign or a `linkPrefix` edit.

These problems are recorded as the source's failure kind. They appear in 「取得できないソース」 and `pnpm news status` after 3 failures in a row:

- `no-links`: the page loaded but listed no link under its prefix, usually because the site changed its layout. Check the page and the source's `linkPrefix`.
- `robots-blocked`: the site's `robots.txt` now disallows the page, so it is not read.

When `robots.txt` answers with a server error, the page is tried again 6 hours later and no failure is counted.

### Checking it

```sh
pnpm news status --show jplaunch-news
pnpm news preview --show jplaunch-news
```

The preview builds the week's list from stored items the way the Friday run does. It writes nothing, sends nothing and fetches nothing.

`pnpm news preview --show <id>` shows no story while that show is off: ranking reads only the sources of a show that is on.

## Keep the server running

The desk runs only while the server runs and the Mac is awake from about 00:00 to 04:05 JST. That is 09:00 to 13:05 CST in Chicago. The weekly show also needs the Mac awake at Fri 21:00 JST (Fri 06:00 CST), or by Sat 09:00 JST (Fri 18:00 CST) at the latest.

These settings change your system. **The desk never runs them.** Decide whether you want them, and run them yourself.

**Start the server at login** with a launch agent. A launch agent runs in your login session, so it can reach the Keychain. First build the server once:

```sh
cargo build --release -p contentgen-server
```

Then save the file below as `~/Library/LaunchAgents/com.contentgen.server.plist`. Replace `/path/to/content-gen` with the path to your checkout.

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.contentgen.server</string>
  <key>ProgramArguments</key>
  <array><string>/path/to/content-gen/target/release/contentgen-server</string></array>
  <key>WorkingDirectory</key><string>/path/to/content-gen</string>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardErrorPath</key><string>/path/to/content-gen/data/server.log</string>
</dict>
</plist>
```

Use these commands to manage the agent:

| To | Run |
|---|---|
| Load it | `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.contentgen.server.plist` |
| Stop it | `launchctl bootout gui/$(id -u)/com.contentgen.server` |

**Keep the Mac awake.** Choose one of these:

- **Never sleep while on the charger.** The display can still sleep.

  ```sh
  sudo pmset -c sleep 0
  ```

- **Wake every day before the window.** The time is in the Mac's own time zone.

  ```sh
  sudo pmset repeat wakeorpoweron MTWRFSU 08:55:00
  ```

  The Mac can sleep again when it is idle, so check `pnpm news status` the next morning.

  - To see the schedule, run `pmset -g sched`.
  - To remove it, run `sudo pmset repeat cancel`.

## Privacy trade-off

These pass through Telegram's servers:

- the top-3 headlines and the weekly list;
- publisher names;
- the names of failing sources;
- your picks and weekly choices.

Telegram can read them.

The other requests in the table above also leave the Mac:

- `hn.algolia.com` receives the link of each candidate story at the cutoff.
- Each feed's site sees your IP address and when you poll it.

Pairing stores only a SHA-256 of the code. The news desk logs only the kind of an error, such as `network`. It never logs a headline, a URL or the token.

## The 7-day exit check

The news desk is done when **seven days of real top-3 messages** have arrived and **four seeded failures** were caught:

- **A feed down.** It appears in 「取得できないソース」 after 3 failed polls.
- **A duplicate story.** The same link from two feeds is shown as one story.
- **An instruction hidden in a feed item.** It is shown as plain text and changes nothing.
- **A story with no official source.** It ranks below official stories and shows 「一次情報: なし（報道のみ）」.

The automated test `crates/server/tests/news_desk.rs` checks all four against a local stub server.

The 7 live days are yours to run. Each morning, record:

- whether the message arrived by about 04:05 JST;
- your pick;
- the problems line;
- whether `pnpm news status` shows `lastRun` for that date with state `ranked` and an empty `telegramFailing`.

A missed day, a missing message or a failed send means the check starts again.
