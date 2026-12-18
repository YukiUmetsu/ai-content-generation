# Japanese explainer thumbnails, and specialise vs broaden (scan, 2026-12-15)

**Status:** a dated research scan for 日本が寝てる間のAI話 (working idea: 「ヨル先生の深掘り」). All numbers were read on **2026-12-15** unless another date is given. Public view counts do not reveal CTR. Nothing here infers CTR, and no virality score is given. Thumbnail coding was done by eye (see Method), so treat counts as ±1–2.

---

## 1. Method and date

- **Date of observation:** 2026-12-15 (JST working day). View and subscriber counts are YouTube's public numbers at fetch time.
- **Channels (13), chosen for size and format in 2025–2026:**
  - Manga and illustrated: フェルミ漫画大学, 連載終了漫画家・徳永サトシ (日本史マンガ動画), 本要約チャンネル, サラタメさん
  - Talk explainers: 中田敦彦のYouTube大学, 両学長 リベラルアーツ大学
  - ゆっくり/VOICEVOX: 戦いのヒストリア (ゆっくり), るーいのゆっくり科学, ずんだもん末路ストーリー (VOICEVOX ずんだもん)
  - AI/tech: いけともch, KEITO【AI&WEB ch】, チャエン【AI研究所】, AI大学【AI&ChatGPT最新情報】
- **Video selection:** the 30 most recent long-form uploads on each channel's public /videos page (Shorts excluded). From those, the **4 with the most views** were taken. Exceptions:
  - フェルミ: a channel announcement (【報告】) was skipped.
  - 中田: a 5th video was added because it is an AI topic (dots).
  - 戦いのヒストリア: its 30 recent uploads go back two years, so the window was the last 12 months.
  - サラタメ: its 30 recent uploads go back to 2025, so 3 of its 4 picks are from 2025.
  - The sample is "recent and most viewed", not "all-time top". All-time top videos on these channels are mostly 3–6 years old and use older styles.
- **Metadata:** exact view count, upload date and subscriber count come from each video's public watch page, read with `yt-dlp --skip-download -j` (no media downloaded). Channel join date, video count and total views come from each public /about page. No login, no API key, no paid service.
  - Caution: YouTube's Terms forbid automated access (see the 2026-12-10 scan, §4). This scan read only metadata and public thumbnail images, for local study.
- **Thumbnails:** 53 images were downloaded with curl from `https://i.ytimg.com/vi/<id>/maxresdefault.jpg`. All are 1280×720, 12 MB in total, saved in `research_notes/thumb-scan-2026-12-15/img/`.
  - **For local study only. Never publish or commit them.** `research_notes/` is untracked and **not** gitignored, so do not use `git add -A` here.
  - For viewing, the images were composited into contact sheets in the session scratchpad: per channel at 640×360, and all 53 at 320×180 and 168×94.
- **Coding:** each thumbnail was coded by eye at 640×360 for these fields:
  - **Characters:** the overlay text, counting kana, kanji, Latin letters and punctuation. Logos, book-cover printing and photo credits are excluded.
  - **Lines:** how many lines or columns the text uses.
  - **Size:** the height of the largest glyph as a percentage of frame height. These are eye estimates, about ±25%.
  - **Font, treatment, face, background, focal objects and accents.**
  - **Title relation:** whether the thumbnail text repeats or paraphrases the title (**R**), or adds something the title does not say (**C**, complements).
- **Caveat:** a thumbnail can be changed after publishing, for example through YouTube's A/B test. The thumbnail seen today may not be the one that earned most of the views.

---

## 2. Observation tables

### 2a. Videos (53)

Subscribers are as shown on 2026-12-15. "Views" are public views on 2026-12-15. Long titles are cut with "…". URL = `https://www.youtube.com/watch?v=<ID>`.

| # | Channel (subs) | ID | Published | Views | Title |
|---|---|---|---|---|---|
| F1 | フェルミ漫画大学 (141万) | SBY7uKM7JH4 | 2026-11-14 | 1,003,631 | 【要約】科学的に証明された やめる習慣大百科… |
| F2 | 〃 | b-ACt76sGCs | 2026-11-29 | 638,373 | 【要約】買わない生活【稲垣 えみ子】 |
| F3 | 〃 | jXmHh5kbvDM | 2026-09-08 | 1,057,654 | 【漫画】メンタルが落ちた時の対処法６選【マンガ動画】 |
| F4 | 〃 | vGWkveNpSLo | 2026-11-08 | 873,691 | 【要約】ドーパミン断ち 最先端の脳科学が解明した… |
| T1 | 徳永サトシ (19.7万) | KHm77Yd3U08 | 2026-10-13 | 1,211,683 | 【漫画】江の生涯～将軍を尻に敷いた女～【日本史マンガ動画】 |
| T2 | 〃 | XsysxJxkpQs | 2026-09-08 | 636,188 | 【漫画】豊臣秀次の生涯～秀吉の後継者は、なぜ切腹した？～… |
| T3 | 〃 | ZYdIZ1LUDGs | 2026-10-27 | 385,884 | 【漫画】近衛前久の生涯～破天荒すぎる関白～… |
| T4 | 〃 | yKwYmXXifkU | 2026-09-29 | 440,181 | 【漫画】千利休の生涯～なぜ秀吉は、利休に切腹を命じたのか？～… |
| Y1 | 本要約チャンネル (182万) | EYa2hL5BXiE | 2026-11-21 | 379,183 | 【●●●●万円で積立終了】「100冊以上の価値がある、断トツ金が増える本…」 |
| Y2 | 〃 | Z9bs2Gsw20c | 2026-11-19 | 171,947 | 【普段は絶対報道されない】「猛烈に金持ちが増える裏ルール。…」 |
| Y3 | 〃 | bVpXaicueKQ | 2026-12-03 | 159,443 | 【猛烈に若返る】「この３つで鍛えた男女は、髪も筋肉も…」 |
| Y4 | 〃 | ioo2xSWT2N4 | 2026-11-24 | 278,165 | 【断捨離も掃除もこの順番でやれ】「60日で9割捨てて…」 |
| S1 | サラタメさん (82.5万) | E_alozdDYO8 | 2025-06-09 | 748,842 | 全身全霊の本気で「嫌われる勇気」解説してみた。 |
| S2 | 〃 | YNT-KnjbVkU | 2025-12-09 | 1,386,359 | 【AI時代の結論】この"4つ"さえやればOK。絶対食いっぱぐれない。 |
| S3 | 〃 | tbNQxI_qmyA | 2026-09-01 | 553,071 | 【天国か地獄か】AIとロボットのせいで"2034年"はこうなります。… |
| S4 | 〃 | wMLno4cfbZg | 2025-04-01 | 718,202 | ガチで人生変わる「究極の習慣化５STEP」を教えます。 |
| N1 | 中田敦彦のYouTube大学 (548万) | XzxcwxHSeno | 2026-10-10 | 1,893,336 | 【こどもNISAで学費準備】受付開始！… |
| N2 | 〃 | azx8Up-cSWA | 2026-10-17 | 1,811,888 | 【dotsでAI秘書革命】ChatGPTの新機能！… |
| N3 | 〃 | cQFqiL5i9jk | 2026-09-26 | 2,094,772 | 【ロシア・ウクライナ戦争2026】なぜ停戦できないのか？… |
| N4 | 〃 | sTSbf-CeBPs | 2026-08-29 | 3,026,967 | 【イラン戦争】なぜ始まり、なぜ終わらないのか？… |
| N5 | 〃 | wweGmUg0sEY | 2026-08-22 | 2,129,010 | 【オルカン投資】円安物価高から身を守るための人類の叡智！… |
| R1 | 両学長 リベラルアーツ大学 (950万) | PaUDQVMyEvM | 2026-11-18 | 639,502 | 【大暴落はない？】S&P500が「たぶん大丈夫」と言える理由【リベ大公式切り抜き】 |
| R2 | 〃 | Wj83PZM3SDI | 2026-11-25 | 546,171 | 【対策6つ】楽天証券の情報漏えい、自分の資産を守るために… |
| R3 | 〃 | gU6TIMBqx5s | 2026-11-28 | 487,998 | 【読む価値アリ】橘玲『プアジャパン』が教える… |
| R4 | 〃 | tuae1kkinAE | 2026-12-06 | 569,878 | 第277回【超重要】株式投資に役立つ11月の投資トピック総まとめ… |
| Z1 | ずんだもん末路ストーリー (20.1万) | 1rsZoiEkurc | 2026-11-04 | 838,754 | 街中にベンツにレクサスが召喚されまくっている理由【ずんだもん解説】 |
| Z2 | 〃 | 9nnvYGzw_QQ | 2026-10-03 | 301,019 | 日本人の3割が該当するマイルド貧困者の人生【ずんだもん解説】 |
| Z3 | 〃 | Bu5i8rPjtI4 | 2026-11-07 | 291,083 | 社会には貧乏人が必要なのだ【ずんだもん解説】 |
| Z4 | 〃 | bI9a0-UlYqU | 2026-12-06 | 625,859 | 現金一括払いという細客がディーラーから嫌われる理由【ずんだもん解説】 |
| H1 | 戦いのヒストリア (16.7万) | 82D5Nhwgoa0 | 2026-11-14 | 160,902 | 【ゆっくり解説】遂に垣間見え始めたウクライナ逆転の兆し｜ロシア-ウクライナ戦争 |
| H2 | 〃 | BCUKyNvEuiY | 2026-06-20 | 210,089 | 【ゆっくり解説】終わりの見えない消耗戦｜ロシア-ウクライナ戦争 |
| H3 | 〃 | FED97DONxGQ | 2026-05-10 | 154,043 | 【ゆっくり解説】日本史上一番ヤバい内乱｜応仁の乱 |
| H4 | 〃 | vP0QEvZKZAo | 2026-05-03 | 227,253 | 【ゆっくり解説】十字軍の歴史｜第一回十字軍とエルサレム陥落 |
| L1 | るーいのゆっくり科学 (66.6万) | Rw_SXw_Ciig | 2026-03-15 | 1,054,164 | 【ゆっくり解説】なぜブラックホールからは光すら脱出不可能なのか－時間と空間の入れ替わり－ |
| L2 | 〃 | XEJzpoAToIk | 2025-11-28 | 1,126,426 | 【ゆっくり解説】なぜ地球以外の天体には土が存在しないのか？… |
| L3 | 〃 | bgdCBbtdY30 | 2026-08-19 | 654,017 | 【ゆっくり解説】なぜ精神を壊さない麻薬は作れないのか？… |
| L4 | 〃 | xSwN9b2oQ40 | 2025-01-25 | 1,021,180 | 【ゆっくり解説】天体の運動はなぜ予測不能なのか－三体問題－ |
| I1 | いけともch (21万) | 35r8V7oy1Ak | 2026-11-23 | 51,526 | 非エンジニアでもできる！AWS×AIエージェントでアプリを公開する方法 |
| I2 | 〃 | 9HbWnA7WmEY | 2026-10-06 | 64,157 | ChatGPTの「dots」は何が凄い？「AI秘書」から「AI首席補佐官」へ… |
| I3 | 〃 | J0e2nsjMtII | 2026-12-02 | 80,494 | AIをやり込むと、どんなエージェント環境になるのか？… |
| I4 | 〃 | Ubyr8F82i2I | 2026-09-20 | 52,290 | 注目AIニュース18選〜超高速AI「Jev」、one Claude… |
| K1 | KEITO【AI&WEB ch】 (21.5万) | -vlfdARcxqs | 2026-11-21 | 133,114 | Muse完全解説【これ1本で全てわかる】無料で十分使えるMeta AI活用 |
| K2 | 〃 | 8XDnuwPsmTM | 2026-11-09 | 73,223 | GeminiのAntigravityがClaude Codeレベルになってた |
| K3 | 〃 | 8XbqxjJOP08 | 2026-11-07 | 140,197 | 【本気でAI活用したい人向け】AIガチ勢のAI環境を徹底解説！ |
| K4 | 〃 | TL6BxgY8gok | 2026-11-19 | 68,242 | Gemini 4 NeonでGoogle AI完全復活です！他AIモデルと徹底比較 |
| C1 | チャエン【AI研究所】 (5.76万) | CP5gm0YvSXI | 2026-12-05 | 24,471 | 【Claude Code完全入門】なぜ我々はClaude Codeを使わなければならないのか？… |
| C2 | 〃 | SzoxTzmLXXo | 2026-11-26 | 62,311 | Claude Codeで作ったアプリ、どうやって公開する？AWSで実際にやってみた |
| C3 | 〃 | cpNl0NNn5y0 | 2026-11-29 | 29,589 | 【速報】Claude Duet日本上陸。… |
| C4 | 〃 | hbQKUPOwDCQ | 2026-09-23 | 30,722 | 【速報】Claude Opus 5.5が世界No.1になりました。… |
| A1 | AI大学 (5.62万) | CvWe-uBfksw | 2026-11-24 | 33,643 | GoogleのAIエージェント「Antigravity」が大型アップデートで… |
| A2 | 〃 | YGLfCIjVnwI | 2026-12-09 | 23,548 | 【無料で使える】Googleの最新画像生成AIモデル「Nano Banana 3」… |
| A3 | 〃 | seVIzQzxR5w | 2026-11-25 | 28,122 | 【Hi3D Agent】3D×AIエージェントで何ができる？… |
| A4 | 〃 | tyjUdIfKKQE | 2026-11-11 | 48,706 | 無料のAIエージェント「Muse」の活用事例10選！… |

### 2b. Thumbnail coding (53)

Column keys:
- **Ch/ln:** overlay characters / lines (v = vertical columns).
- **Size:** height of the largest glyph as a percentage of frame height (eye estimate).
- **Face:** character or face, with size as a percentage of frame height, expression and placement.
- **Acc:** accents. #: number, ?: question mark, R: red, Y: yellow/gold, →: arrow, ▢: frame border.
- **Rel:** R = repeats or paraphrases the title; C = complements it.

| # | Overlay text | Ch/ln | Size | Font & treatment | Face | Background · focal objects | Acc | Rel |
|---|---|---|---|---|---|---|---|---|
| F1 | 「続けるほど損する習慣」 | 10 / 2v | ~11% | Black heavy gothic in a white manga speech bubble; no stroke | Drawn host (望月りん), ~95%, smirk, pointing at viewer, centre-right | Real book cover on the left half · 3 | – | C |
| F2 | 「月いくらで生きていける？」 | 12 / 3v | ~11% | Same as F1 | Same host, curious, open mouth, holding a pen | Book cover · 3 | ? | C |
| F3 | 「絶望したら見てください」 | 11 / 3v | ~10% | Same as F1 | Same host, full figure hugging knees, downcast, centre-left | Dark messy room at night · 2 | – | C |
| F4 | 「ショート動画で1日が消える」 | 13 / 3v | ~10% | Same as F1 | Same host, flat stare | Book cover (red ink) · 3 | # | C |
| T1 | 「江の生涯」「将軍を、尻に敷いた女」 + bubbles 「浮気、したのか？」「おい貴様…」 | ~27 / 4v | ~20% | Name: white heavy gothic on a black vertical band. Subtitle: yellow. Bubbles: black on white | Drawn face close-up, ~100% crop, suspicious side-glance, left. Second small scene panel on the right | Red behind the face; manga scene panel · 3 | ? R Y | R+dialogue |
| T2 | 「豊臣秀次」「なぜ、切腹したのか？」「切腹っすか…？」「関白なんだけど…」 | ~30 / 4v | ~22% | Same layout as T1 | Sweating, shocked close-up | Olive background; scene panel · 3 | ? Y | R |
| T3 | 「近衛前久」「破天荒すぎる、関白。」「関白、行きまーす！」「なぜ戦場に関白様が…？」 | ~33 / 4v | ~22% | Same layout as T1 | Cocky grin, sparkle, blue speed lines | Scene panel · 3 | ? Y | R |
| T4 | 「千利休」「なぜ、切腹したのか？」「切腹ですか…。」「ほう…」 | ~23 / 4v | ~22% | Same layout as T1 | Calm, stern old man | Red background; scene panel · 3 | ? R Y | R |
| Y1 | 「この金額貯めた人、／もう人生勝ち確定です。」 | 21 / 2 | ~18% | Condensed heavy gothic. White fill + black stroke + thick red outer stroke | None | Grid of 6 book covers · 2 | R | C |
| Y2 | 「金持ちが増えすぎて困る、／猛烈に面白い異常な本」 | 22 / 2 | ~18% | Same as Y1 | None (a person is drawn on the book cover) | One book cover · 2 | R | R |
| Y3 | 「髪も筋肉も体力も外見も／エグイほど若返りまくる」 | 22 / 2 | ~18% | Same as Y1 | None | Book cover · 2 | R | R |
| Y4 | 「断捨離や掃除は全員、／この順番で捨てろ!」 | 19 / 2 | ~18% | Same as Y1 | None | Book cover · 2 | R | R |
| S1 | 「完全解説」 (+ about 40 grey Mincho words used as background texture) | 4 / 1 | ~22% | Gold gradient bevelled Mincho with a dark glow | None | Two book covers on near-black · 2 | Y | C |
| S2 | 「AIの本／全部読んでみた」 | 9 / 2 | ~25% | "AI" in red-gold gradient serif. Rest white heavy gothic with black stroke. 傍点 dots over 全部 | None | Collage of AI book covers · 2 | R Y | C |
| S3 | 「2034年はこうなります。」 + 4 captions (仕事奪われまくる / 人類ブチギレる / ばぁちゃん不死身に / 無料ロボット奴隷化) | ~45 / 1+4 | ~15% | Gold numerals + white gothic, black stroke | Photoreal crowd and office scenes (look generated), angry faces | 4 scenes + book cover · 5+ | # Y | R |
| S4 | 「習慣化の本／全部読んでみた」 | 10 / 2 | ~22% | Same as S2 | None | Habit book collage · 2 | R Y | C |
| N1 | 「こどもNISAで／学費準備／非課税で長期投資」 | 18 / 3 | ~22% | Heavy gothic + serif "NISA". Yellow, magenta and white fills, dark edge | Host photo, ~75%, smiling at camera, right | Navy with a yellow wedge · 2 | Y | R |
| N2 | 「ChatGPTの新機能」「dotsで／AI秘書革命」 (ruby エージェント) | ~20 / 3 | ~33% | Huge yellow Latin "dots"; serif "AI"; 革命 in red | Host mid-sentence, hand gesture, right | Navy · 2 | R Y | R |
| N3 | 「ロシア・ウクライナ戦争」「なぜ終わらないのか」 | 20 / 2 | ~15% | Red textured Mincho (top) + white/gold gradient Mincho (bottom) | Putin and Zelensky photos (Wikimedia credits in tiny type) + host on the right | Painted flags · 3 | R Y | R |
| N4 | 「イラン戦争」「なぜ終わらないのか」 | 14 / 2 | ~18% | Same as N3 | 3 leaders + host | Flags · 4 | R Y | R |
| N5 | 「円安 物価高 対策!」「オルカン投資」 | 12 / 3 | ~22% | Red and white Mincho; huge gold textured Mincho | Host grinning, right | Glowing globe network · 2 | R Y | R |
| R1 | 「速い? 遅い?」「S&P500の／下落スピード」 | 19 / 3 | ~20% | Rounded heavy gothic in coloured fills, thick white outer stroke + drop shadow | Lion mascot, ~45%, shocked, top-right | Pastel chart background, stopwatch, flying salaryman · 4 | # ? R → ▢ | C |
| R2 | 「楽天証券／情報漏えい対策／6つ」 | 14 / 3 | ~28% ("6") | Same as R1 | Lion, ~90%, palm out ("stop"), serious, left | Lock icon, coin trees · 3 | # R ▢ | R |
| R3 | 「インフレで／貧乏に?」「生き残るコツ3選」 | 15 / 3 | ~22% | Same as R1 | Lion, bottom | Book cover, shopping basket with an up arrow · 3 | # ? R → ▢ | C |
| R4 | 「学長厳選 11月の投資ニュース」 + 3 cards (日経平均 弱気相場入り / 米中間選挙 民主党が圧勝 / AI・半導体株 逆風続く) | ~45 / 5 | ~20% | Same as R1 | Lion, right | 3 mini charts, flag, ballot box · 5+ | # → ▢ | R |
| Z1 | 「低年収なのに高級車の仕組み」 + labels and bubble 「これどうやってんの!?」 | ~35 / 1 + labels | ~12% | Bottom band: white heavy gothic, black stroke, red outer glow. Final word 「仕組み」 in a black **brush** face on white | ずんだもん, ~50%, puzzled shrug, centre | Run-down flat, discount store, luxury cars · 4+ | ? R Y | C |
| Z2 | 「マイルド貧困層の人生」 + flow 「3割が…→貯金0→抜け出せない」 + bubbles | ~50 / 1 + flow | ~13% | Same as Z1 (brush 「人生」) | ずんだもん ×3, scared, crying, drowning | Pie chart, 3-step strip · 5+ | # ? R Y → | R |
| Z3 | 「貧乏人が這い上がれない仕組み」 「貧乏」 | 16 / 1 | ~12% | Same as Z1 | ずんだもん, full figure, climbing stairs, dragged by two angry adults | Storm sky, wealth at the top · 3 | R | C |
| Z4 | 「ディーラーが嫌がる車の買い方」 + 3 panels (残クレ拒否 現金一括…) | ~50 / 1 + panels | ~12% | Same as Z1 (brush 「買い方」) | ずんだもん ×3, from behind, talking to a salesman | 3 repeated car-dealer panels · 5+ | R Y → | C |
| H1 | 「ウクライナ反撃の兆し」 + caption 「ヴィヴァルディ作戦」 | 18 / 1+1 | ~13% | White heavy gothic on a black top banner; no stroke | 3 soldier photos + two small ゆっくり heads (~15%) | Territory map with flags · 3 | – | R |
| H2 | 「終わりのない消耗戦」 + 「ロシア-ウクライナ戦争 2023.10~」 | 23 / 1+1 | ~13% | Same as H1 | Zelensky photo + ゆっくり heads | Map · 3 | # | R |
| H3 | 「日本で最もヤバい内乱」 + 「応仁の乱」 | 14 / 1+1 | ~13% | Same as H1 | Two historic portrait paintings + ゆっくり heads | Red and green map of Japan · 3 | – | R |
| H4 | 「十字軍の歴史」 | 6 / 1 | ~13% | Same as H1 | Chibi knights + ゆっくり heads | Route map with dashed arrows · 3 | → | R |
| L1 | 「ブラックホールでは／時間と空間が入れ替わる」 | 21 / 2 | ~15% (keywords) | Heavy display gothic, white with a black glow. Keywords 時間/空間 enlarged | Two original ゆっくり-style heads, ~25%, bottom corners | Starfield, black hole, clock⇄cube icons · 3 | → | R |
| L2 | 「地球にしか土がない理由」 | 11 / 1 | ~17% | Same style; 地球/土 enlarged, particles small | Same heads | Painted barren planet · 1 | – | R |
| L3 | 「なぜ精神を壊さない麻薬は／作れないのか？」 + 4 icon labels | ~33 / 2 | ~13% | Same style | Same heads | 4 drug icons · 4 | ? | R |
| L4 | 「400年の未解決問題」「三体問題」 | 13 / 2 | ~22% | 三体問題 in red and blue gradient fill, white + black stroke | Same heads | Alien landscape with planets · 1 | # R | R |
| I1 | 「非エンジニアでもできるはじめてのAWS」「AIエージェントで／作ったアプリ／外部に公開する方法は?」 | ~43 / 4 | ~13% | Yellow-gold gradient heavy gothic, black stroke + glow | Host photo, ~80%, smiling, pointing at viewer, right | Blue tech/cloud background · 2 | ? Y | R |
| I2 | 「dotsは／何が凄い?」 + 2-line subtitle (28 chars) | ~35 / 4 | ~22% | Black heavy gothic on a white box; "dots" yellow with black stroke; subtitle white on black | Host, calm smile, right | Desaturated office · 2 | ? Y | R |
| I3 | 「AIエージェント体制を／ガチで整えたら、／今こうなった」 | 21 / 3 | ~25% (ガチ) | Yellow gradient, black stroke | Host, mouth open (surprised or mid-word), right | Greyscale room with AI icons · 2 | Y | C |
| I4 | 「今週のAIニュース（2026年9月20日）」「新たな／超高速AI「Jev」」 + subtitle + 4 bullets | ~120 / 8 | ~12% (bullets ~4%) | White and yellow gothic | Host pointing a finger up, smiling, right | Purple tech background · 2 | # Y | R |
| K1 | 「この動画1本で丸っと分かる」「Museの教科書」 + 「完全解説」 seal + 「InstagramやFacebookでのAI活用」 | ~50 / 4 | ~18% | White heavy gothic on a purple-teal gradient; red hanko stamp; bottom bar | Host, smiling, open-palm gesture, right | Product mascot icon · 3 | # R | R |
| K2 | 「Gemini／Antigravity／[Claude Code icon]レベルだった」 | ~24 / 3 | ~18% | Blue heavy Latin and black gothic on white boxes; product icon used as a rebus | Host close-up, surprised, open mouth, right | Real room · 2 | – | R |
| K3 | 「ガチ勢の／AI環境」 | 8 / 2 | ~10% | White on coloured boxes | Host, smiling, right | Big screenshot of his node diagram, black border, red arrow · 3 | R → | R |
| K4 | 「Gemini 4／Neon／凄く良いよ」 | 14 / 3 | ~22% | Blue on white; black on yellow | Host talking, right | Real room · 2 | # Y | C |
| C1 | 「Claude Code」「完全入門」「圧倒的No.1 AIツール」 | ~25 / 3 | ~20% | White gothic on an orange-brown band; yellow on black | Host, index finger up, talking, right | Dark · 2 | # Y | R |
| C2 | 「Claude Code→AWS」「作った。／次は公開。」「登録から片付けまで実演」 | ~30 / 4 | ~20% | Black heavy gothic; red with white stroke; pill subtitle | Host, ~85%, hands on cheeks, shocked, right | Cream with orange sunburst · 2 | R → | C |
| C3 | 「仕事なら／最強!?」「日本上陸 Claude Duet スマホで仕事が進む」 | ~30 / 3 | ~20% | White on dark; bottom band | Host, neutral, centre | Phone screenshot, logos · 3 | ? R | C |
| C4 | 「Opus 5.5／世界No.1に」「Fable 5.1級なのに圧倒的に安い」 + 2 pills | ~45 / 4 | ~17% | Black and orange heavy gothic | Host, both hands moving, right | Cream with a sunburst · 2 | # R | R |
| A1 | 「Antigravity」「完全攻略動画」「過去最大の進化まとめ」 | ~27 / 3 | ~22% | Blue gradient italic Latin with white + black stroke; yellow gothic with black stroke | Photoreal young woman presenter (see note), smiling, right | App icons, code · 3 | Y ▢ | C |
| A2 | 「Nano Banana 3」 bubble 「過去最大の大進化」「AI界のフォトショ爆誕」 | ~30 / 3 | ~20% | Same as A1 | Presenter holding bananas, centre | Banana pattern · 2 | # Y ▢ | C |
| A3 | 「Hi3D Agent」 bubble 「ついに3Dも全自動」「3D版Claude Code登場」 | ~33 / 3 | ~20% | Same as A1 | Presenter at a laptop | Floating 3D figures · 5+ | # Y ▢ | C |
| A4 | 「Muse」 bubble 「画像・動画・アプリも作れる」「天才的な10の使い方」 | ~26 / 3 | ~22% | Same as A1 | Presenter holding a plush toy, right | Logo · 2 | # Y ▢ | C |

Note on AI大学: the presenter's hair and outfit change between thumbnails (blue hair with a cap in A1/A4, a brown bob in A2/A3). She may be a generated persona. This was not verified.

---

## 3. Patterns with counts (n = 53 thumbnails, 13 channels)

**Text amount**
- **Total overlay text:** the median is about **21 characters** (range 4–~120). 17 of 53 have 15 characters or fewer.
- **Largest block:** the biggest text is usually much shorter, about 4–13 characters. Examples: 「江の生涯」, 「dots」, 「完全入門」, 「三体問題」, 「オルカン投資」.
- **Short-text channels:** フェルミ (10–13 chars), 戦いのヒストリア (6–23) and サラタメ's 「〇〇の本 全部読んでみた」 (9–10).
- **Heaviest text:** the AI/tech channels (median about 30, up to ~120 in I4), plus ずんだもん and 両学長 when they draw a flow or a set of cards.

**Lines and direction**
- **Horizontal:** 45 of 53.
- **Vertical (縦書き):** 8 of 53, all on the two manga channels (フェルミ 4, 徳永 4). Both put vertical text in a manga device: a speech bubble or a name band.
- **One-line headline:** 9 of 53 (ずんだもん 4, 戦いのヒストリア 4, るーい L2). It is always a fixed band at the bottom or top of the frame.

**Text size**
- **Largest glyph at about 15% of frame height or more:** 39 of 53.
- **Exceptions:** フェルミ (4, about 10–11%), ずんだもん (4, about 12%), 戦いのヒストリア (4, about 13%), I1 and I4.

**Fonts**
- **Heavy gothic** dominates in **42 of 53**.
- **Rounded heavy gothic:** 4 of 53 (両学長 only).
- **Heavy Mincho or serif as the lead type:** 7 of 53 (中田 3, サラタメ 4). Five of these use a gold gradient Mincho for the keyword.
- **Brush face for the final keyword:** 4 of 53 (ずんだもん only).

**How text is kept readable**
- **On a solid panel, band or bubble (no stroke needed):** 19 of 53. This covers every フェルミ, 徳永 and 戦いのヒストリア thumbnail, plus some AI channels' white boxes and bands.
- **Stroke or glow over imagery:** 34 of 53. About 28 of those use two layers:
  - 本要約: white fill + black stroke + thick red outer stroke
  - ずんだもん: black stroke + red glow
  - 両学長: white stroke + drop shadow
  - AI大学: white + black
  - いけとも: black stroke + glow
- **Gradient fills:** 12 of 53 (中田 3, サラタメ 4, いけとも 2, AI大学 2, るーい 1).
- **Highlighted keyword** (a different colour, size or font inside the line): about **39 of 53**. Text is all one colour on 本要約 (all 4), on a black band in the ヒストリア banners, and in a single bubble style on フェルミ.

**Faces and characters**
- **Some face or character:** 46 of 53. The 7 without are 本要約 (4) and サラタメ (3).
  - **Drawn recurring characters:** 20 (フェルミ 4, 両学長 lion 4, ずんだもん 4, ゆっくり heads 8). Drawn non-recurring historical figures: 徳永 4.
  - **Photo hosts:** 17 (中田 5, いけとも 4, KEITO 4, チャエン 4), plus AI大学's photoreal presenter (4).
- **Large faces:** a face or character about 60% of frame height or more appears on about **30 of 53**.
- **Small heads:** the ゆっくり heads are always small (about 15–25%, in bottom corners, 8 of 8).
- **Photo hosts sit on the right:** 19 of 21. Right-side placement leaves the left for text, which is read first.
- **Expressions:**
  - **Smiling at camera:** 中田, いけとも, AI大学.
  - **Surprise or shock:** C2, K2, I3, R1, T2.
  - **Mid-speech gesture:** 中田, チャエン.
  - **Emotional range:** the drawn characters show more of it, for example F3 despair, ずんだもん panic, 徳永's suspicious glance.

**Focal objects**
- Most thumbnails (about 35) have **2–3** focal objects.
- **Ten** have five or more: ずんだもん Z2 and Z4, 両学長 R4, サラタメ S3, AI大学 A3 and others. Those also have the most small text.

**Accents**
- **Red and/or yellow/gold as an accent:** 42 of 53. The exceptions:
  - フェルミ (4): black on white.
  - るーい: 3 of 4.
  - 戦いのヒストリア: 4, where red appears only as map territory.
- **Digits:** 17 of 53. Six lead with a count or statistic:
  - R2 「6つ」
  - R3 「3選」
  - Z2 「3割」
  - L4 「400年」
  - A4 「10の使い方」
  - S3 「2034年」
- **Question marks:** 13 of 53 (徳永 4 of 4). Two more ask a question without "?": 中田's 「なぜ終わらないのか」.
- **Arrows:** 9 of 53 (両学長 3, ずんだもん 2, others 1 each).
- **Frame borders:** 8 of 53 (両学長 4, AI大学 4).

**Thumbnail text vs title**
- **Repeats or paraphrases the title:** 32 of 53. This includes all of 中田, 戦いのヒストリア and るーい, most of 本要約 and 徳永, and most AI channels.
- **Complements the title:** 21 of 53. Examples:
  - **フェルミ (4/4):** the title is the book's name; the thumbnail is the hook, e.g. 「ショート動画で1日が消える」.
  - **サラタメ:** the title gives the conclusion (「この"4つ"さえやればOK」); the thumbnail says what was done (「AIの本 全部読んでみた」).
  - **ずんだもん Z4:** the title gives the answer (現金一括); the thumbnail withholds it (「ディーラーが嫌がる車の買い方」). The scene still shows it to anyone who looks closely.
  - **AI大学:** the title states the topic; the thumbnail adds the claim (「AI界のフォトショ爆誕」).

**Format consistency**
- Every one of the 13 channels uses one visible template for all its samples: the same layout, font, treatment and character position. On 11 of 13, the channel can be identified from the template alone, without the name.

**Palette precedent for a navy/indigo + gold channel**
- Dark navy or black backgrounds with gold or yellow keyword text appear on 中田 (5 of 5) and サラタメ (3 of 4). These are the closest existing precedents to the planned palette.
- No sampled thumbnail used violet as its main accent.

---

## 4. Legibility at small sizes

These observations come from downscaled contact sheets of all 53 thumbnails at 168×94 and at 320×180, viewed on screen. This is not a user test, and the real size varies by YouTube surface and device.

- **At 168×94** (1 px ≈ 7.6 px of the 1280×720 original):
  - **Glyphs at about 15% of frame height or more stayed readable.** They render about 14 px tall. Examples: 徳永's name bands, 「dots」, 「学費準備」, 「オルカン投資」, 「なぜ終わらないのか」, 両学長's 「下落スピード」 and 「6つ」, 「三体問題」, 「完全入門」, 「作った。次は公開。」, 「Neon」, and 本要約's two-line slogans (readable but crowded).
  - **Glyphs at about 10–13% were marginal.** They render about 9–12 px. Examples: フェルミ's vertical bubbles, ずんだもん's bottom bands, 戦いのヒストリア's banners. Simple kana survive; dense kanji such as 「這い上がれない」 or 「習慣」 blur.
  - **Anything under about 6% was unreadable.** Examples: subtitles, bullets (I4), pill captions (C4), bottom bars (K1, C3), ずんだもん's labels and speech bubbles, 両学長's R4 cards, book-cover printing, photo credits, ゆっくり captions. At this size these items become texture. The thumbnails that hold up are those with one dominant block of 4–12 characters plus one face.
- **At 320×180** (1 px ≈ 4 px of the original):
  - Almost every headline is readable, including フェルミ's bubbles and ずんだもん's bands.
  - Bullets, pills and credits are still unreadable.
  - Expressions become readable on large faces. The small ゆっくり heads read as colour and shape (two heads = "ゆっくり") rather than as expressions.
- **Derived rule of thumb (a calculation, not a measured threshold):**
  - For **168×94**, keep essential words at **≥15% of frame height** (≥108 px on a 1280×720 canvas).
  - Treat anything below about **8% (≈58 px)** as decoration that will not be read at 168×94.
  - At 320×180 the floor is about 6% (≈43 px).
  - These agree with the uncited "60px以上" figure in a Japanese tool (§5), which is a floor, not a target.
- **Strokes at small sizes:**
  - Double strokes (本要約, ずんだもん) keep text separate from busy backgrounds, but at 168 px they thicken each glyph and close the counters of complex kanji.
  - Solid bands or bubbles behind the text (徳永, フェルミ, ヒストリア) read more cleanly at both sizes. This matches Adobe's warning that outlines may clog at small sizes (§5).
- **Faces:** a face at about 60% of frame height or more still shows its expression at 168 px. Faces under about 25% do not.

---

## 5. Cited guides and studies (dated, with how strong each claim is)

| Source | Date | Claim | Evidence behind it |
|---|---|---|---|
| YouTube Help 「タイトルとサムネイルのヒント」 https://support.google.com/youtube/answer/12340300?hl=ja | Undated (read 2026-12-15) | 「テキストを追加する場合は、読みやすいフォントを使うことを心がけましょう。」「デザインが複雑すぎないようにしてください。」 For non-subscribers, focus on relatable emotions such as 「驚いたときの表情」. Vivid colour helps, but 「度がすぎると敬遠されることがあります」. Titles must reflect the content or viewers leave, which affects discovery. | Platform guidance; no numbers given |
| YouTube Help 「タイトルとサムネイルの A/B テスト」 https://support.google.com/youtube/answer/13861714?hl=ja-JP | Undated (read 2026-12-15) | Up to 3 variants. 「総再生時間が最も長いオプションがすべての視聴者に表示されます」, i.e. the winner is chosen by watch time, not CTR. Desktop Studio only; ends 「2 週間以内」. | Platform mechanism, so the channel can test this itself |
| Search Engine Journal on a 1of10 Media report https://www.searchenginejournal.com/do-faces-help-youtube-thumbnails-heres-what-the-data-says/563944/ | 2025-12-22 | Over 300,000 "viral" 2025 videos. Thumbnails with and without faces "perform similarly". Faces gave a "modest" lift only above an unstated subscriber threshold; multiple faces did best. | Views-based "outlier score" on a sample of viral videos only. No effect sizes or threshold published; not CTR. Weak for a small channel. |
| Adobe Japan 「YouTubeで閲覧数を増やすためのサムネイルの作り方」 https://www.adobe.com/jp/creativecloud/roc/blog/video/youtube-thumbnail1.html | Undated; rules stated 「2021年12月現在」 | 「文字数は15文字程度で1行に収めると、視聴者に伝わりやすくなります。」 Check on a phone. Vertical text reads well while scrolling. Outlines may clog at small sizes. | Practitioner opinion (one creator interviewed); **no data** |
| Sungrove 「YouTubeサムネイル」 https://www.sungrove.co.jp/youtube-thumbnails/ | Updated 2025-07-08 | 「縮小画像であるサムネイルに情報を詰め込みすぎると…わかりにくくなります」 Prefer bold over thin type; 「背景が暗色なら文字は白系」; several vivid colours look negative; people and animals hold attention. | **No data**; marketing article |
| bloomeria.jp thumbnail-text tool https://bloomeria.jp/tools/thumbnail-text | Undated (©2026) | 「文字サイズは60px以上」「縁取りは4px以上」「13文字程度と言われています」 | **No data**; "と言われています" cites nobody |
| stock-sun.com 2026 column (seen only in search results; the page returned 403) | 2026 (per search result) | Viewers look at a thumbnail for about 3.5 seconds | Not verified; source unknown |

**Observed vs claimed:**
- The common Japanese "13–15 characters" advice has no published data behind it.
- The sampled channels' median total text (about 21 characters) is above that advice. Their **largest** text block (about 4–13 characters) fits it.
- The "faces help" belief is weakly supported, and only for large channels (1of10).
- The one platform mechanism that measures packaging is A/B testing by watch time, and it is available to this channel.

---

## 6. Part B: specialise or broaden?

### 6a. What YouTube itself says (primary, dated)

1. **"Variety content on YouTube – Do this first"**, YouTube Insider channel, https://www.youtube.com/watch?v=okO9m1eRYTY, **published 2026-11-24**. Kyle Monahan (YouTube's head of content strategy) and Rene Ritchie (Creator Liaison).
   - **Sources for quotes:** read from YouTube's auto-captions on 2026-12-15, lightly cleaned. PPC Land (2026-11-25, https://ppc.land/off-topic-videos-can-draw-10-views-or-10-million-youtube-tells-creators/) attributes the 10:47 quote to Ritchie.
   - 10:47: "there's no sort of like channel wide score in the algorithm… you might get ten views or you might get 10 million views. It really is up to… what the audience gets to decide."
   - 11:09: "if you are changing topics, you are in some sense rebuilding an audience every time. And that audience may have like bigger potential, smaller potential."
   - 02:44: success is "about establishing an anchor point where the channel makes sense to an audience… It could be you. It could be like an overarching theme."
   - 00:46: some creators reach "such a degree of audience affinity… that they become their own topic". Others build "an overarching framework" where one week is a review and the next is news, but "this all is for people who are interested in law… or medicine."
   - 05:44: a growing pattern is shows that "package it around more of a framework" and "bounce around different areas".
   - 20:22: a "mission statement" as the anchor, e.g. "I want to inform people in the morning so that they can feel like the smart person at the lunch discussion."
2. **"Pivoting your channel – Do this first!"**, YouTube Insider, https://www.youtube.com/watch?v=dTUK_1n9iUc, **published 2026-09-18**. Summarised by Social Media Today on 2026-09-20 (https://www.socialmediatoday.com/news/youtube-executives-share-strategies-on-channel-pivoting/830850/).
   - Key question: "how much of my audience is there for me versus how much is there for my topic."
   - Viewers who came for the subject may leave: "they're going to find it somewhere else."
   - Monahan warns that the biggest topic areas are hyper-competitive. A smaller niche with a distinct voice can still draw large views (SMT's paraphrase).
3. **YouTube Help, "YouTube's recommendation system"**, https://support.google.com/youtube/answer/16533387, undated, read 2026-12-15.
   - Section heading: "The algorithm follows the audience."
   - The system "uses fresh performance data for each individual video, rather than relying on past results."
   - It also warns that often posting content that doesn't resonate "can, over time, affect your channel's overall performance".
   - A single experiment that doesn't land "won't necessarily hinder your channel's potential".
4. **YouTube Help, "Tips for pivoting your content"**, https://support.google.com/youtube/answer/16541080, undated.
   - Recommends a gradual pivot that mixes new and old content: "months, not weeks".
   - To experiment "without impacting your existing core audience", consider a second channel.
   - Measure "did subscriber or watch time grow or drop when you tested with different topics?"
5. **Older but consistent statements:**
   - Todd Beaupré (YouTube growth and discovery): "the algorithm for Discovery is focused more on individual videos." Search Engine Journal, 2024-03-04, https://www.searchenginejournal.com/youtube-algorithm-myths-debunked-insights-from-the-growth-team/510091/
   - Ritchie: "The algorithm follows the audience, so please the audience." Tubefilter, 2024-08-26, https://www.tubefilter.com/2024/08/26/rene-ritchie-shorts-creator-faqs/
6. **YouTube Japan 2026 year-end rankings** (blog.youtube, **2026-12-02**, https://blog.youtube/intl/ja-jp/news-and-events/japan-eoy-2026/):
   - #1 トップ登録者増加クリエイター is **両学長 リベラルアーツ大学**, a single-subject (お金) education channel carried by a mascot.
   - The post says learning and business channels ranked high again. No AI, manga-video or news channel is named.

**What these statements say and do not say:**
- YouTube has **no channel-wide topic score**. Each video is shown to the viewers who respond to it.
- Narrowness itself is not rewarded or penalised. But each new topic must find its own audience, and **the audience a small channel has is defined by whatever its first videos attracted**.
- YouTube names two kinds of "anchor" that let variety work: the **creator or character** ("become their own topic") or a **framework or mission**.
- None of these sources gives data comparing growth of niche and broad small channels.

### 6b. Japanese channels: broad-but-anchored vs narrow (observed 2026-12-15)

"Joined" is the account creation date on /about, not the first upload. Views per video = total views ÷ public video count, which includes old uploads.

| Channel | Scope | Anchor | Joined | Videos | Total views | Subs | Views/video |
|---|---|---|---|---|---|---|---|
| 中田敦彦のYouTube大学 | **Broad**: geopolitics, history, money, AI | Host | 2018-02-06 | 899 | 1,285,201,527 | 548万 | ~1.43M |
| フェルミ漫画大学 | **Broad**: books on self-help, money, science, work | Drawn host + 漫画要約 format | 2020-12-02 | 827 | 394,034,602 | 141万 | ~476k |
| サラタメさん | **Broad**: business books, AI, life | Host voice + 解説 format | 2018-12-07 | 201 | 81,796,169 | 82.5万 | ~407k |
| 本要約チャンネル | **Broad** (self-help and money books) | Format | 2019-05-27 | 2,355 | 631,182,800 | 182万 | ~268k |
| ずんだもん末路ストーリー | Mid: society and money | Character + 末路 framing | 2023-08-05 | 285 | 91,558,562 | 20.1万 | ~321k |
| 両学長 リベラルアーツ大学 | **Narrow**: money | Mascot host | 2018-10-04 | 3,647 | 1,275,608,331 | 950万 | ~350k |
| 徳永サトシ (日本史マンガ動画) | **Narrow**: 戦国 biographies | Author's manga | 2019-01-12 | 531 | 92,270,279 | 19.7万 | ~174k |
| 戦いのヒストリア | **Narrow**: war history | Map format | 2022-06-27 | 77 | 38,879,280 | 16.7万 | ~505k |
| るーいのゆっくり科学 | **Narrow**: "why" science | Characters + なぜ format | 2016-05-04 | 109 | 137,322,068 | 66.6万 | ~1.26M |
| いけともch | **Narrow**: AI tools and news | Host | 2022-01-12 | 477 | 17,078,305 | 21万 | ~36k |
| KEITO【AI&WEB ch】 | **Narrow**: AI tools | Host | 2023-01-25 | 599 | 22,914,204 | 21.5万 | ~38k |
| チャエン【AI研究所】 | **Narrow**: AI tools for business | Host/company | 2024-09-08 | 629 | 5,471,655 | 5.76万 | ~8.7k |
| AI大学 | **Narrow**: AI tools and news | Presenter | 2023-04-15 | 728 | 6,155,444 | 5.62万 | ~8.5k |

**Observations (anecdotal: survivors only, no control group):**
- **Both strategies have very large winners.** Broad channels carried by a host, character or format: 中田, フェルミ, 本要約, サラタメ. Narrow channels: 両学長, るーい, 戦いのヒストリア.
- **Narrow channels with few videos can draw high views per video.** 戦いのヒストリア: 77 videos, ~505k per video. るーい: 109 videos, ~1.26M per video. Both are narrow in subject but use the same "big question" packaging every time.
- **The same AI topic got far more views on broad channels than on AI-specialist channels.**
  - 中田's dots video: 1,811,888 views (2026-10-17). いけとも's dots video: 64,157 (2026-10-06).
  - サラタメ's AI videos range from 3万 to 138万 views, the widest spread of any channel here. This matches YouTube's "10 views or 10 million".
  - **Confounder:** the broad channels already had millions of subscribers. This shows that AI as a *topic* has a mass audience in Japan when framed for general viewers. It does not show that a new channel grows faster by being broad.
- **The Japanese AI-tool niche has low views per video** (~8.5k–38k across four channels, 5.6万–21.5万 subscribers). These channels serve work-tool users with how-to videos.
  - The 2026-12-10 scan found no sizeable channel that does daily or deep-dive AI *explanation* for general viewers. This scan, read alongside it, finds the mass audience for AI in Japan on general explainer channels (中田, サラタメ, フェルミ's 「ホワイトカラー消滅」 at 149,550 views since 2025-02-22).
- **ずんだもん末路ストーリー** is the only recent example here of fast growth from zero. It reached 9,156万 total views from a 2023-08 start with 285 videos. It does this with a mid-width scope (society and money) and one fixed framing: "the 末路 (end state) of X".

### 6c. What the evidence supports, and what it does not

- **Supported:**
  - YouTube does not punish breadth.
  - It recommends each video to whoever responds.
  - A recognisable **anchor** is what lets one channel hold varied topics. The anchor can be a host or character, a format, or a mission.
  - Changing topics means finding a new audience each time.
- **Supported, anecdotally, in Japan:**
  - Both broad channels anchored by a host or character and narrow channels reach the top.
  - Character-led manga or ゆっくり formats with one repeatable framing (「〜の生涯」, 「なぜ〜のか」, 「〜の末路」) recur among fast or efficient channels.
- **Not supported by any data found:** a claim that a new small channel grows faster by being narrow, or by being broad. Every niche-versus-broad claim found was practitioner opinion.
- **Reading for this channel (interpretation, not evidence):**
  - While ヨル先生 is unknown, she cannot yet be the reason people click, in YouTube's terms "become their own topic". The first anchor viewers can sort the channel by is the **framing and subject**.
  - A frame like 「日本が寝てる間に世界で起きたこと、ヨル先生が深掘り」 works as a mission-style anchor, close to YouTube's own "inform people in the morning" example. It could carry AI first and later other foreign stories without a rename.
  - A rename to 「ヨル先生の深掘り」 makes the character the anchor before she has an audience. YouTube's guidance (a gradual pivot; measure subscribers and watch time per new topic) suggests broadening only after the first AI episodes show who watches.

---

## 7. Gaps and limits

- **CTR, impressions and retention** for these videos are private. View counts mix packaging, topic, subscriber base, timing and luck. Nothing here ranks thumbnail styles by effect.
- **Sample:** 4–5 recent top videos per channel, 53 in total, selected by views. This is survivorship bias: low-view thumbnails on the same channels were not coded, so this shows what successful channels do, not what works.
- **Thumbnails may have been swapped** after publishing, by A/B test or by hand. The image seen today may not be the one that earned the views.
- **Coding was by one viewer, by eye.** Character counts are ±10%, sizes ±25%. There was no second coder.
- **Legibility** was judged on downscaled images on a desktop display, not on phones and not with viewers. The real size of a thumbnail on YouTube's mobile surfaces was not measured.
- **AI大学's presenter** may be a generated persona. This was not verified.
- **Pages that could not be read:**
  - markezine.jp 77255, which may hold エビリー/kamui tracker data on genre mix by channel start year: 403.
  - stock-sun.com: 403.
- **No dated Japanese study** of thumbnail text length, faces or stroke styles with CTR data was found. Every Japanese guide found was undated opinion or opinion "updated" with a date.
- **Quote quality:** the YouTube Insider quotes come from auto-captions, so wording may be slightly off. Check the video before quoting it on screen.
- **Survivor examples for Part B:** no Japanese data on how small channels' growth relates to how narrow they are.
- **Tool:** the local yt-dlp is 2026.03.17 (older than 90 days). It could not parse view counts on channel list pages, so a small parser of the public page JSON was used for those lists. Exact per-video numbers came from watch pages.
