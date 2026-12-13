# Japan news sources for the Jplaunch news show (checked 2026-12-12)

**What this is:** a dated survey of free, machine-readable feeds for a weekly Japanese-language news show for learners of Japanese: travel and sightseeing, new rules for visitors, seasonal news, new anime, transport and culture. Design: [Jplaunch news show](../superpowers/specs/2026-12-12-jplaunch-news-design.md).

**Method:** each feed below was fetched on 2026-12-12 with a plain user agent and returned items; "newest" is the newest item seen (JST). robots.txt was read for the `*` group with Python's robots parser; the Japan Times, Time Out and 東京都 rules were read by hand because the parser does not handle mid-path wildcards. Terms of use were read for Yahoo, NHK, 時事, ITmedia, マイナビ, PR TIMES and 東京メトロ only. "AI-blocked" means robots.txt blocks named AI crawlers (ClaudeBot, GPTBot, CCBot and others): a signal about the publisher's attitude to AI reuse, not a rule for this client.

Feeds change without notice. Re-check a feed before adding it to the desk's defaults; this page is evidence, not configuration.

## 1. Findings that shape the design

1. **The visitor-rule authorities publish no feed.** 観光庁, 出入国在留管理庁, 外務省 (visas) and 国税庁 (tax-free shopping, departure tax) offer email alerts only. JESTA, visa, tax-free and departure-tax news otherwise reaches the show only through trade press (やまとごころ, 訪日ラボ, トラベルボイス, 観光経済新聞, トラベル Watch), with the e-Gov public-comment feed as an early signal.
2. **Three providers forbid this use in their terms.**
   - **Yahoo!ニュース RSS:** 「提供するRSSは個人利用にのみ使用することができます。RSSから取得した情報を用いたウェブサイトやアプリケーションなどのプログラムを作成して公開することは許可しておりません」, and no redistribution. This removes Yahoo's copies of tenki.jp, コミックナタリー, 共同通信, 鉄道コム, 乗りものニュース and the others.
   - **NHK RSS:** personal use only; no re-distribution by blogs or programs, commercial or not.
   - **時事ドットコム RSS:** private, non-commercial use only; no copying, translation or adaptation.
3. **Narrower restrictions.**
   - **ITmedia:** no excerpting, reposting or translating of feed text without asking; the source must be shown.
   - **マイナビ:** commercial use needs prior consultation with the editors.
   - **PR TIMES:** general users may not use the service commercially or reuse its data without permission; only press users may republish releases.
4. **Seasonal forecasts have no usable feed.** tenki.jp, ウェザーニュース, Walkerplus seasonal sites and じゃらん have no feed of their own (tenki.jp reaches feeds only through Yahoo, which is excluded).

## 2. Verified feeds

| id | name | feed URL | lang | category | primary | ~items/wk | newest | robots.txt | caveats |
|---|---|---|---|---|---|---|---|---|---|
| jnto-news-ja | JNTO 新着情報 | https://www.jnto.go.jp/news/rss.xml | ja | official | yes | ~6 | 12-11 | none (404) | mixes statistics, tenders, events |
| jnto-news-en | JNTO News (EN) | https://www.jnto.go.jp/en/news/rss.xml | en | official | yes | ~1 | 12-10 | none | tourism topics, monthly visitor numbers |
| digital-agency | デジタル庁 新着 | https://www.digital.go.jp/rss/news.xml | ja | official | yes | ~50 | 12-11 | OK | Visit Japan Web news appears here; mostly My Number, so filter |
| jma-xml-extra | 気象庁防災情報XML 随時 (Atom) | https://www.data.jma.go.jp/developer/xml/feed/extra.xml | ja | official | yes | ~3,000+ | 12-12 | none | warnings; each entry links to an XML message |
| jma-xml-eqvol | 気象庁 地震火山 (Atom) | https://www.data.jma.go.jp/developer/xml/feed/eqvol.xml | ja | official | yes | ~370 | 12-12 | none | earthquakes, tsunami, ashfall |
| jma-xml-regular | 気象庁 定時 (Atom) | https://www.data.jma.go.jp/developer/xml/feed/regular.xml | ja | official | yes | ~9,000 | 12-12 | none | forecasts; very high volume |
| jma-xml-other | 気象庁 その他 (Atom) | https://www.data.jma.go.jp/developer/xml/feed/other.xml | ja | official | yes | ~900 | 12-12 | none | marine and other forecasts |
| jma-overview-json | 気象庁 府県天気概況 JSON (Tokyo) | https://www.jma.go.jp/bosai/forecast/data/overview_forecast/130000.json | ja | official | yes | several a day | 12-12 | none | the website's own JSON, not a documented API |
| mlit-whatsnew | 国土交通省 新着情報 | https://www.mlit.go.jp/index.rdf | ja | official | yes | ~2 | 12-11 | none | Shift_JIS; no 観光庁 releases at present |
| kantei | 首相官邸 新着 | https://www.kantei.go.jp/index-jnews.rdf | ja | official | yes | ~20 | 12-12 | none | served as application/octet-stream |
| egov-pubcomment | e-Gov パブコメ 意見募集 | https://public-comment.e-gov.go.jp/rss/pcm_list.xml | ja | official | yes | ~75 | 12-11 | none | early signal for rule changes; keyword-filter |
| tokyo-gov-press | 東京都 報道発表 | https://www.metro.tokyo.lg.jp/index.html/-/asset_publisher/knkg/rss | ja | official | yes | ~55 | 12-11 | OK | |
| kyoto-city | 京都市 新着情報 | https://www.city.kyoto.lg.jp/main/rss/rss.xml | ja | official | yes | ~25–70 | 12-11 | none | city admin mixed with tourism |
| osaka-city-press | 大阪市 報道発表 | https://www.city.osaka.lg.jp/hodoshiryo/rss.xml | ja | official | yes | ~45 | 12-11 | none | |
| osaka-city-events | 大阪市 イベント | https://www.city.osaka.lg.jp/event/rss/rss_new.xml | ja | official | yes | ~1 | 12-08 | none | low volume |
| jrwest-press | JR西日本 プレス | https://www.westjr.co.jp/press/article/index.xml | ja | transport | yes | ~10 | 12-11 | OK | XML not well-formed; empty descriptions |
| tokyometro-news | 東京メトロ ニュースリリース | https://www.tokyometro.jp/news/rss/news.xml | ja | transport | yes | ~2 | 12-11 | 403 to our client | "use at your own responsibility"; URL may change |
| seibu-news | 西武鉄道 ニュースリリース | https://www.seiburailway.jp/news/news-release/index.xml | ja | transport | yes | ~3 | 12-11 | none | blank lines before the XML declaration |
| traicy | Traicy | https://www.traicy.com/feed/ | ja | transport | no | ~150 | 12-12 | OK | airlines, routes, deals |
| mynavi-train | マイナビ 鉄道 | https://news.mynavi.jp/rss/entertainment/hobby/train | ja | transport | no | ~30 | 12-12 | OK | マイナビ terms |
| travel-watch | トラベル Watch | https://travel.watch.impress.co.jp/data/rss/1.0/trw/feed.rdf | ja | news_ja | no | ~70 | 12-12 | OK | openings, rail and air, cashless |
| travelvoice | トラベルボイス | https://www.travelvoice.jp/feed | ja | news_ja | no | ~70–140 | 12-11 | OK | feed holds only 10 items: poll often |
| yamatogokoro | やまとごころ | https://yamatogokoro.jp/feed/ | ja | news_ja | no | ~5 | 12-11 | OK | inbound tourism; full text in feed |
| honichi | 訪日ラボ | https://honichi.com/feed/ | ja | news_ja | no | ~35 | 12-11 | OK | inbound tourism |
| kankokeizai | 観光経済新聞 | https://www.kankokeizai.com/feed/ | ja | news_ja | no | ~100 | 12-12 | OK | tourism trade press |
| mynavi-cashless | マイナビ キャッシュレス | https://news.mynavi.jp/rss/kurashi/life/cashless | ja | news_ja | no | ~6 | 12-10 | OK | マイナビ terms |
| nippon-ja | nippon.com 日本語 | https://www.nippon.com/list/feed/rss_ja | ja | news_ja | no | ~7 | 12-12 | OK | features |
| itmedia-top | ITmedia TOP STORIES | https://rss.itmedia.co.jp/rss/2.0/topstory.xml | ja | news_ja | no | ~125 | 12-12 | OK | ITmedia terms; little relevance |
| japantimes | The Japan Times | https://www.japantimes.co.jp/feed/ | en | news_en | no | ~190 | 12-12 | OK | metered paywall |
| nippon-en | nippon.com EN | https://www.nippon.com/list/feed/rss_en | en | news_en | no | ~9 | 12-12 | OK | |
| soranews24 | SoraNews24 | https://soranews24.com/feed/ | en | news_en | no | ~40 | 12-12 | OK | |
| tokyo-weekender | Tokyo Weekender | https://www.tokyoweekender.com/feed/ | en | news_en | no | ~35 | 12-12 | OK | travel feed `/travel/feed/` ~6 |
| timeout-tokyo | Time Out Tokyo | https://www.timeout.com/tokyo/blog/feed.rss | en | news_en | no | ~7 | 12-11 | OK | |
| tokyo-cheapo | Tokyo Cheapo | https://tokyocheapo.com/feed/ | en | news_en | no | ~8 | 12-11 | OK (blocks GPTBot, Google-Extended) | |
| unseen-japan | Unseen Japan | https://unseen-japan.com/feed/ | en | news_en | no | ~4 | 12-12 | OK | |
| animeanime | アニメ！アニメ！ | https://animeanime.jp/rss/index.rdf | ja | anime | no | ~260 | 12-12 | OK (ClaudeBot crawl-delay 5) | |
| mantanweb | MANTANWEB | https://mantan-web.jp/index.rss | ja | anime | no | ~650 | 12-12 | OK, AI-blocked | mixes TV drama and celebrity news |
| mynavi-anime | マイナビ アニメ | https://news.mynavi.jp/rss/entertainment/hobby/animation | ja | anime | no | ~33 | 12-12 | OK | マイナビ terms |
| ann-news | Anime News Network | https://www.animenewsnetwork.com/news/rss.xml?ann-edition=us | en | anime | no | ~135 | 12-12 | OK | |
| crunchyroll-news | Crunchyroll News | https://cr-news-api-service.prd.crunchyrollsvc.com/v1/en-US/rss | en | anime | semi | ~125 | 12-12 | API host 403; articles OK | unlinked endpoint; terms not checked |
| anime-corner | Anime Corner | https://animecorner.me/feed/ | en | anime | no | ~90 | 12-12 | OK | |
| prtimes-all | PR TIMES 新着 | https://prtimes.jp/index.rdf | ja | press_release | issuer | ~550+ | 12-12 | OK | PR TIMES terms; no category feeds |
| prtimes-company | PR TIMES per company | https://prtimes.jp/companyrdf.php?company_id={id} | ja | press_release | issuer | per company | 12-12 | OK | follow studios, parks, railways |
| atpress | @Press | https://www.atpress.ne.jp/rss/index.rdf | ja | press_release | issuer | ~100 | 12-12 | OK | served as text/html |
| kyodo-prwire | 共同通信PRワイヤー | https://kyodonewsprwire.jp/feed/release | ja | press_release | issuer | ~120 | 12-12 | OK | press releases, not Kyodo news |

Also verified but excluded by their terms (§1): every `news.yahoo.co.jp/rss/...` feed (トピックス, categories, and the media feeds for 共同通信, tenki.jp, ウェザーマップ, ウェザーニュース, ウォーカープラス, 旅行読売, みんなの経済新聞, 鉄道コム, 乗りものニュース, Aviation Wire, レスキューナウ, コミックナタリー, アニメージュプラス, KAI-YOU, ねとらぼ), NHK (`news.web.nhk/n-data/conf/na/rss/cat0.xml` … `cat7.xml`), and 時事 (`www.jiji.com/rss/ranking.rdf`). Out of scope: 外務省 海外安全HP (`www.anzen.mofa.go.jp/rss/news.xml`, for Japanese travelling abroad) and NHK WORLD RADIO JAPAN (audio only).

## 3. Checked, no working feed

- **Authorities:** 観光庁 (no link; `/kankocho/rss.xml`, `/kankocho/news/rss.xml`, `/kankocho/index.rdf` 404), 出入国在留管理庁 (no link; `/isa/rss/index.xml`, `/isa/news.rdf` 404; email alerts only), 外務省 main and visa pages (four `.rdf` guesses 404), 国税庁 (`/rss/index.rdf`, `/rss/nta.xml` 404), 気象庁 press releases (`menu/rss_info.html` 404), Visit Japan Web (no feed; use デジタル庁), 環境省 and 財務省 guesses 404.
- **Local tourism:** 東京都 `anol` (login redirect) and `lnir` (stale), 京都市観光協会 (`/feed/` 500), 京都観光Navi, 大阪観光局 (`/feed/` 404). GO TOKYO did not resolve from this machine: unverified.
- **Rail:** JR東日本 (no link, robots.txt 403), JR東海, JR九州 (guesses 404), JR北海道 (403), 京急, 阪急阪神 (no link), 小田急, 京王 (403), 近鉄, 東武, 南海 (guesses 404). Not exhaustive.
- **Airports and airlines:** 成田 (403), 羽田, JAL, ANA (no feed link).
- **Seasonal:** tenki.jp (`/rss/`, `/forecaster/rss` 404), ウェザーニュース (no link; `/s/topics/rss.xml` 404), Walkerplus hanami/koyo/illumi/hanabi (no link), じゃらんニュース (503 to our client).
- **English news:** NHK WORLD-JAPAN (no RSS; JavaScript site), Kyodo English (all guesses 404, sitemap 401), Japan Today (403 everywhere), japan-guide.com and LIVE JAPAN (404).
- **Anime:** natalie.mu (405 to our client), アニメイトタイムズ (empty body or 404), アニメハック (404), `crunchyroll.com/newsrss` (HTML).
- **NHK やさしいことばニュース (NEWS WEB EASY):** behind an NHK ONE consent form; old JSON endpoints 401; 「許可なく転載することを禁じます」. Use it only by hand, as a reference for reading level.

## 4. Not checked

Terms of the Japan Times, Anime News Network, Crunchyroll and SoraNews24, and whether each ministry and city uses the government standard terms (政府標準利用規約). Check these before a source becomes a default. **Section 5 supersedes this list** (re-checked 2026-12-12).

## 5. Re-check for J1 (2026-12-12)

**Method:** each default feed was fetched again with the desk's user agent (`ContentGenNews/1.0 (+local)`), following redirects. "Items" is the count of `item`/`entry` elements; "newest" is the first date field in the feed (JST day, rounded). Terms and robots.txt pages were read for the sources whose terms were unchecked. Fetched text was treated as data.

### 5.1 Feeds

All answered HTTP 200 with an XML body except where noted.

| id | content type | items | newest | decision |
|---|---|---|---|---|
| jnto-news-ja | text/xml | 15 | 12-11 | on |
| jnto-news-en | text/xml | 15 | 12-10 | on |
| digital-agency | application/rss+xml | 30 | 12-11 | on, keyword-filtered |
| jma-xml-extra | text/xml | 210 | 12-13 | off by default (safety) |
| jma-xml-eqvol | text/xml | 17 | 12-13 | off by default (safety) |
| mlit-whatsnew | application/xml | 15 | 12-11 | on, keyword-filtered |
| kantei | application/octet-stream | 25 | 12-12 | on, keyword-filtered |
| egov-pubcomment | application/xml | 22 | 12-12 | on, keyword-filtered |
| tokyo-gov-press | text/xml | 59 | 12-11 | on, keyword-filtered |
| kyoto-city | application/xml | 29 | 12-13 | on, keyword-filtered |
| osaka-city-press | application/xml | 100 | 12-13 | on, keyword-filtered |
| osaka-city-events | application/xml | 35 | 12-08 | on |
| jrwest-press | text/xml | 30 | 12-11 | on |
| tokyometro-news | text/xml | 20 | 12-11 | **off**: feed answers 200 now, but robots.txt is 403 (Akamai Access Denied) and the survey's terms read "use at your own responsibility" |
| seibu-news | none | none | none | **off**: `www.seiburailway.jp` did not resolve (DNS) in three tries; it worked on the survey date |
| traicy | application/rss+xml | 30 | 12-12 | on |
| mynavi-train | application/xml | 50 | 12-13 | on, headline-only lead |
| travel-watch | application/xml | 15 | 12-12 | on |
| travelvoice | application/rss+xml | 10 | 12-13 | on |
| yamatogokoro | application/rss+xml | 12 | 12-11 | on |
| honichi | application/xml | 11 | 12-11 | on |
| kankokeizai | application/rss+xml | 20 | 12-12 | on |
| mynavi-cashless | application/xml | 50 | 12-10 | on, headline-only lead |
| nippon-ja | text/xml | 20 | 12-12 | on |
| japantimes | application/rss+xml | 30 | 12-13 | on (terms, below) |
| nippon-en | text/xml | 20 | 12-12 | on |
| soranews24 | application/rss+xml | 20 | 12-12 | **off**: no terms found |
| tokyo-weekender | application/rss+xml | 10 | 12-11 | on |
| timeout-tokyo | application/rss+xml | 100 | 12-11 | on |
| tokyo-cheapo | application/rss+xml | 30 | 12-11 | on |
| unseen-japan | application/rss+xml | 10 | 12-12 | on |
| animeanime | application/rss+xml | 50 | 12-12 | on |
| mantanweb | application/rss+xml | 50 | 12-13 | on, headline-only lead |
| mynavi-anime | application/xml | 50 | 12-13 | on, headline-only lead |
| ann-news | application/rss+xml | 40 | 12-12 | on (terms, below) |
| crunchyroll-news | application/xml | 50 | 12-12 | **off**: terms unclear |
| anime-corner | application/rss+xml | 25 | 12-12 | on |
| prtimes-all | application/xml | 200 | 12-13 | on, headline-only lead |
| atpress | text/html | 100 | 12-13 | **off**: terms give no right to other users |
| kyodo-prwire | application/xml | 24 | 12-12 | **off**: non-commercial use only |

Dates are the feed's own build or item stamps, some in UTC; none is more than five days old except Osaka events (12-08), low volume as before.

**Change after the first real run (2026-12-12):** `jnto-news-ja` is now not standalone and does not capture pages. The feed is business-to-business (procurement, recruitment, seminars, member-company releases tagged 【社名】), and each title ranked alone as an official tier-B story, pushing real news out of the weekly top 7; it still supports a story but never makes one alone.

The same run showed `jnto-news-en` is mostly the "Japan Tourism Topics" newsletter and evergreen destination features, which ranked as official tier-B stories with generic titles. It is now not standalone either. It still captures pages, because its monthly visitor numbers and press releases are useful support. The transport category also gained 寝台特急, 特急 and 臨時列車, since a night-train timetable story fell into その他.

**Left off after the first run (2026-12-13):** atpress and kyodo-prwire stay off (their terms give no reuse right or allow non-commercial use only), and tenki.jp stays out (its terms bar use beyond private use).

### 5.2 Terms read in J1

- **The Japan Times** (`/about-us/link-policy/`): "If you would like to post a brief excerpt of an article ... please limit the number of excerpted words to 20 percent of the original article", with "Clear attribution" and "A clickable link back". Decision: on; the desk stores a short summary and the link. robots.txt blocks `/rss` and `/rssFeed/*` but not `/feed/`.
- **Anime News Network** (copyright page): "Cutting and pasting an entire article is not permitted." and "quoting an excerpt of an article is permitted", with "Link to the source". robots.txt allows `/news/`. Decision: on, excerpt and link only.
- **Crunchyroll**: `/tos` renders only its title without JavaScript, so no clause could be read; the news endpoint is not linked from the site and its API host's robots.txt answers 403. Decision: off, "terms unclear".
- **SoraNews24**: `/terms/` and `/privacy-policy/` are 404; the about page has no reuse text; robots.txt allows crawling. No permission found. Decision: off.
- **@Press** (`/term_use/`): art. 27 "会員は、本サービスで得た情報を権利者の許諾なく複製・転載・再配布してはなりません。" Art. 26 grants reuse only to the operator and its distribution partners. Nothing covers other users. Decision: off.
- **共同通信PRワイヤー** (`/corp/site_policy/`): general users "自らの非商業的な目的のためにのみ" may use content; press registrants may reproduce it but not build a database. Decision: off (the show may be commercial).
- **観光庁** (`/kankocho/site-policy.html`): 公共データ利用規約 (PDL1.0), source credit required. **出入国在留管理庁** (`/isa/copyright/index2.html`): PDL1.0, source credit required. **国税庁** (`/chuijiko/copy.htm`): PDL1.0, source credit required. All three allow the use. 政府標準利用規約 itself is not named; PDL1.0 is its compatible predecessor.
- **外務省**: robots.txt and every page return 403 (Access Denied) to our client, so neither its rules nor its terms could be read.
- **東京都** (`/policy`): the site policy lists prohibited acts (disrupting the site, harming others, illegal acts) and no reuse limit, and points to a page for RSS publication ("RSSの公開について"). On.
- **京都市** (`/main/site_policy/0000000005.html`): copying or reuse is barred "「私的使用のための複製」や「引用」など著作権法上認められた場合を除き"; headlines, a short summary and a link are quotation. On.
- **大阪市** (`/main/site_policy/0000000160.html`): data it holds is CC-BY unless marked otherwise. On.
- **tenki.jp** (`/docs/rule/`): bars copying and use "私的利用の範囲を超えて" without approval; its listing `/forecaster/` is allowed by robots.txt. Not added.

### 5.3 Page-watch listings

Saved under `fixtures/news/page-watch/`; link counts are `listing_links` results, pinned by tests in `page_watch.rs`.

| authority | watched page | linkPrefix | robots.txt | links |
|---|---|---|---|---|
| 観光庁 | `https://www.mlit.go.jp/kankocho/` (the 報道発表 index lists only years; the home page lists the newest items) | `/kankocho/` | 404, no rules | 69 |
| 出入国在留管理庁 | `https://www.moj.go.jp/isa/publications/newslist/index.html` | `/isa/` | blocks only `/isa/kouji/kouji2/` | 142 |
| 国税庁 | `https://www.nta.go.jp/information/news/index.htm` (Shift_JIS) | `/taxes/shiraberu/` (the tax information tree, where the tax-free entries live; the home and お知らせ menu links fall outside it) | blocks only `service_publication` paths | 14 (107 under the earlier prefix `/`) |
| 外務省 | `https://www.mofa.go.jp/mofaj/toko/visa/index.html` | `/mofaj/toko/visa/` | 403 | not fetched |

観光庁's news entries are `/kankocho/news*.html` and `/kankocho/topics*.html`, so no whole-segment prefix separates them from the menu pages. Its keywords are narrowed (訪日, インバウンド, 免税, JESTA, 入国, ビザ, 査証, 外国人, 宿泊税, 出国税, 観光客) so that no menu link text, except the tax-free menu page, is in scope; a test pins this against the fixture.

The first poll of a watched page records every listed link as a baseline, so navigation links never become items. Each watch has a keyword list so that later link text is read only when it is in scope. 外務省 is added disabled; its URL and prefix are unverified.
