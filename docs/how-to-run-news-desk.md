# Run the news desk

The news desk reads AI news feeds through the Japanese night, ranks the day's stories at **04:00 JST** and sends you the top 3 on Telegram. You press a button to pick the story for the deep dive. If you do not pick by **06:00 JST**, the desk picks #1.

It runs inside the ContentGen server (`cargo run -p contentgen-server`). It does nothing while the server is stopped.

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

With no config file, or with `"enabled": false`, the desk makes **no** network request. It does not poll feeds, Hacker News or Telegram, even when a bot token is saved.

Setting `"enabled": true` is your approval for these external calls:

| Where | Why |
|---|---|
| The feeds in [`jp-ai-news.json`](../crates/server/src/news/shows/jp-ai-news.json), plus any you add | Read headlines and links |
| Article pages from those feeds, and each site's `robots.txt` | Keep the source text and its links |
| `hn.algolia.com` | Hacker News points for each candidate at the cutoff |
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

**Sources.** `disable` lists ids from `crates/server/src/news/shows/jp-ai-news.json` to stop polling. `add` lists new sources.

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

To move the desk to another chat, run `pnpm news pair --replace`, then send `/start CODE` from the new chat. The old chat keeps receiving messages until the new chat sends `/start`. A code that is never used changes nothing: the old chat stays paired.

Two more commands:

- `pnpm news status` shows:
  - whether the desk is on and paired;
  - failing sources;
  - today's item count;
  - the last run;
  - the next cutoff;
  - any message that could not be sent;
  - the last Telegram poll: ok, or why the bot cannot be read (`no-token`, `bad-token`, `token-unreadable`, `unauthorized` for a token Telegram rejects, `conflict` when another program reads the bot, or a network error);
  - what the last minute's tick did, and any step that failed.
- `pnpm news preview` shows what a cutoff now would rank. It uses only stored data: it sends nothing and asks nothing of Hacker News.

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

## Keep the server running

The desk runs only while the server runs and the Mac is awake from about 00:00 to 04:05 JST. That is 09:00 to 13:05 CST in Chicago.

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

- the top-3 headlines;
- publisher names;
- the names of failing sources;
- your picks.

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
