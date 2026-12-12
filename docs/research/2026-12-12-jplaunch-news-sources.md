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

Terms of the Japan Times, Anime News Network, Crunchyroll and SoraNews24, and whether each ministry and city uses the government standard terms (政府標準利用規約). Check these before a source becomes a default.
