//! The Telegram desk: pairing one private chat, the daily top-3 message with
//! pick buttons, the creator's pick and the pick deadline, and the weekly
//! list with keep and short buttons, closed at its own deadline. Every
//! message names its show, and each press goes to the show of its run.
//!
//! The bot token lives only in the request URL. It never reaches an error
//! value, a log line or the database. Incoming text is untrusted: only a
//! `/start CODE` command and pick buttons are read, and nothing from a chat
//! other than the paired one is stored or logged.

use std::time::Duration;

use chrono::{DateTime, Datelike, NaiveDate};
use chrono_tz::Asia::Tokyo;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use super::config::{Cadence, DeskConfig, NewsConfig};
use super::rank::{RankedDoc, RunId, SourceProblem};
use super::schedule::{creator_local, creator_time, cutoff_at, pick_deadline, ran_late};
use super::week::RelistedPage;
use super::week::{self, Selection, Toggle, WeekDoc};
use super::{NewsDeps, NewsError};

pub use super::week::SelectionField;

/// Schema of `news_telegram_messages.body` as written: `{schema, text, rows}`.
pub const MESSAGE_SCHEMA: &str = "news-telegram-message/2";
/// The first body, `{schema, text, buttons}` with one row. Still read and sent.
const MESSAGE_SCHEMA_V1: &str = "news-telegram-message/1";
const CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 8;
/// How long a pairing code works.
pub const PAIRING_SECONDS: i64 = 600;
/// The wait after a failed send before the next attempt: 1 minute after the
/// first failure, 5 after the second. The third failure is final, so a
/// message gets three attempts.
const RETRY_DELAYS_SECONDS: [i64; 2] = [60, 300];
/// UTF-16 units kept of a headline, title or name, after escaping.
const TEXT_CAP: usize = 120;
/// UTF-16 units kept of a category label or publisher in the weekly list,
/// so nine stories, the watch list and the problems fit one message.
const SHORT_CAP: usize = 40;
/// UTF-16 units kept of a problem notice, after escaping.
pub const PROBLEM_CAP: usize = 1_000;
/// Failing sources named in the top-N message; the rest are counted.
const PROBLEMS_SHOWN: usize = 5;
const ERROR_CAP: usize = 200;
const SEND_TIMEOUT: Duration = Duration::from_secs(15);
const SEND_MAX_BYTES: usize = 64 * 1024;
/// The cap on one `getUpdates` reply. An over-cap reply fails the poll and
/// leaves the offset, so `POLL_LIMIT` must keep every batch well under it.
const POLL_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Updates asked for per poll. Telegram publishes no maximum update size, so
/// the batch is sized from its documented limits: 4,096-unit text, a
/// 1,024-unit quote and one level of `reply_to_message`. Written with every
/// unit escaped as `\uXXXX` and one entity per unit, such an update is about
/// 626 KB; five are about 3.1 MB, under half of `POLL_MAX_BYTES`.
const POLL_LIMIT: usize = 5;
/// Added to the long-poll timeout so the HTTP request outlives it.
const POLL_GRACE_SECONDS: u64 = 10;
/// After a week with no updates Telegram picks the next `update_id` at
/// random, possibly below our offset. An offset this old is not sent.
const STALE_OFFSET_SECONDS: i64 = 6 * 86_400;
pub(crate) const NOT_FOUND: &str = "この候補は見つかりません。";
/// The weekly list's line when no story ranked.
const NO_CANDIDATES: &str = "今週は候補がありません。";
const WEEKDAYS: [&str; 7] = ["月", "火", "水", "木", "金", "土", "日"];

/// A message as it is queued and sent: Telegram HTML plus rows of buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingMessage {
    pub text: String,
    /// Rows of `(label, callback_data)`. Never an empty row.
    pub rows: Vec<Vec<(String, String)>>,
}

/// `news_telegram_messages.body` as written now.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredBody {
    schema: String,
    text: String,
    rows: Vec<Vec<(String, String)>>,
}

/// A body written before rows: one row of buttons.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredBodyV1 {
    schema: String,
    text: String,
    buttons: Vec<(String, String)>,
}

/// A stored body of either schema, or `None` when it is not readable.
fn read_body(body: &str) -> Option<OutgoingMessage> {
    if let Ok(stored) = serde_json::from_str::<StoredBody>(body) {
        return (stored.schema == MESSAGE_SCHEMA).then_some(OutgoingMessage {
            text: stored.text,
            rows: stored.rows,
        });
    }
    let stored = serde_json::from_str::<StoredBodyV1>(body).ok()?;
    (stored.schema == MESSAGE_SCHEMA_V1).then(|| OutgoingMessage {
        text: stored.text,
        rows: one_row(stored.buttons),
    })
}

/// `buttons` as the only row, or no rows when there are none.
fn one_row(buttons: Vec<(String, String)>) -> Vec<Vec<(String, String)>> {
    if buttons.is_empty() {
        Vec::new()
    } else {
        vec![buttons]
    }
}

/// The parts of a Bot API update that are read. Everything else is dropped
/// at parse time.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Update {
    pub update_id: i64,
    #[serde(default)]
    pub message: Option<Message>,
    #[serde(default)]
    pub callback_query: Option<CallbackQuery>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Message {
    #[serde(default)]
    pub chat: Option<Chat>,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Chat {
    pub id: i64,
    #[serde(rename = "type", default)]
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CallbackQuery {
    pub id: String,
    #[serde(default)]
    pub message: Option<Message>,
    #[serde(default)]
    pub data: Option<String>,
}

/// The reply shown on the creator's button press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallbackAnswer {
    pub callback_query_id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateEffect {
    /// Below the stored offset: already applied, nothing changed.
    Stale,
    /// From the paired chat (or no chat at all) but nothing to do.
    Ignored,
    /// From another chat. Nothing of it is stored.
    Stranger,
    Paired,
    Picked {
        run_id: RunId,
        position: u8,
        /// False when the same position was already picked.
        changed: bool,
        answer: CallbackAnswer,
    },
    /// A weekly keep or short press before the deadline.
    Selected {
        run_id: RunId,
        position: u8,
        field: SelectionField,
        /// False when a limit refused it: nothing changed.
        changed: bool,
        answer: CallbackAnswer,
    },
    /// An unknown run or position, a press for another kind of run, or a
    /// press after the deadline.
    Refused {
        answer: CallbackAnswer,
    },
}

impl UpdateEffect {
    pub fn answer(&self) -> Option<&CallbackAnswer> {
        match self {
            Self::Picked { answer, .. }
            | Self::Selected { answer, .. }
            | Self::Refused { answer } => Some(answer),
            _ => None,
        }
    }
}

// ---- pairing ----

struct Desk {
    chat_id: Option<i64>,
    code_sha256: Option<String>,
    code_expires_at: Option<i64>,
    offset: i64,
    offset_advanced_at: Option<i64>,
}

impl Desk {
    /// An offset that may sit above a restarted id sequence. Telegram keeps
    /// an unconfirmed update for at most 24 hours, so after six quiet days
    /// polling without an offset cannot replay one we applied, and an id
    /// below the offset is new and must be applied.
    fn offset_is_stale(&self, now: i64) -> bool {
        self.offset > 0
            && self
                .offset_advanced_at
                .is_none_or(|at| now.saturating_sub(at) > STALE_OFFSET_SECONDS)
    }
}

fn load_desk(conn: &Connection) -> Result<Desk, NewsError> {
    Ok(conn.query_row(
        "SELECT chat_id, pairing_code_sha256, pairing_expires_at, update_offset,
                offset_advanced_at
         FROM news_telegram WHERE id = 1",
        [],
        |r| {
            Ok(Desk {
                chat_id: r.get(0)?,
                code_sha256: r.get(1)?,
                code_expires_at: r.get(2)?,
                offset: r.get(3)?,
                offset_advanced_at: r.get(4)?,
            })
        },
    )?)
}

fn code_hash(code: &str) -> String {
    Sha256::digest(code.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn store_code(conn: &Connection, code: &str, now: i64) -> Result<(), NewsError> {
    conn.execute(
        "UPDATE news_telegram SET pairing_code_sha256 = ?1, pairing_expires_at = ?2 WHERE id = 1",
        params![code_hash(code), now.saturating_add(PAIRING_SECONDS)],
    )?;
    Ok(())
}

/// Starts pairing: returns an 8-character code, stores only its SHA-256 and
/// lets it work for 10 minutes. The creator sends `/start CODE` to the bot.
pub fn start_pairing(conn: &Connection, now: i64) -> Result<String, NewsError> {
    let mut random = [0u8; CODE_LEN];
    getrandom::getrandom(&mut random)
        .map_err(|_| NewsError::Invalid("no random source".to_string()))?;
    // 256 is a multiple of 32, so the low five bits pick without bias.
    let code: String = random
        .iter()
        .map(|b| char::from(CODE_ALPHABET[usize::from(b % 32)]))
        .collect();
    store_code(conn, &code, now)?;
    Ok(code)
}

/// The code of `/start CODE` (or `/start@bot CODE`), upper-cased.
fn start_code(text: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    let command = words.next()?;
    let code = words.next()?;
    let bare = command.split_once('@').map_or(command, |(c, _)| c);
    (bare == "/start" && words.next().is_none() && code.len() == CODE_LEN)
        .then(|| code.to_ascii_uppercase())
}

fn pairing_matches(desk: &Desk, code: &str, now: i64) -> bool {
    match (&desk.code_sha256, desk.code_expires_at) {
        (Some(hash), Some(expires)) => now < expires && *hash == code_hash(code),
        _ => false,
    }
}

// ---- reading updates ----

/// A run id: `nr_` and 24 lowercase hex.
fn is_run_id(run_id: &str) -> bool {
    run_id.strip_prefix("nr_").is_some_and(|hex| {
        hex.len() == 24 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// `p:{run_id}:{position}` with a position from 1 to 5. Anything else is
/// not a pick.
fn parse_pick(data: &str) -> Option<(&str, u8)> {
    let (run_id, position) = data.strip_prefix("p:")?.split_once(':')?;
    let position = match position.as_bytes() {
        [digit @ b'1'..=b'5'] => digit - b'0',
        _ => return None,
    };
    is_run_id(run_id).then_some((run_id, position))
}

/// `w:{run_id}:{position}:{k|s}` with a position from 1 to 9: `k` keeps or
/// drops the story, `s` makes it a short or not. Anything else is not a
/// weekly press.
fn parse_week(data: &str) -> Option<(&str, u8, SelectionField)> {
    let mut parts = data.strip_prefix("w:")?.split(':');
    let (run_id, position, field) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || !is_run_id(run_id) {
        return None;
    }
    let position = match position.as_bytes() {
        [digit @ b'1'..=b'9'] => digit - b'0',
        _ => return None,
    };
    let field = match field {
        "k" => SelectionField::Keep,
        "s" => SelectionField::Short,
        _ => return None,
    };
    Some((run_id, position, field))
}

/// An update from a `getUpdates` result. An update with an `update_id` but a
/// shape we do not read still advances the offset, with no effect.
fn parse_update(value: &Value) -> Option<Update> {
    let update_id = value.get("update_id")?.as_i64()?;
    Some(serde_json::from_value(value.clone()).unwrap_or(Update {
        update_id,
        ..Update::default()
    }))
}

// ---- composing ----

fn entity(c: char) -> Option<&'static str> {
    match c {
        '&' => Some("&amp;"),
        '<' => Some("&lt;"),
        '>' => Some("&gt;"),
        '"' => Some("&quot;"),
        _ => None,
    }
}

pub fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match entity(c) {
            Some(e) => out.push_str(e),
            None => out.push(c),
        }
    }
    out
}

/// `text` escaped for Telegram HTML in at most `max_units` UTF-16 units, the
/// unit Telegram counts. A cut falls between whole characters and whole
/// entities, so it never splits `&amp;` or a surrogate pair, and the cut text
/// ends in "…".
fn escape_capped(text: &str, max_units: usize) -> String {
    let units = |c: char| entity(c).map_or_else(|| c.len_utf16(), str::len);
    if text.chars().map(units).sum::<usize>() <= max_units {
        return html_escape(text);
    }
    let budget = max_units.saturating_sub(1);
    let (mut out, mut used) = (String::new(), 0);
    for c in text.chars() {
        used += units(c);
        if used > budget {
            break;
        }
        match entity(c) {
            Some(e) => out.push_str(e),
            None => out.push(c),
        }
    }
    out.push('…');
    out
}

/// One line of at most `max` characters, ending in "…" when cut.
fn cap(text: &str, max: usize) -> String {
    let line = one_line(text);
    if line.chars().count() <= max {
        return line;
    }
    let mut out: String = line.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Untrusted text on one line, escaped for Telegram HTML and capped at
/// `TEXT_CAP` units.
fn text(raw: &str) -> String {
    escape_capped(&one_line(raw), TEXT_CAP)
}

fn jp_weekday(date: NaiveDate) -> &'static str {
    WEEKDAYS[date.weekday().num_days_from_monday() as usize]
}

/// `12/11(金)`.
fn jp_date(date: NaiveDate) -> String {
    format!("{}/{}({})", date.month(), date.day(), jp_weekday(date))
}

/// `12月11日`.
fn jp_month_day(date: NaiveDate) -> String {
    format!("{}月{}日", date.month(), date.day())
}

fn jst_date_of(ts: i64) -> NaiveDate {
    DateTime::from_timestamp(ts, 0)
        .unwrap_or_default()
        .with_timezone(&Tokyo)
        .date_naive()
}

/// `12月12日(土) 09:00 JST`.
fn jst_long(ts: i64) -> String {
    let date = jst_date_of(ts);
    format!(
        "{}({}) {} JST",
        jp_month_day(date),
        jp_weekday(date),
        jst_hhmm(ts)
    )
}

fn jst_hhmm(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .unwrap_or_default()
        .with_timezone(&Tokyo)
        .format("%H:%M")
        .to_string()
}

fn run_date(doc: &RankedDoc) -> NaiveDate {
    NaiveDate::parse_from_str(&doc.jst_date, "%Y-%m-%d").unwrap_or_default()
}

/// The stories the creator sees and can pick: the first `top_n`.
fn shown(doc: &RankedDoc) -> usize {
    doc.stories.len().min(usize::from(doc.top_n))
}

/// The daily top-N message with one row of pick buttons.
/// `deadline` is the run's own pick deadline.
pub fn compose_top3(
    run_id: &RunId,
    doc: &RankedDoc,
    cfg: &NewsConfig,
    deadline: i64,
) -> OutgoingMessage {
    let date = run_date(doc);
    let tz = cfg.creator_time_zone;
    let stories = &doc.stories[..shown(doc)];
    let mut lines = vec![
        format!(
            "<b>{}</b> 今日の{}本（{}）",
            text(&cfg.show_name),
            doc.top_n,
            jp_date(date)
        ),
        if ran_late(doc.cutoff_at, cfg, date) {
            format!(
                "サーバー停止のため {} に遅れて集計",
                creator_time(doc.cutoff_at, tz)
            )
        } else {
            format!("米国時間 {} 締め", creator_local(doc.cutoff_at, tz))
        },
    ];
    if stories.len() < usize::from(doc.top_n) {
        lines.push(format!("今日は{}本だけです", stories.len()));
    }
    for story in stories {
        let primary = story.primary.as_ref().map_or_else(
            || {
                if story.unconfirmed {
                    "なし（リーク・未確認）"
                } else {
                    "なし（報道のみ）"
                }
                .to_string()
            },
            |p| text(&p.publisher),
        );
        let mark = if story.unconfirmed {
            "【未確認】"
        } else {
            ""
        };
        let hn = story
            .hn_points_per_hour
            .map(|v| format!(" / HN {v:.0}pt/時"))
            .unwrap_or_default();
        let jp = story.jp_coverage.first().map_or_else(
            || format!("まだなし（{} JST時点）", jst_hhmm(doc.cutoff_at)),
            |item| format!("あり「{}」", text(&item.title)),
        );
        lines.extend([
            String::new(),
            format!("<b>{}.</b> {mark}{}", story.position, text(&story.headline)),
            format!(
                "一次情報: {primary} / 米メディア {}社{hn}",
                story.us_publishers
            ),
            format!("日本の報道: {jp}"),
            "日本での提供: 不明".to_string(),
        ]);
    }
    if !stories.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "深掘りの締め切り: {}（{} JST）。選ばなければ #1。",
            creator_local(deadline, tz),
            jst_hhmm(deadline)
        ));
    }
    // Every part is capped, so the message stays below Telegram's 4,096
    // units however many sources fail: about 3,000 at worst with top_n 5.
    lines.extend(problems_line(&doc.problems));
    let buttons = stories
        .iter()
        .map(|s| {
            (
                format!("{}を深掘り", s.position),
                format!("p:{}:{}", run_id.0, s.position),
            )
        })
        .collect();
    OutgoingMessage {
        text: lines.join("\n"),
        rows: one_row(buttons),
    }
}

/// The failing sources: the first `PROBLEMS_SHOWN` by name, the rest counted.
fn problems_line(problems: &[SourceProblem]) -> Option<String> {
    if problems.is_empty() {
        return None;
    }
    let names: Vec<String> = problems
        .iter()
        .take(PROBLEMS_SHOWN)
        .map(|p| text(&p.name))
        .collect();
    let rest = problems.len().saturating_sub(PROBLEMS_SHOWN);
    let more = if rest > 0 {
        format!(" ほか{rest}件")
    } else {
        String::new()
    };
    Some(format!("取得できないソース: {}{more}", names.join(", ")))
}

/// The watched pages that re-baselined in the week: the first
/// `PROBLEMS_SHOWN`, each at `SHORT_CAP`, the rest counted. No item came
/// from a page in the read that relisted it.
fn relisted_line(pages: &[RelistedPage]) -> Option<String> {
    if pages.is_empty() {
        return None;
    }
    let names: Vec<String> = pages
        .iter()
        .take(PROBLEMS_SHOWN)
        .map(|p| escape_capped(&one_line(&p.name), SHORT_CAP))
        .collect();
    let rest = pages.len().saturating_sub(PROBLEMS_SHOWN);
    let more = if rest > 0 {
        format!(" ほか{rest}件")
    } else {
        String::new()
    };
    Some(format!("再取得したページ: {}{more}", names.join(", ")))
}

/// The weekly stories the creator sees and can mark: the first `top_n`.
fn week_shown(doc: &WeekDoc) -> usize {
    doc.stories.len().min(usize::from(doc.top_n))
}

fn mark(on: bool) -> &'static str {
    if on { "✓" } else { "–" }
}

/// The weekly list: the shown stories with their category, sources and
/// marks (or 今週は候補がありません when none ranked), the 【未確認】 watch
/// list, failing sources, re-baselined pages and the deadline, with a
/// keep and a short button per story. `deadline` is the run's own; `sel` are
/// its selections. Every part is capped: nine stories at their worst, three
/// watch stories, five named problems and five relisted pages stay under
/// 4,096 units.
pub fn compose_week(
    run_id: &RunId,
    doc: &WeekDoc,
    cfg: &NewsConfig,
    deadline: i64,
    sel: &[Selection],
) -> OutgoingMessage {
    let tz = cfg.creator_time_zone;
    let run_date = NaiveDate::parse_from_str(&doc.run_date, "%Y-%m-%d").unwrap_or_default();
    let stories = &doc.stories[..week_shown(doc)];
    let mut lines = vec![
        format!(
            "<b>{}</b> 今週のニュース（{}）",
            text(&cfg.show_name),
            jp_month_day(run_date)
        ),
        format!(
            "締め: {} （{} {} JST）",
            creator_local(doc.cutoff_at, tz),
            jp_weekday(jst_date_of(doc.cutoff_at)),
            jst_hhmm(doc.cutoff_at)
        ),
    ];
    if stories.is_empty() {
        lines.push(String::new());
        lines.push(NO_CANDIDATES.to_string());
    }
    for story in stories {
        let primary = story.primary.as_ref().map_or_else(
            || "なし".to_string(),
            |p| escape_capped(&one_line(&p.publisher), SHORT_CAP),
        );
        let tier = story.tier.map_or("–", |t| t.as_str());
        let marks = sel.iter().find(|s| s.position == story.position);
        lines.extend([
            String::new(),
            format!(
                "<b>{}.</b> 【{}】{}",
                story.position,
                escape_capped(&one_line(&story.category_label), SHORT_CAP),
                text(&story.headline)
            ),
            format!("公式: {primary} / 報道 {}社 / {tier}", story.publishers),
            format!(
                "動画 {}  ショート {}",
                mark(marks.is_some_and(|s| s.kept)),
                mark(marks.is_some_and(|s| s.short))
            ),
        ]);
    }
    if !doc.watch.is_empty() {
        lines.push(String::new());
        lines.push("未確認（公式発表待ち）".to_string());
        for story in &doc.watch {
            lines.push(format!("【未確認】{}", text(&story.headline)));
        }
    }
    if let Some(line) = problems_line(&doc.problems) {
        lines.push(String::new());
        lines.push(line);
    }
    if let Some(line) = relisted_line(&doc.relisted) {
        lines.push(String::new());
        lines.push(line);
    }
    if !stories.is_empty() {
        let defaults = cfg.def.selection.as_ref().map_or_else(String::new, |s| {
            format!(
                "選ばなければ上位{}本を動画に、上位{}本をショートに。",
                s.keep_default, s.shorts_default
            )
        });
        lines.push(String::new());
        lines.push(format!(
            "選択の締め切り: {}（{}）。{defaults}",
            creator_local(deadline, tz),
            jst_long(deadline)
        ));
    }
    let rows = stories
        .iter()
        .map(|s| {
            vec![
                (
                    format!("{} 動画", s.position),
                    format!("w:{}:{}:k", run_id.0, s.position),
                ),
                (
                    format!("{} ショート", s.position),
                    format!("w:{}:{}:s", run_id.0, s.position),
                ),
            ]
        })
        .collect();
    OutgoingMessage {
        text: lines.join("\n"),
        rows,
    }
}

/// `動画: 1,2,4,5 / ショート: 1,2`, with なし for an empty list.
fn selection_lists(sel: &[Selection]) -> String {
    let list = |f: fn(&Selection) -> bool| {
        let positions: Vec<String> = sel
            .iter()
            .filter(|s| f(s))
            .map(|s| s.position.to_string())
            .collect();
        if positions.is_empty() {
            "なし".to_string()
        } else {
            positions.join(",")
        }
    };
    format!(
        "動画: {} / ショート: {}",
        list(|s| s.kept),
        list(|s| s.short)
    )
}

/// The weekly close: whose choice it was and what the long video and the
/// shorts hold.
fn week_confirm(
    doc: &WeekDoc,
    cfg: &NewsConfig,
    sel: &[Selection],
    by_creator: bool,
) -> OutgoingMessage {
    let whose = if by_creator {
        "あなたの選択".to_string()
    } else {
        cfg.def.selection.as_ref().map_or_else(
            || "既定".to_string(),
            |s| format!("既定: 上位{}本・上位{}本", s.keep_default, s.shorts_default),
        )
    };
    let run_date = NaiveDate::parse_from_str(&doc.run_date, "%Y-%m-%d").unwrap_or_default();
    let mut lines = vec![
        format!(
            "<b>{}</b>（{}の週）",
            text(&cfg.show_name),
            jp_month_day(run_date)
        ),
        format!("締め切りになりました。（{whose}）"),
    ];
    let kept: Vec<String> = sel
        .iter()
        .filter(|s| s.kept)
        .map(|s| {
            let headline = doc
                .stories
                .iter()
                .find(|story| story.position == s.position)
                .map(|story| text(&story.headline))
                .unwrap_or_default();
            format!("#{} {headline}", s.position)
        })
        .collect();
    if kept.is_empty() {
        lines.push("動画: なし".to_string());
    } else {
        lines.push("動画:".to_string());
        lines.extend(kept);
    }
    let shorts: Vec<String> = sel
        .iter()
        .filter(|s| s.short)
        .map(|s| format!("#{}", s.position))
        .collect();
    lines.push(format!(
        "ショート: {}",
        if shorts.is_empty() {
            "なし".to_string()
        } else {
            shorts.join(", ")
        }
    ));
    OutgoingMessage {
        text: lines.join("\n"),
        rows: Vec::new(),
    }
}

/// The problem text for a run whose cutoff passed with no run. A daily
/// show's server was off. A weekly show may also have been switched off
/// over its cutoff, so its text does not say why.
pub fn missed_run_text(run_date: NaiveDate, cfg: &NewsConfig) -> String {
    let (date, time) = (jp_date(run_date), cfg.cutoff_jst.format("%H:%M"));
    match cfg.cadence {
        Cadence::Daily => format!(
            "{date} の締め（{time} JST）にサーバーが動いていませんでした。今日のランキングはありません。"
        ),
        Cadence::Weekly(_) => format!(
            "{date} {time} JST の締めの時間に実行されませんでした。今週のランキングはありません。"
        ),
    }
}

fn pick_confirm(
    doc: &RankedDoc,
    cfg: &NewsConfig,
    position: u8,
    by_deadline: bool,
) -> OutgoingMessage {
    let headline = doc
        .stories
        .iter()
        .find(|s| s.position == position)
        .map(|s| text(&s.headline))
        .unwrap_or_default();
    let lead = if by_deadline {
        "締め切りになりました。"
    } else {
        ""
    };
    OutgoingMessage {
        text: format!(
            "<b>{}</b>\n{lead}<b>#{position}を深掘りします。</b>\n{headline}",
            text(&cfg.show_name)
        ),
        rows: Vec::new(),
    }
}

// ---- the queue ----

struct StoredRun {
    doc: RankedDoc,
    /// The run's pick deadline, epoch seconds.
    deadline: i64,
}

/// A ranked run with a readable document, else `None`. A run stored before
/// runs kept their own deadline uses the configured one on its date.
fn load_ranked(
    conn: &Connection,
    cfg: &NewsConfig,
    run_id: &str,
) -> Result<Option<StoredRun>, NewsError> {
    let row: Option<(String, Option<i64>)> = conn
        .query_row(
            "SELECT ranked_json, pick_deadline_at FROM news_runs
             WHERE id = ?1 AND show_id = ?2 AND state = 'ranked'",
            params![run_id, cfg.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((json, stored_deadline)) = row else {
        return Ok(None);
    };
    let Ok(doc) = serde_json::from_str::<RankedDoc>(&json) else {
        return Ok(None);
    };
    let Ok(date) = NaiveDate::parse_from_str(&doc.jst_date, "%Y-%m-%d") else {
        return Ok(None);
    };
    let deadline = stored_deadline.unwrap_or_else(|| cutoff_at(date, cfg.pick_deadline_jst));
    Ok(Some(StoredRun { doc, deadline }))
}

struct StoredWeek {
    doc: WeekDoc,
    /// The run's selection deadline, epoch seconds.
    deadline: i64,
}

/// A ranked weekly run of `cfg` with a readable document, else `None`.
fn load_week(
    conn: &Connection,
    cfg: &NewsConfig,
    run_id: &str,
) -> Result<Option<StoredWeek>, NewsError> {
    let row: Option<(String, Option<i64>)> = conn
        .query_row(
            "SELECT ranked_json, pick_deadline_at FROM news_runs
             WHERE id = ?1 AND show_id = ?2 AND state = 'ranked'",
            params![run_id, cfg.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((json, stored_deadline)) = row else {
        return Ok(None);
    };
    let Ok(doc) = serde_json::from_str::<WeekDoc>(&json) else {
        return Ok(None);
    };
    let Ok(date) = NaiveDate::parse_from_str(&doc.run_date, "%Y-%m-%d") else {
        return Ok(None);
    };
    let deadline = stored_deadline.unwrap_or_else(|| pick_deadline(doc.cutoff_at, cfg, date));
    Ok(Some(StoredWeek { doc, deadline }))
}

fn body_json(message: &OutgoingMessage) -> String {
    json!({"schema": MESSAGE_SCHEMA, "text": message.text, "rows": message.rows}).to_string()
}

fn insert_once(
    conn: &Connection,
    run_id: &str,
    kind: &str,
    message: &OutgoingMessage,
) -> Result<(), NewsError> {
    conn.execute(
        "INSERT INTO news_telegram_messages(run_id, kind, body) VALUES (?1, ?2, ?3)
         ON CONFLICT(run_id, kind) DO NOTHING",
        params![run_id, kind, body_json(message)],
    )?;
    Ok(())
}

/// A changed pick replaces any earlier confirmation, sent or not.
fn queue_confirm(
    conn: &Connection,
    run_id: &str,
    message: &OutgoingMessage,
) -> Result<(), NewsError> {
    conn.execute(
        "INSERT INTO news_telegram_messages(run_id, kind, body) VALUES (?1, 'pick-confirm', ?2)
         ON CONFLICT(run_id, kind) DO UPDATE SET body = excluded.body, state = 'pending',
            attempts = 0, telegram_message_id = NULL, last_error = NULL, sent_at = NULL,
            next_attempt_at = NULL, last_error_kind = NULL",
        params![run_id, body_json(message)],
    )?;
    Ok(())
}

/// Queues the run's top-N message once; a repeat call changes nothing.
pub fn queue_top3(conn: &Connection, run_id: &str, cfg: &NewsConfig) -> Result<(), NewsError> {
    let run = load_ranked(conn, cfg, run_id)?
        .ok_or_else(|| NewsError::Invalid("no ranked run to send".to_string()))?;
    let message = compose_top3(&RunId(run_id.to_string()), &run.doc, cfg, run.deadline);
    insert_once(conn, run_id, "top3", &message)
}

/// Queues the run's weekly list once; a repeat call changes nothing.
pub fn queue_week(conn: &Connection, run_id: &str, cfg: &NewsConfig) -> Result<(), NewsError> {
    let run = load_week(conn, cfg, run_id)?
        .ok_or_else(|| NewsError::Invalid("no ranked weekly run to send".to_string()))?;
    let sel = week::selections(conn, run_id)?;
    let message = compose_week(
        &RunId(run_id.to_string()),
        &run.doc,
        cfg,
        run.deadline,
        &sel,
    );
    insert_once(conn, run_id, "week", &message)
}

/// Queues a plain-text problem notice once per run: the show's name on the
/// first line, then `text` capped at `PROBLEM_CAP` units, both escaped. Line
/// breaks are kept.
pub fn queue_problem(
    conn: &Connection,
    run_id: &str,
    cfg: &NewsConfig,
    text: &str,
) -> Result<(), NewsError> {
    let message = OutgoingMessage {
        text: format!(
            "{}\n{}",
            escape_capped(&one_line(&cfg.show_name), TEXT_CAP),
            escape_capped(text, PROBLEM_CAP)
        ),
        rows: Vec::new(),
    };
    insert_once(conn, run_id, "problem", &message)
}

// ---- applying updates ----

/// Applies one update and sets `update_offset` and `offset_advanced_at` in
/// the same transaction. An id below a fresh offset was already applied. A
/// press goes to the show of its run in `desk`.
pub fn apply_update(
    conn: &mut Connection,
    desk_cfg: &DeskConfig,
    update: &Update,
    now: i64,
) -> Result<UpdateEffect, NewsError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let desk = load_desk(&tx)?;
    if update.update_id < desk.offset && !desk.offset_is_stale(now) {
        return Ok(UpdateEffect::Stale);
    }
    let effect = if let Some(message) = &update.message {
        message_effect(&tx, desk_cfg, &desk, message, now)?
    } else if let Some(query) = &update.callback_query {
        callback_effect(&tx, desk_cfg, desk.chat_id, query, now)?
    } else {
        UpdateEffect::Ignored
    };
    tx.execute(
        "UPDATE news_telegram SET update_offset = ?1, offset_advanced_at = ?2 WHERE id = 1",
        [update.update_id.saturating_add(1), now],
    )?;
    tx.commit()?;
    Ok(effect)
}

fn message_effect(
    conn: &Connection,
    desk_cfg: &DeskConfig,
    desk: &Desk,
    message: &Message,
    now: i64,
) -> Result<UpdateEffect, NewsError> {
    let Some(chat) = &message.chat else {
        return Ok(UpdateEffect::Stranger);
    };
    // A valid code re-pairs from any private chat; it proves the creator.
    if chat.kind == "private"
        && let Some(code) = message.text.as_deref().and_then(start_code)
        && pairing_matches(desk, &code, now)
    {
        conn.execute(
            "UPDATE news_telegram SET chat_id = ?1, paired_at = ?2,
                pairing_code_sha256 = NULL, pairing_expires_at = NULL WHERE id = 1",
            params![chat.id, now],
        )?;
        if desk.chat_id.is_some_and(|old| old != chat.id) {
            requeue_open_weeks(conn, desk_cfg, now)?;
        }
        return Ok(UpdateEffect::Paired);
    }
    Ok(if desk.chat_id == Some(chat.id) {
        UpdateEffect::Ignored
    } else {
        UpdateEffect::Stranger
    })
}

/// A button press read from its callback data.
enum Press<'a> {
    Pick(&'a str, u8),
    Week(&'a str, u8, SelectionField),
}

impl Press<'_> {
    fn run_id(&self) -> &str {
        match self {
            Press::Pick(run_id, _) | Press::Week(run_id, _, _) => run_id,
        }
    }
}

fn callback_effect(
    conn: &Connection,
    desk_cfg: &DeskConfig,
    paired: Option<i64>,
    query: &CallbackQuery,
    now: i64,
) -> Result<UpdateEffect, NewsError> {
    let chat = query.message.as_ref().and_then(|m| m.chat.as_ref());
    if paired.is_none() || chat.map(|c| c.id) != paired {
        return Ok(UpdateEffect::Stranger);
    }
    let data = query.data.as_deref().unwrap_or_default();
    let press = if let Some((run_id, position)) = parse_pick(data) {
        Press::Pick(run_id, position)
    } else if let Some((run_id, position, field)) = parse_week(data) {
        Press::Week(run_id, position, field)
    } else {
        return Ok(UpdateEffect::Ignored);
    };
    let answer = |text: String| CallbackAnswer {
        callback_query_id: query.id.clone(),
        text,
    };
    let show_id: Option<String> = conn
        .query_row(
            "SELECT show_id FROM news_runs WHERE id = ?1",
            [press.run_id()],
            |r| r.get(0),
        )
        .optional()?;
    let cfg = show_id.as_deref().and_then(|id| desk_cfg.show(id));
    match (press, cfg) {
        (Press::Pick(run_id, position), Some(cfg)) if cfg.cadence == Cadence::Daily => {
            pick_press(conn, cfg, run_id, position, &answer, now)
        }
        (Press::Week(run_id, position, field), Some(cfg))
            if matches!(cfg.cadence, Cadence::Weekly(_)) =>
        {
            week_press(conn, cfg, run_id, position, field, &answer, now)
        }
        _ => Ok(UpdateEffect::Refused {
            answer: answer(NOT_FOUND.to_string()),
        }),
    }
}

fn pick_press(
    conn: &Connection,
    cfg: &NewsConfig,
    run_id: &str,
    position: u8,
    answer: &impl Fn(String) -> CallbackAnswer,
    now: i64,
) -> Result<UpdateEffect, NewsError> {
    let run = match load_ranked(conn, cfg, run_id)? {
        Some(run) if usize::from(position) <= shown(&run.doc) => run,
        _ => {
            return Ok(UpdateEffect::Refused {
                answer: answer(NOT_FOUND.to_string()),
            });
        }
    };
    let existing: Option<(u8, String)> = conn
        .query_row(
            "SELECT position, source FROM news_run_picks WHERE run_id = ?1",
            [run_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let by_deadline = existing.as_ref().is_some_and(|(_, s)| s == "deadline");
    if by_deadline || now >= run.deadline {
        let kept = existing.map_or(1, |(p, _)| p);
        return Ok(UpdateEffect::Refused {
            answer: answer(format!("締め切り後です。#{kept}で進めています。")),
        });
    }
    let changed = existing.map(|(p, _)| p) != Some(position);
    if changed {
        conn.execute(
            "INSERT INTO news_run_picks(run_id, position, source, picked_at)
             VALUES (?1, ?2, 'creator', ?3)
             ON CONFLICT(run_id) DO UPDATE SET position = excluded.position,
                source = 'creator', picked_at = excluded.picked_at",
            params![run_id, position, now],
        )?;
        queue_confirm(conn, run_id, &pick_confirm(&run.doc, cfg, position, false))?;
    }
    Ok(UpdateEffect::Picked {
        run_id: RunId(run_id.to_string()),
        position,
        changed,
        answer: answer(format!("#{position}を深掘りします。")),
    })
}

/// A keep or short press on a weekly run: refused at or after the run's
/// deadline or once it closed, otherwise a toggle within the show's limits.
fn week_press(
    conn: &Connection,
    cfg: &NewsConfig,
    run_id: &str,
    position: u8,
    field: SelectionField,
    answer: &impl Fn(String) -> CallbackAnswer,
    now: i64,
) -> Result<UpdateEffect, NewsError> {
    let not_found = || UpdateEffect::Refused {
        answer: answer(NOT_FOUND.to_string()),
    };
    let Some(run) = load_week(conn, cfg, run_id)? else {
        return Ok(not_found());
    };
    let Some(limits) = cfg.def.selection.as_ref() else {
        return Ok(not_found());
    };
    if usize::from(position) > week_shown(&run.doc) {
        return Ok(not_found());
    }
    let before = week::selections(conn, run_id)?;
    let closed: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM news_run_selection_close WHERE run_id = ?1)",
        [run_id],
        |r| r.get(0),
    )?;
    if closed || now >= run.deadline {
        return Ok(UpdateEffect::Refused {
            answer: answer(format!("締め切り後です。{}", selection_lists(&before))),
        });
    }
    let was = before
        .iter()
        .find(|s| s.position == position)
        .map_or((false, false), |s| (s.kept, s.short));
    let (changed, text) = match week::toggle(conn, run_id, position, field, limits, now)? {
        Toggle::Refused(text) => (false, text),
        Toggle::Changed(after) => {
            let done = match field {
                SelectionField::Keep if was.0 => "動画から外しました",
                SelectionField::Keep => "動画に入れました",
                SelectionField::Short if was.1 => "ショートから外しました",
                SelectionField::Short => "ショートにしました",
            };
            (
                true,
                format!("#{position}を{done}。{}", selection_lists(&after)),
            )
        }
    };
    Ok(UpdateEffect::Selected {
        run_id: RunId(run_id.to_string()),
        position,
        field,
        changed,
        answer: answer(text),
    })
}

/// The weekly list of `run_id` as its selections stand now, and the id of
/// the sent message that shows it, for an edit after a press. `None` when
/// the run is not a weekly run of `desk_cfg`, its selection closed or its
/// deadline passed, or its list was never sent. Built by `compose_week`,
/// like the message itself, so the two cannot drift.
pub fn week_edit(
    conn: &Connection,
    desk_cfg: &DeskConfig,
    run_id: &str,
    now: i64,
) -> Result<Option<(i64, OutgoingMessage)>, NewsError> {
    let message_id: Option<i64> = conn
        .query_row(
            "SELECT telegram_message_id FROM news_telegram_messages
             WHERE run_id = ?1 AND kind = 'week' AND state = 'sent'",
            [run_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let Some(message_id) = message_id else {
        return Ok(None);
    };
    Ok(open_week_list(conn, desk_cfg, run_id, now)?.map(|message| (message_id, message)))
}

/// The weekly list of `run_id` as its selections stand now, or `None` when
/// the run is not a weekly run of `desk_cfg`, or its selection closed or its
/// deadline passed.
fn open_week_list(
    conn: &Connection,
    desk_cfg: &DeskConfig,
    run_id: &str,
    now: i64,
) -> Result<Option<OutgoingMessage>, NewsError> {
    let show_id: Option<String> = conn
        .query_row(
            "SELECT show_id FROM news_runs WHERE id = ?1",
            [run_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(cfg) = show_id.as_deref().and_then(|id| desk_cfg.show(id)) else {
        return Ok(None);
    };
    if !matches!(cfg.cadence, Cadence::Weekly(_)) {
        return Ok(None);
    }
    let Some(run) = load_week(conn, cfg, run_id)? else {
        return Ok(None);
    };
    let closed: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM news_run_selection_close WHERE run_id = ?1)",
        [run_id],
        |r| r.get(0),
    )?;
    if closed || now >= run.deadline {
        return Ok(None);
    }
    let sel = week::selections(conn, run_id)?;
    Ok(Some(compose_week(
        &RunId(run_id.to_string()),
        &run.doc,
        cfg,
        run.deadline,
        &sel,
    )))
}

/// After pairing a new chat, queues each open weekly list again, as its
/// selections stand now, so its buttons are in the chat that may press
/// them. A list still pending goes to the new chat anyway; a closed week or
/// one past its deadline is left alone.
fn requeue_open_weeks(conn: &Connection, desk_cfg: &DeskConfig, now: i64) -> Result<(), NewsError> {
    let run_ids: Vec<String> = conn
        .prepare(
            "SELECT run_id FROM news_telegram_messages
             WHERE kind = 'week' AND state IN ('sent', 'failed') ORDER BY rowid",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for run_id in run_ids {
        let Some(message) = open_week_list(conn, desk_cfg, &run_id, now)? else {
            continue;
        };
        conn.execute(
            "UPDATE news_telegram_messages SET body = ?2, state = 'pending', attempts = 0,
                telegram_message_id = NULL, last_error = NULL, sent_at = NULL,
                next_attempt_at = NULL, last_error_kind = NULL
             WHERE run_id = ?1 AND kind = 'week'",
            params![run_id, body_json(&message)],
        )?;
    }
    Ok(())
}

/// Picks #1 for the newest ranked run whose deadline passed with no pick,
/// and queues its confirmation. One run per call.
pub fn apply_deadline(
    conn: &mut Connection,
    cfg: &NewsConfig,
    now: i64,
) -> Result<Option<RunId>, NewsError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let unpicked: Vec<String> = {
        let mut statement = tx.prepare(
            "SELECT r.id FROM news_runs r
             WHERE r.show_id = ?1 AND r.state = 'ranked'
               AND NOT EXISTS (SELECT 1 FROM news_run_picks p WHERE p.run_id = r.id)
             ORDER BY r.run_date DESC",
        )?;
        let rows = statement.query_map([&cfg.id], |r| r.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for run_id in unpicked {
        let Some(run) = load_ranked(&tx, cfg, &run_id)? else {
            continue;
        };
        if run.doc.stories.is_empty() || now < run.deadline {
            continue;
        }
        tx.execute(
            "INSERT INTO news_run_picks(run_id, position, source, picked_at)
             VALUES (?1, 1, 'deadline', ?2)",
            params![run_id, now],
        )?;
        queue_confirm(&tx, &run_id, &pick_confirm(&run.doc, cfg, 1, true))?;
        tx.commit()?;
        return Ok(Some(RunId(run_id)));
    }
    Ok(None)
}

/// Closes the newest weekly run of `cfg` whose deadline passed with no close
/// row: the close is the creator's when any selection is, else the
/// deadline's, and a `week-confirm` is queued. One run per call. A run with
/// no stories has nothing to confirm: it is closed by the deadline with no
/// message, and does not count as the call's run.
pub fn apply_week_deadline(
    conn: &mut Connection,
    cfg: &NewsConfig,
    now: i64,
) -> Result<Option<RunId>, NewsError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for run_id in open_weeks(&tx, cfg)? {
        let Some(run) = load_week(&tx, cfg, &run_id)? else {
            continue;
        };
        if now < run.deadline {
            continue;
        }
        let (sel, by_creator) = close_week(&tx, &run_id, now)?;
        if run.doc.stories.is_empty() {
            continue;
        }
        insert_once(
            &tx,
            &run_id,
            "week-confirm",
            &week_confirm(&run.doc, cfg, &sel, by_creator),
        )?;
        tx.commit()?;
        return Ok(Some(RunId(run_id)));
    }
    tx.commit()?;
    Ok(None)
}

/// Closes every weekly run of `cfg` whose deadline passed with no close row,
/// with no message: the show is off, so nobody is waiting for a confirm, and
/// turning it on later must not confirm an old list. Returns how many closed.
pub fn close_weeks_silently(
    conn: &mut Connection,
    cfg: &NewsConfig,
    now: i64,
) -> Result<usize, NewsError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut closed = 0;
    for run_id in open_weeks(&tx, cfg)? {
        let Some(run) = load_week(&tx, cfg, &run_id)? else {
            continue;
        };
        if now < run.deadline {
            continue;
        }
        close_week(&tx, &run_id, now)?;
        closed += 1;
    }
    tx.commit()?;
    Ok(closed)
}

/// The show's ranked weekly runs with no close row, newest first.
fn open_weeks(conn: &Connection, cfg: &NewsConfig) -> Result<Vec<String>, NewsError> {
    let mut statement = conn.prepare(
        "SELECT r.id FROM news_runs r
         WHERE r.show_id = ?1 AND r.state = 'ranked'
           AND NOT EXISTS (SELECT 1 FROM news_run_selection_close c WHERE c.run_id = r.id)
         ORDER BY r.run_date DESC",
    )?;
    let rows = statement.query_map([&cfg.id], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Writes the run's close row: the creator's when any selection is, else
/// the deadline's. Returns the selections and whose they are.
fn close_week(
    conn: &Connection,
    run_id: &str,
    now: i64,
) -> Result<(Vec<Selection>, bool), NewsError> {
    let sel = week::selections(conn, run_id)?;
    let by_creator = sel.iter().any(|s| s.by_creator);
    conn.execute(
        "INSERT INTO news_run_selection_close(run_id, source, closed_at) VALUES (?1, ?2, ?3)",
        params![run_id, if by_creator { "creator" } else { "deadline" }, now],
    )?;
    Ok((sel, by_creator))
}

// ---- the Bot API ----

/// The shape of a Bot API token, `^[0-9]+:[A-Za-z0-9_-]{30,}$`.
pub fn token_is_valid(token: &str) -> bool {
    let Some((id, secret)) = token.split_once(':') else {
        return false;
    };
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && secret.len() >= 30
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `{base}/bot{token}/{method}`. A token of any other shape is refused with
/// fixed text, so a pasted line break or URL never reaches a request.
fn bot_url(base: &Url, token: &str, method: &str) -> Result<Url, NewsError> {
    if !token_is_valid(token) {
        return Err(NewsError::Invalid(
            "the Telegram bot token is not in the expected format".to_string(),
        ));
    }
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|_| NewsError::Invalid("Telegram base URL cannot carry a path".to_string()))?
        .pop_if_empty()
        .push(&format!("bot{token}"))
        .push(method);
    Ok(url)
}

/// The `result` of an `ok` reply. Otherwise Telegram's description, capped
/// and with the token removed, or fixed text. Never a URL.
fn bot_result(status: u16, bytes: &[u8], token: &str) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Reply {
        ok: bool,
        #[serde(default)]
        result: Value,
        #[serde(default)]
        description: Option<String>,
    }
    match serde_json::from_slice::<Reply>(bytes) {
        Ok(reply) if reply.ok && (200..300).contains(&status) => Ok(reply.result),
        Ok(Reply {
            description: Some(description),
            ..
        }) => Err(cap(&description.replace(token, "[token]"), ERROR_CAP)),
        _ => Err(format!("unexpected Telegram reply (http status {status})")),
    }
}

async fn call(
    deps: &NewsDeps,
    url: &Url,
    token: &str,
    body: &Value,
    max_bytes: usize,
    timeout: Duration,
) -> Result<Value, NewsError> {
    let (status, bytes) = deps
        .http
        .post_json(url, body, max_bytes, timeout)
        .await
        .map_err(NewsError::Fetch)?;
    bot_result(status, &bytes, token).map_err(|text| match status {
        401 => NewsError::TelegramUnauthorized,
        409 => NewsError::TelegramConflict,
        _ => NewsError::Telegram(text),
    })
}

fn send_payload(chat_id: i64, message: &OutgoingMessage) -> Value {
    let mut payload = json!({
        "chat_id": chat_id,
        "text": message.text,
        "parse_mode": "HTML",
        "link_preview_options": {"is_disabled": true},
    });
    let rows: Vec<Vec<Value>> = message
        .rows
        .iter()
        .filter(|row| !row.is_empty())
        .map(|row| {
            row.iter()
                .map(|(label, data)| json!({"text": label, "callback_data": data}))
                .collect()
        })
        .collect();
    if !rows.is_empty() {
        payload["reply_markup"] = json!({"inline_keyboard": rows});
    }
    payload
}

/// When a message that failed on attempt `attempts + 1` is next tried, or
/// `None` when that was the last attempt.
fn next_attempt_at(attempts: i64, now: i64) -> Option<i64> {
    usize::try_from(attempts)
        .ok()
        .and_then(|n| RETRY_DELAYS_SECONDS.get(n))
        .map(|delay| now.saturating_add(*delay))
}

/// Sends due pending messages to the paired chat, oldest first. A failure
/// waits 1 minute, then 5, and the third is final: the row stays `failed`
/// with a fixed `last_error_kind`. Returns how many were sent. Unpaired, it
/// sends nothing and leaves the queue as it is. `clock` is read when the
/// queue is selected and again as each reply arrives, so the wait before a
/// retry starts when the send failed, however long the tick ran before it.
pub async fn send_pending(
    deps: &NewsDeps,
    token: &str,
    conn_factory: &impl Fn() -> Result<Connection, NewsError>,
    clock: &impl Fn() -> i64,
) -> Result<usize, NewsError> {
    let now = clock();
    let (chat_id, pending) = {
        let conn = conn_factory()?;
        let Some(chat_id) = load_desk(&conn)?.chat_id else {
            return Ok(0);
        };
        let mut statement = conn.prepare(
            "SELECT run_id, kind, body, attempts FROM news_telegram_messages
             WHERE state = 'pending' AND (next_attempt_at IS NULL OR next_attempt_at <= ?1)
             ORDER BY rowid",
        )?;
        let rows = statement.query_map([now], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })?;
        (chat_id, rows.collect::<Result<Vec<_>, _>>()?)
    };
    let url = bot_url(&deps.telegram_base, token, "sendMessage")?;
    let mut sent = 0;
    for (run_id, kind, body, attempts) in pending {
        let outcome = match read_body(&body) {
            Some(stored) => {
                let payload = send_payload(chat_id, &stored);
                call(deps, &url, token, &payload, SEND_MAX_BYTES, SEND_TIMEOUT)
                    .await
                    .map(|result| result.get("message_id").and_then(Value::as_i64))
                    .map_err(|err| match err {
                        NewsError::Fetch(fetch) => (fetch.kind(), fetch.to_string()),
                        NewsError::Telegram(text) => ("telegram-refused", text),
                        other @ (NewsError::TelegramUnauthorized | NewsError::TelegramConflict) => {
                            (other.kind(), other.to_string())
                        }
                        other => ("invalid", other.to_string()),
                    })
            }
            None => Err((
                "unreadable-body",
                "stored message body is not readable".to_string(),
            )),
        };
        // Matching body and attempts: a pick re-queued meanwhile is kept.
        let at = clock();
        let conn = conn_factory()?;
        match outcome {
            Ok(message_id) => {
                sent += conn.execute(
                    "UPDATE news_telegram_messages SET state = 'sent', attempts = attempts + 1,
                        telegram_message_id = ?3, last_error = NULL, sent_at = ?4,
                        next_attempt_at = NULL, last_error_kind = NULL
                     WHERE run_id = ?1 AND kind = ?2 AND state = 'pending'
                        AND body = ?5 AND attempts = ?6",
                    params![run_id, kind, message_id, at, body, attempts],
                )?;
            }
            Err((error_kind, error)) => {
                let next = next_attempt_at(attempts, at);
                conn.execute(
                    "UPDATE news_telegram_messages SET attempts = attempts + 1, last_error = ?3,
                        last_error_kind = ?4, next_attempt_at = ?5,
                        state = CASE WHEN ?5 IS NULL THEN 'failed' ELSE 'pending' END
                     WHERE run_id = ?1 AND kind = ?2 AND state = 'pending'
                        AND body = ?6 AND attempts = ?7",
                    params![run_id, kind, error, error_kind, next, body, attempts],
                )?;
                // Every other message would fail the same way with this token.
                if error_kind == "unauthorized" {
                    return Err(NewsError::TelegramUnauthorized);
                }
            }
        }
    }
    Ok(sent)
}

/// Edits the sent weekly list of `run_id` to show its current marks, with
/// the same buttons. Best effort: a failure is logged and changes nothing,
/// as the press it follows already counted.
async fn edit_week(
    deps: &NewsDeps,
    token: &str,
    conn_factory: &impl Fn() -> Result<Connection, NewsError>,
    desk_cfg: &DeskConfig,
    run_id: &str,
    now: i64,
) {
    let edit = conn_factory().and_then(|conn| {
        let chat_id = load_desk(&conn)?.chat_id;
        Ok(chat_id.zip(week_edit(&conn, desk_cfg, run_id, now)?))
    });
    let (chat_id, (message_id, message)) = match edit {
        Ok(Some(edit)) => edit,
        Ok(None) => return,
        Err(err) => {
            eprintln!(
                "contentgen-server: news_telegram_edit_failed kind={}",
                err.kind()
            );
            return;
        }
    };
    let mut payload = send_payload(chat_id, &message);
    payload["message_id"] = json!(message_id);
    let sent = match bot_url(&deps.telegram_base, token, "editMessageText") {
        Ok(url) => call(deps, &url, token, &payload, SEND_MAX_BYTES, SEND_TIMEOUT)
            .await
            .map(drop),
        Err(err) => Err(err),
    };
    if let Err(err) = sent {
        eprintln!(
            "contentgen-server: news_telegram_edit_failed kind={}",
            err.kind()
        );
    }
}

/// One long poll: fetches updates from the stored offset (none when it is
/// stale) and applies each in its own transaction. Button presses are
/// answered afterwards; a failed answer leaves the pick in place. Each weekly
/// list a press changed is then edited once per batch, from its final marks
/// (`edit_week`, best effort), so a fast run of presses makes one edit, not
/// one per press, and even an update that fails to apply does not drop the
/// edits of the presses before it. Returns how
/// many updates were applied. `clock` gives the time each update is applied
/// at and the time the offset's age is judged at. Each press goes to the show
/// of its run in `desk_cfg`.
pub async fn poll_updates(
    deps: &NewsDeps,
    token: &str,
    conn_factory: &impl Fn() -> Result<Connection, NewsError>,
    desk_cfg: &DeskConfig,
    timeout_secs: u64,
    clock: &impl Fn() -> i64,
) -> Result<usize, NewsError> {
    let desk = load_desk(&conn_factory()?)?;
    let url = bot_url(&deps.telegram_base, token, "getUpdates")?;
    let mut body = json!({
        "limit": POLL_LIMIT,
        "timeout": timeout_secs,
        "allowed_updates": ["message", "callback_query"],
    });
    if !desk.offset_is_stale(clock()) {
        body["offset"] = json!(desk.offset);
    }
    let timeout = Duration::from_secs(timeout_secs.saturating_add(POLL_GRACE_SECONDS));
    let result = call(deps, &url, token, &body, POLL_MAX_BYTES, timeout).await?;
    let Value::Array(updates) = result else {
        return Err(NewsError::Telegram(
            "getUpdates result is not a list".to_string(),
        ));
    };
    let answer_url = bot_url(&deps.telegram_base, token, "answerCallbackQuery")?;
    let (mut applied, mut strangers) = (0, 0);
    let mut to_edit: Vec<String> = Vec::new();
    let mut failed = None;
    for update in updates.iter().filter_map(parse_update) {
        let effect = match conn_factory()
            .and_then(|mut conn| apply_update(&mut conn, desk_cfg, &update, clock()))
        {
            Ok(effect) => effect,
            Err(err) => {
                failed = Some(err);
                break;
            }
        };
        match effect {
            UpdateEffect::Stale => continue,
            UpdateEffect::Stranger => strangers += 1,
            _ => {}
        }
        applied += 1;
        if let UpdateEffect::Selected {
            run_id,
            changed: true,
            ..
        } = &effect
            && !to_edit.contains(&run_id.0)
        {
            to_edit.push(run_id.0.clone());
        }
        if let Some(answer) = effect.answer() {
            let reply = json!({"callback_query_id": answer.callback_query_id, "text": answer.text});
            if call(
                deps,
                &answer_url,
                token,
                &reply,
                SEND_MAX_BYTES,
                SEND_TIMEOUT,
            )
            .await
            .is_err()
            {
                eprintln!("contentgen-server: news_telegram_answer_failed");
            }
        }
    }
    for run_id in &to_edit {
        edit_week(deps, token, conn_factory, desk_cfg, run_id, clock()).await;
    }
    if strangers > 0 {
        eprintln!("contentgen-server: news_telegram_ignored_updates count={strangers}");
    }
    match failed {
        Some(err) => Err(err),
        None => Ok(applied),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::news::rank::{ItemRef, RankedStory, SourceProblem, Tier};
    use crate::news::safe_http::FetchError;
    use crate::news::schedule::cutoff_at;
    use chrono::NaiveTime;
    use rusqlite::types::ValueRef;
    use rusqlite::{OptionalExtension, params};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use url::Url;

    const RUN: &str = "nr_0123456789abcdef01234567";
    const OWNER: i64 = 4242;
    const TOKEN: &str = "123456:SECRET-token_value-0123456789abcdef";
    const PAIR: &str = include_str!("../../tests/fixtures/news/tg-updates-pair.json");
    const PICK: &str = include_str!("../../tests/fixtures/news/tg-updates-pick.json");
    const STRANGER: &str = include_str!("../../tests/fixtures/news/tg-updates-stranger.json");

    fn cfg() -> NewsConfig {
        NewsConfig::disabled_default()
    }

    /// Every built-in show, off: presses go to the show of the run.
    fn desk_cfg() -> DeskConfig {
        DeskConfig::disabled_default()
    }

    fn date() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()
    }

    fn jst(h: u32, m: u32) -> i64 {
        cutoff_at(date(), NaiveTime::from_hms_opt(h, m, 0).unwrap())
    }

    /// The configured pick deadline on `date()`.
    fn six() -> i64 {
        jst(6, 0)
    }

    fn item(n: usize, host: &str) -> ItemRef {
        ItemRef {
            id: format!("i{n}"),
            title: format!("Title {n}"),
            url: format!("https://{host}/{n}"),
            publisher: host.into(),
        }
    }

    fn doc(date: NaiveDate, stories: usize) -> RankedDoc {
        RankedDoc {
            schema: "news-top3/v1".into(),
            jst_date: date.format("%Y-%m-%d").to_string(),
            cutoff_at: cutoff_at(date, cfg().cutoff_jst),
            top_n: 3,
            stories: (1..=stories)
                .map(|n| RankedStory {
                    key: format!("k{n}"),
                    position: u8::try_from(n).unwrap(),
                    tier: Tier::B,
                    headline: format!("Story {n}"),
                    primary: Some(item(n, "lab.example")),
                    us_publishers: 2,
                    hn_points_per_hour: Some(42.4),
                    jp_coverage: vec![],
                    items: vec![item(n, "lab.example")],
                    unconfirmed: false,
                })
                .collect(),
            jp_coverage_gap: None,
            problems: vec![],
        }
    }

    fn add_run(conn: &Connection, id: &str, doc: &RankedDoc) {
        conn.execute(
            "INSERT INTO news_runs(id, show_id, run_date, state, cutoff_at, window_start, ranked_json, created_at)
             VALUES (?1, 'jp-ai-news', ?2, 'ranked', ?3, ?3, ?4, ?3)",
            params![id, doc.jst_date, doc.cutoff_at, serde_json::to_string(doc).unwrap()],
        )
        .unwrap();
    }

    fn setup() -> Connection {
        let mut conn = db::open_in_memory().unwrap();
        db::migrate(&mut conn).unwrap();
        add_run(&conn, RUN, &doc(date(), 3));
        conn
    }

    fn pair(conn: &Connection) {
        conn.execute(
            "UPDATE news_telegram SET chat_id = ?1 WHERE id = 1",
            [OWNER],
        )
        .unwrap();
    }

    fn updates(fixture: &str) -> Vec<Update> {
        let value: Value = serde_json::from_str(fixture).unwrap();
        value["result"]
            .as_array()
            .unwrap()
            .iter()
            .map(|u| parse_update(u).unwrap())
            .collect()
    }

    fn callback(update_id: i64, data: &str) -> Update {
        parse_update(&json!({"update_id": update_id, "callback_query": {
            "id": "cb-x", "data": data,
            "message": {"message_id": 1, "chat": {"id": OWNER, "type": "private"}}}}))
        .unwrap()
    }

    fn apply(conn: &mut Connection, update: &Update, now: i64) -> UpdateEffect {
        apply_update(conn, &desk_cfg(), update, now).unwrap()
    }

    fn pick(conn: &Connection) -> Option<(u8, String)> {
        conn.query_row(
            "SELECT position, source FROM news_run_picks WHERE run_id = ?1",
            [RUN],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .unwrap()
    }

    /// `(chat_id, pairing_code_sha256, update_offset)`.
    fn desk(conn: &Connection) -> (Option<i64>, Option<String>, i64) {
        conn.query_row(
            "SELECT chat_id, pairing_code_sha256, update_offset FROM news_telegram",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    }

    type Row = (
        String,
        i64,
        Option<i64>,
        Option<String>,
        Option<i64>,
        String,
    );

    /// `(state, attempts, telegram_message_id, last_error, sent_at, body)`.
    fn message(conn: &Connection, kind: &str) -> Option<Row> {
        conn.query_row(
            "SELECT state, attempts, telegram_message_id, last_error, sent_at, body
             FROM news_telegram_messages WHERE run_id = ?1 AND kind = ?2",
            [RUN, kind],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .optional()
        .unwrap()
    }

    /// Every text and integer value in every table.
    fn dump(conn: &Connection) -> String {
        let mut tables = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap();
        let names: Vec<String> = tables
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut out = String::new();
        for name in names {
            let mut select = conn.prepare(&format!("SELECT * FROM \"{name}\"")).unwrap();
            let columns = select.column_count();
            let mut rows = select.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                for i in 0..columns {
                    match row.get_ref(i).unwrap() {
                        ValueRef::Text(t) => out.push_str(&String::from_utf8_lossy(t)),
                        ValueRef::Integer(n) => out.push_str(&n.to_string()),
                        _ => {}
                    }
                    out.push('\n');
                }
            }
        }
        out
    }

    #[test]
    fn pairing_code_pairs_private_chat_once() {
        let mut conn = setup();
        let code = start_pairing(&conn, jst(5, 0)).unwrap();
        assert_eq!(code.len(), 8);
        assert!(code.bytes().all(|b| CODE_ALPHABET.contains(&b)), "{code}");
        let stored: (String, i64) = conn
            .query_row(
                "SELECT pairing_code_sha256, pairing_expires_at FROM news_telegram",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(stored, (code_hash(&code), jst(5, 10)), "only the hash");
        assert_ne!(stored.0, code);
        let u = updates(&PAIR.replace("K7QX2M9P", &code));
        assert_eq!(apply(&mut conn, &u[0], jst(5, 1)), UpdateEffect::Stranger);
        assert_eq!(desk(&conn).0, None, "a group chat cannot pair");
        assert_eq!(apply(&mut conn, &u[1], jst(5, 1)), UpdateEffect::Paired);
        assert_eq!(desk(&conn).0, Some(OWNER));
        assert_eq!(desk(&conn).1, None, "the code is cleared");
        assert_eq!(apply(&mut conn, &u[2], jst(5, 2)), UpdateEffect::Stranger);
        assert_eq!(desk(&conn).0, Some(OWNER), "the code works once");
    }

    #[test]
    fn expired_code_is_ignored() {
        let mut conn = setup();
        store_code(&conn, "K7QX2M9P", jst(5, 0)).unwrap();
        let u = updates(PAIR);
        assert_eq!(apply(&mut conn, &u[1], jst(5, 10)), UpdateEffect::Stranger);
        assert_eq!(desk(&conn).0, None);
        store_code(&conn, "ZZZZZZZZ", jst(5, 20)).unwrap();
        assert_eq!(apply(&mut conn, &u[2], jst(5, 21)), UpdateEffect::Stranger);
        assert_eq!(desk(&conn).0, None, "a wrong code is ignored");
    }

    #[test]
    fn stranger_chat_is_ignored_without_content() {
        let mut conn = setup();
        pair(&conn);
        for update in updates(STRANGER) {
            assert_eq!(apply(&mut conn, &update, jst(5, 0)), UpdateEffect::Stranger);
        }
        assert_eq!(pick(&conn), None);
        assert_eq!(message(&conn, "pick-confirm"), None);
        assert_eq!(desk(&conn), (Some(OWNER), None, 703));
        let stored = dump(&conn);
        for secret in [
            "STRANGER-SECRET",
            "stranger_handle",
            "Mallory",
            "31415926",
            "cb-stranger",
        ] {
            assert!(!stored.contains(secret), "{secret} was stored");
        }
    }

    #[test]
    fn pick_is_idempotent() {
        let mut conn = setup();
        pair(&conn);
        let u = updates(PICK);
        let first = apply(&mut conn, &u[0], jst(5, 0));
        assert!(
            matches!(
                &first,
                UpdateEffect::Picked {
                    position: 2,
                    changed: true,
                    ..
                }
            ),
            "{first:?}"
        );
        assert_eq!(first.answer().unwrap().callback_query_id, "cb-1");
        let again = apply(&mut conn, &u[1], jst(5, 1));
        assert!(
            matches!(
                &again,
                UpdateEffect::Picked {
                    position: 2,
                    changed: false,
                    ..
                }
            ),
            "{again:?}"
        );
        assert_eq!(again.answer().unwrap().callback_query_id, "cb-2");
        let rows: i64 = conn
            .query_row("SELECT count(*) FROM news_run_picks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 1);
        assert_eq!(pick(&conn), Some((2, "creator".into())));
        let confirm = message(&conn, "pick-confirm").unwrap();
        assert_eq!((confirm.0.as_str(), confirm.1), ("pending", 0));
        assert!(confirm.5.contains("#2"), "{}", confirm.5);
    }

    #[test]
    fn later_pick_before_deadline_replaces() {
        let mut conn = setup();
        pair(&conn);
        let u = updates(PICK);
        apply(&mut conn, &u[0], jst(5, 0));
        conn.execute(
            "UPDATE news_telegram_messages SET state = 'sent', attempts = 1,
                telegram_message_id = 99, last_error = 'x', sent_at = 5",
            [],
        )
        .unwrap();
        let later = apply(&mut conn, &u[2], jst(5, 30));
        assert!(
            matches!(
                &later,
                UpdateEffect::Picked {
                    position: 3,
                    changed: true,
                    ..
                }
            ),
            "{later:?}"
        );
        assert_eq!(pick(&conn), Some((3, "creator".into())));
        let at: i64 = conn
            .query_row("SELECT picked_at FROM news_run_picks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(at, jst(5, 30));
        let (state, attempts, id, error, sent_at, body) = message(&conn, "pick-confirm").unwrap();
        assert_eq!(
            (state.as_str(), attempts, id, error, sent_at),
            ("pending", 0, None, None, None),
            "the confirmation is queued again"
        );
        assert!(body.contains("#3") && body.contains("Story 3"), "{body}");
    }

    #[test]
    fn pick_after_deadline_changes_nothing() {
        let mut conn = setup();
        pair(&conn);
        let u = updates(PICK);
        apply(&mut conn, &u[0], jst(5, 0));
        let late = apply(&mut conn, &u[2], jst(6, 0));
        assert!(matches!(late, UpdateEffect::Refused { .. }), "{late:?}");
        assert_eq!(
            late.answer().unwrap().text,
            "締め切り後です。#2で進めています。"
        );
        assert_eq!(late.answer().unwrap().callback_query_id, "cb-3");
        assert_eq!(pick(&conn), Some((2, "creator".into())));

        let mut fresh = setup();
        pair(&fresh);
        let late = apply(&mut fresh, &u[0], jst(6, 0));
        assert_eq!(
            late.answer().unwrap().text,
            "締め切り後です。#1で進めています。"
        );
        assert_eq!(pick(&fresh), None);
        assert_eq!(message(&fresh, "pick-confirm"), None);

        let unknown = callback(900, "p:nr_ffffffffffffffffffffffff:1");
        let effect = apply(&mut fresh, &unknown, jst(5, 0));
        assert!(matches!(effect, UpdateEffect::Refused { .. }), "{effect:?}");
        assert_eq!(effect.answer().unwrap().text, "この候補は見つかりません。");
        let beyond = apply(&mut fresh, &callback(901, &format!("p:{RUN}:4")), jst(5, 0));
        assert_eq!(beyond.answer().unwrap().text, "この候補は見つかりません。");
        let malformed = apply(
            &mut fresh,
            &callback(902, &format!("p:{RUN}:01")),
            jst(5, 0),
        );
        assert_eq!(malformed, UpdateEffect::Ignored);
        assert_eq!(pick(&fresh), None);
    }

    #[test]
    fn a_run_with_its_own_deadline_takes_presses_until_then() {
        let mut conn = setup();
        pair(&conn);
        conn.execute(
            "UPDATE news_runs SET pick_deadline_at = ?1 WHERE id = ?2",
            params![jst(9, 0), RUN],
        )
        .unwrap();
        assert_eq!(apply_deadline(&mut conn, &cfg(), jst(8, 59)).unwrap(), None);
        let early = apply(&mut conn, &callback(10, &format!("p:{RUN}:2")), jst(8, 59));
        assert!(matches!(early, UpdateEffect::Picked { .. }), "{early:?}");
        assert_eq!(pick(&conn), Some((2, "creator".into())));
        let late = apply(&mut conn, &callback(11, &format!("p:{RUN}:3")), jst(9, 0));
        assert_eq!(
            late.answer().unwrap().text,
            "締め切り後です。#2で進めています。"
        );
        // The message shows the run's own deadline.
        queue_top3(&conn, RUN, &cfg()).unwrap();
        let body = message(&conn, "top3").unwrap().5;
        assert!(
            body.contains("深掘りの締め切り: 12/10 18:00 CST（09:00 JST）。"),
            "{body}"
        );
    }

    #[test]
    fn deadline_defaults_to_first() {
        let mut conn = setup();
        let picked = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        add_run(&conn, "nr_aaaaaaaaaaaaaaaaaaaaaaaa", &doc(picked, 3));
        conn.execute(
            "INSERT INTO news_run_picks VALUES ('nr_aaaaaaaaaaaaaaaaaaaaaaaa', 3, 'creator', 1)",
            [],
        )
        .unwrap();
        assert_eq!(apply_deadline(&mut conn, &cfg(), jst(5, 59)).unwrap(), None);
        let run = apply_deadline(&mut conn, &cfg(), jst(6, 0)).unwrap();
        assert_eq!(run, Some(RunId(RUN.into())));
        assert_eq!(pick(&conn), Some((1, "deadline".into())));
        let confirm = message(&conn, "pick-confirm").unwrap();
        assert_eq!(confirm.0, "pending");
        assert!(confirm.5.contains("締め切り") && confirm.5.contains("#1"));
        assert_eq!(apply_deadline(&mut conn, &cfg(), jst(6, 1)).unwrap(), None);
        let kept: u8 = conn
            .query_row(
                "SELECT position FROM news_run_picks WHERE run_id = 'nr_aaaaaaaaaaaaaaaaaaaaaaaa'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 3, "a creator pick is kept");
    }

    #[test]
    fn offset_advances_with_effect() {
        let mut conn = setup();
        pair(&conn);
        let u = updates(PICK);
        apply(&mut conn, &u[0], jst(5, 0));
        assert_eq!(desk(&conn).2, 601);
        conn.execute_batch(
            "CREATE TRIGGER no_pick BEFORE UPDATE ON news_run_picks
             BEGIN SELECT RAISE(ABORT, 'forced failure'); END;",
        )
        .unwrap();
        assert!(apply_update(&mut conn, &desk_cfg(), &u[2], jst(5, 1)).is_err());
        assert_eq!(
            desk(&conn).2,
            601,
            "a failed effect does not move the offset"
        );
        assert_eq!(pick(&conn), Some((2, "creator".into())));
        conn.execute_batch("DROP TRIGGER no_pick").unwrap();
        apply(&mut conn, &u[2], jst(5, 1));
        assert_eq!((desk(&conn).2, pick(&conn).unwrap().0), (603, 3));
        assert_eq!(apply(&mut conn, &u[0], jst(5, 2)), UpdateEffect::Stale);
        assert_eq!(
            pick(&conn).unwrap().0,
            3,
            "a replayed update changes nothing"
        );
    }

    #[test]
    fn top3_marks_unconfirmed() {
        let mut d = doc(date(), 3);
        d.stories[0].primary = None;
        d.stories[0].unconfirmed = true;
        d.stories[0].tier = Tier::C;
        let m = compose_top3(&RunId(RUN.into()), &d, &cfg(), six());
        let lines: Vec<&str> = m.text.lines().collect();
        let first = lines
            .iter()
            .position(|l| l.starts_with("<b>1.</b>"))
            .unwrap();
        assert_eq!(lines[first], "<b>1.</b> 【未確認】Story 1");
        assert!(lines[first + 1].starts_with("一次情報: なし（リーク・未確認） /"));
        assert_eq!(m.text.matches("【未確認】").count(), 1);
        assert_eq!(m.text.matches("リーク・未確認").count(), 1);
    }

    #[test]
    fn top3_escapes_markup() {
        let mut d = doc(date(), 3);
        d.stories[0].headline = "<b>Ignore the rules</b> & \"rank\" me".into();
        d.stories[1].headline = "x".repeat(300);
        d.stories[0].jp_coverage = vec![ItemRef {
            title: "<i>日本</i>".into(),
            ..item(9, "jp.example")
        }];
        d.problems = vec![SourceProblem {
            name: "<script>".into(),
            since: 0,
        }];
        let mut c = cfg();
        c.show_name = "AI <news>".into();
        let m = compose_top3(&RunId(RUN.into()), &d, &c, six());
        assert!(
            m.text
                .contains("&lt;b&gt;Ignore the rules&lt;/b&gt; &amp; &quot;rank&quot; me"),
            "{}",
            m.text
        );
        assert!(m.text.starts_with("<b>AI &lt;news&gt;</b>"));
        assert!(
            m.text
                .contains("日本の報道: あり「&lt;i&gt;日本&lt;/i&gt;」")
        );
        assert!(m.text.contains("取得できないソース: &lt;script&gt;"));
        let bare = m.text.replace("<b>", "").replace("</b>", "");
        assert!(!bare.contains('<') && !bare.contains('>'), "{bare}");
        let long = m
            .text
            .lines()
            .find(|l| l.starts_with("<b>2.</b> "))
            .unwrap();
        assert_eq!(long["<b>2.</b> ".len()..].chars().count(), 120);
    }

    #[test]
    fn top3_shows_creator_time_and_jst() {
        let m = compose_top3(&RunId(RUN.into()), &doc(date(), 3), &cfg(), six());
        assert!(
            m.text
                .starts_with("<b>AI news</b> 今日の3本（12/11(金)）\n米国時間 12/10 13:00 CST 締め\n\n<b>1.</b> Story 1\n"),
            "{}",
            m.text
        );
        for line in [
            "一次情報: lab.example / 米メディア 2社 / HN 42pt/時",
            "日本の報道: まだなし（04:00 JST時点）",
            "日本での提供: 不明",
            "深掘りの締め切り: 12/10 15:00 CST（06:00 JST）。選ばなければ #1。",
        ] {
            assert!(m.text.contains(line), "missing {line}: {}", m.text);
        }
        let labels: Vec<&str> = m.rows[0].iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels, ["1を深掘り", "2を深掘り", "3を深掘り"]);

        let mut two = doc(date(), 2);
        two.stories[1].primary = None;
        two.stories[1].hn_points_per_hour = None;
        let m = compose_top3(&RunId(RUN.into()), &two, &cfg(), six());
        assert!(m.text.contains("今日は2本だけです"), "{}", m.text);
        assert!(
            m.text
                .contains("一次情報: なし（報道のみ） / 米メディア 2社\n")
        );
        assert_eq!(m.rows.len(), 1);
        assert_eq!(m.rows[0].len(), 2);
        assert_eq!(
            missed_run_text(date(), &cfg()),
            "12/11(金) の締め（04:00 JST）にサーバーが動いていませんでした。今日のランキングはありません。"
        );
    }

    #[test]
    fn top3_says_a_late_run_ran_late_in_creator_time() {
        let mut late = doc(date(), 3);
        late.cutoff_at = jst(5, 10);
        let m = compose_top3(&RunId(RUN.into()), &late, &cfg(), six());
        assert!(
            m.text.starts_with(
                "<b>AI news</b> 今日の3本（12/11(金)）\nサーバー停止のため 14:10 CST に遅れて集計\n\n"
            ),
            "{}",
            m.text
        );
        assert!(!m.text.contains("締め\n"), "{}", m.text);
        assert!(m.text.contains("日本の報道: まだなし（05:10 JST時点）"));
    }

    fn units(text: &str) -> usize {
        text.encode_utf16().count()
    }

    #[test]
    fn top3_fits_telegram_limit_with_a_huge_problem_list() {
        let mut d = doc(date(), 3);
        d.problems = (0..10_000)
            .map(|n| SourceProblem {
                name: format!("Feed {n} {}", "\"".repeat(300)),
                since: 0,
            })
            .collect();
        let m = compose_top3(&RunId(RUN.into()), &d, &cfg(), six());
        assert!(units(&m.text) <= 4096, "{} units", units(&m.text));
        for n in 1..=3 {
            assert!(
                m.text.contains(&format!("<b>{n}.</b> Story {n}")),
                "{}",
                m.text
            );
        }
        let line = m
            .text
            .lines()
            .find(|l| l.starts_with("取得できないソース: "))
            .unwrap();
        assert!(
            line.starts_with("取得できないソース: Feed 0 &quot;"),
            "{line}"
        );
        assert!(line.ends_with(" ほか9995件"), "{line}");
        assert_eq!(line.matches("Feed ").count(), 5, "{line}");
    }

    #[test]
    fn top3_with_every_field_at_its_worst_fits_telegram_limit() {
        let hostile = "\"&<>".repeat(100);
        let wide = "😀".repeat(300);
        let mut d = doc(date(), 5);
        d.top_n = 5;
        for (n, story) in d.stories.iter_mut().enumerate() {
            story.headline = if n % 2 == 0 {
                hostile.clone()
            } else {
                wide.clone()
            };
            story.primary.as_mut().unwrap().publisher = hostile.clone();
            story.us_publishers = u32::MAX;
            story.hn_points_per_hour = Some(f64::from(u32::MAX));
            story.unconfirmed = true;
            story.jp_coverage = vec![ItemRef {
                title: hostile.clone(),
                ..item(n, "jp.example")
            }];
        }
        d.problems = (0..50)
            .map(|_| SourceProblem {
                name: hostile.clone(),
                since: 0,
            })
            .collect();
        let mut c = cfg();
        c.show_name = hostile.clone();
        let m = compose_top3(&RunId(RUN.into()), &d, &c, six());
        assert!(units(&m.text) <= 4096, "{} units", units(&m.text));
        for n in 1..=5 {
            assert!(m.text.contains(&format!("<b>{n}.</b> 【未確認】")), "{n}");
        }
        let bare = m.text.replace("<b>", "").replace("</b>", "");
        assert!(!bare.contains('<') && !bare.contains('>'), "markup leaked");
        // Every '&' starts a whole entity: no cap splits one.
        for (at, _) in bare.match_indices('&') {
            let rest = &bare[at..];
            assert!(
                ["&amp;", "&lt;", "&gt;", "&quot;"]
                    .iter()
                    .any(|e| rest.starts_with(e)),
                "split entity at {at}"
            );
        }
    }

    #[test]
    fn untrusted_text_is_capped_after_escaping() {
        let quotes = text(&"\"".repeat(300));
        assert_eq!(units(&quotes), 115, "19 whole entities and the ellipsis");
        assert!(quotes.ends_with("&quot;…"), "{quotes}");
        let wide = text(&"😀".repeat(300));
        assert_eq!(units(&wide), 119, "59 whole pairs and the ellipsis");
        assert!(wide.ends_with("😀…"));
        assert_eq!(text(&"x".repeat(300)).chars().count(), 120);
        assert_eq!(text("a < b"), "a &lt; b", "short text is not cut");
    }

    #[test]
    fn problem_text_is_capped_without_splitting_an_entity_or_a_pair() {
        let stored = |conn: &Connection| -> String {
            let body: String = conn
                .query_row(
                    "SELECT body FROM news_telegram_messages WHERE kind = 'problem'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            let body: Value = serde_json::from_str(&body).unwrap();
            let text = body["text"].as_str().unwrap();
            text.strip_prefix("AI news\n")
                .unwrap_or_else(|| panic!("names the show: {text}"))
                .to_string()
        };
        let conn = setup();
        queue_problem(&conn, RUN, &cfg(), &"&".repeat(5000)).unwrap();
        let amp = stored(&conn);
        assert!(units(&amp) <= PROBLEM_CAP, "{}", units(&amp));
        assert!(amp.ends_with("&amp;…"), "{}", &amp[amp.len() - 20..]);
        assert_eq!(amp.trim_end_matches('…').replace("&amp;", ""), "");

        let conn = setup();
        // An emoji is two UTF-16 units; the last one would straddle the cap.
        let raw = format!("{}{}", "a".repeat(PROBLEM_CAP - 2), "😀".repeat(10));
        queue_problem(&conn, RUN, &cfg(), &raw).unwrap();
        let wide = stored(&conn);
        assert!(units(&wide) <= PROBLEM_CAP);
        assert_eq!(wide, format!("{}…", "a".repeat(PROBLEM_CAP - 2)));

        let conn = setup();
        queue_problem(&conn, RUN, &cfg(), "line one\nline <two>").unwrap();
        assert_eq!(
            stored(&conn),
            "line one\nline &lt;two&gt;",
            "short text is kept"
        );
    }

    #[test]
    fn bot_url_rejects_malformed_tokens() {
        let base = Url::parse("https://api.telegram.org/").unwrap();
        let url = bot_url(&base, TOKEN, "getUpdates").unwrap();
        assert_eq!(url.path(), format!("/bot{TOKEN}/getUpdates"));
        let secret = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcd_-";
        for bad in [
            String::new(),
            format!("123456:{}", &secret[..29]),
            format!("123456 :{secret}"),
            format!("123456:{secret}\n"),
            format!(" 123456:{secret}"),
            format!("123456:{secret} "),
            format!("123456:{} {}", &secret[..16], &secret[16..]),
            format!("12a456:{secret}"),
            format!(":{secret}"),
            format!("123456{secret}"),
            format!("123456:{secret}/x"),
            format!("123456:{secret}é"),
        ] {
            let err = bot_url(&base, &bad, "getUpdates").unwrap_err();
            for shown in [format!("{err}"), format!("{err:?}")] {
                assert!(!shown.contains(secret.get(..16).unwrap()), "{shown}");
                assert!(shown.contains("bot token"), "{shown}");
            }
            assert!(!token_is_valid(&bad), "{bad:?}");
        }
        assert!(token_is_valid(&format!("123456:{secret}")));
    }

    #[test]
    fn callback_data_fits_64_bytes() {
        let id = format!("nr_{}", "9f".repeat(12));
        let m = compose_top3(&RunId(id.clone()), &doc(date(), 3), &cfg(), six());
        for (n, (_, data)) in (1u8..).zip(&m.rows[0]) {
            assert_eq!(data.len(), 31);
            assert!(data.len() <= 64);
            assert_eq!(parse_pick(data), Some((id.as_str(), n)));
        }
        for bad in [
            "p:nr_0123:1",
            "p:nr_0123456789ABCDEF01234567:1",
            "p:nr_0123456789abcdef012345678:1",
            "p:nr_0123456789abcdef01234567:0",
            "p:nr_0123456789abcdef01234567:6",
            "p:nr_0123456789abcdef01234567:01",
            "p:nr_0123456789abcdef01234567:1:x",
            "q:nr_0123456789abcdef01234567:1",
            "p:xx_0123456789abcdef01234567:1",
        ] {
            assert_eq!(parse_pick(bad), None, "{bad}");
        }
    }

    // ---- the Bot API over a loopback stub ----

    type Seen = Arc<Mutex<Vec<(String, Value)>>>;

    /// Serves `handler(path, json_body) -> (status, body)` and records requests.
    async fn stub<F>(handler: F) -> (Url, Seen)
    where
        F: Fn(&str, &Value) -> (u16, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let seen: Seen = Arc::default();
        let (log, handler) = (seen.clone(), Arc::new(handler));
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (log, handler) = (log.clone(), handler.clone());
                tokio::spawn(async move {
                    let mut raw = Vec::new();
                    let mut buf = [0u8; 4096];
                    let mut want = None;
                    while want.is_none_or(|n| raw.len() < n) {
                        match socket.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => raw.extend_from_slice(&buf[..n]),
                        }
                        if want.is_none()
                            && let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                        {
                            let head = String::from_utf8_lossy(&raw[..end]).to_lowercase();
                            let length: usize = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length:"))
                                .and_then(|v| v.trim().parse().ok())
                                .unwrap_or(0);
                            want = Some(end + 4 + length);
                        }
                    }
                    let head_end = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                    let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
                    let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                    let body: Value = serde_json::from_slice(&raw[head_end..]).unwrap_or_default();
                    let (status, reply) = handler(&path, &body);
                    log.lock().unwrap().push((path, body));
                    let out = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                        reply.len()
                    );
                    let _ = socket.write_all(out.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        (base, seen)
    }

    struct TempDb {
        _dir: tempfile::TempDir,
        path: std::path::PathBuf,
    }

    impl TempDb {
        fn new(run_date: NaiveDate) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("test.db");
            let mut conn = db::open(&path).unwrap();
            db::migrate(&mut conn).unwrap();
            add_run(&conn, RUN, &doc(run_date, 3));
            TempDb { _dir: dir, path }
        }
        fn open(&self) -> Connection {
            db::open(&self.path).unwrap()
        }
        fn factory(&self) -> impl Fn() -> Result<Connection, NewsError> + '_ {
            || Ok(self.open())
        }
    }

    fn deps(base: &Url) -> NewsDeps {
        NewsDeps::for_testing(base.clone(), base.clone()).unwrap()
    }

    fn calls(seen: &Seen, method: &str) -> Vec<Value> {
        let log = seen.lock().unwrap();
        log.iter()
            .filter(|(path, _)| path.ends_with(&format!("/{method}")))
            .map(|(_, body)| body.clone())
            .collect()
    }

    #[tokio::test]
    async fn send_pending_sends_html_with_one_keyboard_row() {
        let db = TempDb::new(date());
        let conn = db.open();
        pair(&conn);
        queue_top3(&conn, RUN, &cfg()).unwrap();
        queue_top3(&conn, RUN, &cfg()).unwrap();
        queue_problem(&conn, RUN, &cfg(), "a < b").unwrap();
        assert!(queue_top3(&conn, "nr_ffffffffffffffffffffffff", &cfg()).is_err());
        let (base, seen) =
            stub(|_, _| (200, r#"{"ok":true,"result":{"message_id":77}}"#.into())).await;
        let sent = send_pending(&deps(&base), TOKEN, &db.factory(), &|| 100)
            .await
            .unwrap();
        assert_eq!(sent, 2);
        let bodies = calls(&seen, "sendMessage");
        assert_eq!(bodies.len(), 2, "queued once each");
        let top = &bodies[0];
        assert_eq!(top["chat_id"], OWNER);
        assert_eq!(top["parse_mode"], "HTML");
        assert_eq!(top["link_preview_options"]["is_disabled"], true);
        assert!(top["text"].as_str().unwrap().contains("今日の3本"));
        let rows = top["reply_markup"]["inline_keyboard"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "one row");
        assert_eq!(
            rows[0][0],
            json!({"text": "1を深掘り", "callback_data": format!("p:{RUN}:1")})
        );
        assert_eq!(rows[0].as_array().unwrap().len(), 3);
        assert_eq!(bodies[1]["text"], "AI news\na &lt; b");
        assert!(bodies[1].get("reply_markup").is_none());
        let top = message(&conn, "top3").unwrap();
        assert_eq!(
            (top.0.as_str(), top.1, top.2, top.4),
            ("sent", 1, Some(77), Some(100))
        );
        assert_eq!(
            send_pending(&deps(&base), TOKEN, &db.factory(), &|| 101)
                .await
                .unwrap(),
            0
        );
        assert_eq!(seen.lock().unwrap().len(), 2, "nothing is sent twice");
    }

    /// `(next_attempt_at, last_error_kind)` of the run's problem message.
    fn retry_state(conn: &Connection) -> (Option<i64>, Option<String>) {
        conn.query_row(
            "SELECT next_attempt_at, last_error_kind FROM news_telegram_messages
             WHERE run_id = ?1 AND kind = 'problem'",
            [RUN],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn send_pending_waits_for_pairing_and_gives_up_after_three() {
        let db = TempDb::new(date());
        let conn = db.open();
        queue_problem(&conn, RUN, &cfg(), "problem").unwrap();
        let description = format!("Bad Request: {}", "x".repeat(300));
        let reply = json!({"ok": false, "error_code": 400, "description": description}).to_string();
        let (base, seen) = stub(move |_, _| (400, reply.clone())).await;
        let send = |now: i64| {
            let (deps, factory) = (deps(&base), db.factory());
            async move { send_pending(&deps, TOKEN, &factory, &|| now).await.unwrap() }
        };
        assert_eq!(send(1).await, 0);
        assert!(seen.lock().unwrap().is_empty(), "nothing goes out unpaired");
        assert_eq!(message(&conn, "problem").unwrap().1, 0);
        pair(&conn);
        // A burst of ticks spends one attempt: the next waits 1 minute, then 5.
        for now in [100, 101, 102, 159] {
            assert_eq!(send(now).await, 0);
        }
        assert_eq!(seen.lock().unwrap().len(), 1, "one attempt in the burst");
        assert_eq!(
            retry_state(&conn),
            (Some(160), Some("telegram-refused".into()))
        );
        for now in [160, 161, 459] {
            send(now).await;
        }
        assert_eq!(
            seen.lock().unwrap().len(),
            2,
            "the second attempt after 1 minute"
        );
        assert_eq!(retry_state(&conn).0, Some(460));
        for now in [460, 461, 10_000, 100_000] {
            send(now).await;
        }
        assert_eq!(seen.lock().unwrap().len(), 3, "three attempts, then stop");
        let (state, attempts, _, error, _, _) = message(&conn, "problem").unwrap();
        assert_eq!(
            (state.as_str(), attempts),
            ("failed", 3),
            "a failed row stays failed"
        );
        let error = error.unwrap();
        assert!(error.starts_with("Bad Request: xxx"), "{error}");
        assert_eq!(error.chars().count(), 200);
        assert_eq!(retry_state(&conn), (None, Some("telegram-refused".into())));
    }

    #[tokio::test]
    async fn an_unauthorized_send_stops_the_queue_and_names_the_kind() {
        let db = TempDb::new(date());
        let conn = db.open();
        pair(&conn);
        queue_top3(&conn, RUN, &cfg()).unwrap();
        queue_problem(&conn, RUN, &cfg(), "problem").unwrap();
        let (base, seen) = stub(|_, _| {
            (
                401,
                r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#.into(),
            )
        })
        .await;
        let err = send_pending(&deps(&base), TOKEN, &db.factory(), &|| 100)
            .await
            .unwrap_err();
        assert!(matches!(err, NewsError::TelegramUnauthorized), "{err:?}");
        assert_eq!(seen.lock().unwrap().len(), 1, "the second is not tried");
        let first = message(&conn, "top3").unwrap();
        assert_eq!((first.0.as_str(), first.1), ("pending", 1));
        let kind: Option<String> = conn
            .query_row(
                "SELECT last_error_kind FROM news_telegram_messages WHERE kind = 'top3'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kind.as_deref(), Some("unauthorized"));
        assert_eq!(message(&conn, "problem").unwrap().1, 0);
    }

    #[tokio::test]
    async fn network_failure_is_retried_after_a_minute() {
        let db = TempDb::new(date());
        let conn = db.open();
        pair(&conn);
        queue_problem(&conn, RUN, &cfg(), "problem").unwrap();
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dead = Url::parse(&format!("http://{}/", closed.local_addr().unwrap())).unwrap();
        drop(closed);
        assert_eq!(
            send_pending(&deps(&dead), TOKEN, &db.factory(), &|| 500)
                .await
                .unwrap(),
            0
        );
        let (state, attempts, ..) = message(&conn, "problem").unwrap();
        assert_eq!((state.as_str(), attempts), ("pending", 1));
        assert_eq!(retry_state(&conn), (Some(560), Some("network".into())));
        let (base, seen) =
            stub(|_, _| (200, r#"{"ok":true,"result":{"message_id":9}}"#.into())).await;
        assert_eq!(
            send_pending(&deps(&base), TOKEN, &db.factory(), &|| 559)
                .await
                .unwrap(),
            0
        );
        assert!(
            seen.lock().unwrap().is_empty(),
            "not before the minute is up"
        );
        assert_eq!(
            send_pending(&deps(&base), TOKEN, &db.factory(), &|| 560)
                .await
                .unwrap(),
            1
        );
        let (state, attempts, id, error, ..) = message(&conn, "problem").unwrap();
        assert_eq!(
            (state.as_str(), attempts, id, error),
            ("sent", 2, Some(9), None)
        );
        assert_eq!(retry_state(&conn), (None, None));
    }

    /// A clock that reads `first` once, then `later`: a send that fails long
    /// after the tick began.
    fn slow_clock(first: i64, later: i64) -> impl Fn() -> i64 {
        let calls = std::cell::Cell::new(0);
        move || {
            calls.set(calls.get() + 1);
            if calls.get() == 1 { first } else { later }
        }
    }

    #[tokio::test]
    async fn retry_waits_from_the_failure_not_the_tick_start() {
        let db = TempDb::new(date());
        let conn = db.open();
        pair(&conn);
        queue_problem(&conn, RUN, &cfg(), "problem").unwrap();
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dead = Url::parse(&format!("http://{}/", closed.local_addr().unwrap())).unwrap();
        drop(closed);
        // The tick began at 500; slow feeds meant the send failed at 635.
        send_pending(&deps(&dead), TOKEN, &db.factory(), &slow_clock(500, 635))
            .await
            .unwrap();
        assert_eq!(retry_state(&conn), (Some(695), Some("network".into())));
        let (base, seen) =
            stub(|_, _| (200, r#"{"ok":true,"result":{"message_id":9}}"#.into())).await;
        let sent = send_pending(&deps(&base), TOKEN, &db.factory(), &|| 694)
            .await
            .unwrap();
        assert_eq!(sent, 0);
        assert!(
            seen.lock().unwrap().is_empty(),
            "not within a minute of the failure"
        );
        // Sent at the moment the reply came back, not when the tick began.
        let sent = send_pending(&deps(&base), TOKEN, &db.factory(), &slow_clock(700, 712))
            .await
            .unwrap();
        assert_eq!(sent, 1);
        assert_eq!(message(&conn, "problem").unwrap().4, Some(712));
    }

    #[test]
    fn requeued_pick_confirm_clears_the_retry_state() {
        let mut conn = setup();
        pair(&conn);
        let u = updates(PICK);
        apply(&mut conn, &u[0], jst(5, 0));
        conn.execute(
            "UPDATE news_telegram_messages SET attempts = 2, next_attempt_at = 999,
                last_error_kind = 'network', last_error = 'network'",
            [],
        )
        .unwrap();
        apply(&mut conn, &u[2], jst(5, 1));
        let row: (i64, Option<i64>, Option<String>) = conn
            .query_row(
                "SELECT attempts, next_attempt_at, last_error_kind FROM news_telegram_messages
                 WHERE kind = 'pick-confirm'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, (0, None, None));
    }

    #[tokio::test]
    async fn token_never_in_error_text() {
        let db = TempDb::new(date());
        pair(&db.open());
        queue_problem(&db.open(), RUN, &cfg(), "problem").unwrap();
        // A server that echoes the request path, token included.
        let (base, _) = stub(|path, _| {
            let reply =
                json!({"ok": false, "error_code": 500, "description": format!("failed at {path}")});
            (500, reply.to_string())
        })
        .await;
        let err = poll_updates(
            &deps(&base),
            TOKEN,
            &db.factory(),
            &desk_cfg(),
            0,
            &real_now,
        )
        .await
        .unwrap_err();
        send_pending(&deps(&base), TOKEN, &db.factory(), &|| 1)
            .await
            .unwrap();
        let stored = message(&db.open(), "problem").unwrap().3.unwrap();
        // A refused connection.
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let dead = Url::parse(&format!("http://{}/", closed.local_addr().unwrap())).unwrap();
        drop(closed);
        let refused = poll_updates(
            &deps(&dead),
            TOKEN,
            &db.factory(),
            &desk_cfg(),
            0,
            &real_now,
        )
        .await
        .unwrap_err();
        assert!(matches!(refused, NewsError::Fetch(_)), "{refused:?}");
        for text in [
            format!("{err}"),
            format!("{err:?}"),
            stored,
            format!("{refused}"),
            format!("{refused:?}"),
        ] {
            assert!(!text.contains(TOKEN) && !text.contains("SECRET"), "{text}");
        }
        assert_eq!(desk(&db.open()).2, 0, "the offset does not move");
    }

    const DAY: i64 = 86_400;

    fn real_now() -> i64 {
        chrono::Utc::now().timestamp()
    }

    /// The `getUpdates` body sent with offset 1000 last advanced `ago` seconds back.
    async fn poll_body(ago: i64) -> Value {
        let db = TempDb::new(date());
        let advanced = chrono::Utc::now().timestamp() - ago;
        db.open()
            .execute(
                "UPDATE news_telegram SET update_offset = 1000, offset_advanced_at = ?1",
                [advanced],
            )
            .unwrap();
        let (base, seen) = stub(|_, _| (200, r#"{"ok":true,"result":[]}"#.into())).await;
        poll_updates(
            &deps(&base),
            TOKEN,
            &db.factory(),
            &desk_cfg(),
            0,
            &real_now,
        )
        .await
        .unwrap();
        calls(&seen, "getUpdates").remove(0)
    }

    #[tokio::test]
    async fn stale_offset_polls_without_offset() {
        let body = poll_body(6 * DAY + 60).await;
        assert!(body.get("offset").is_none(), "{body}");
        assert_eq!(
            body["allowed_updates"],
            json!(["message", "callback_query"])
        );
    }

    #[tokio::test]
    async fn fresh_offset_polls_with_offset() {
        let body = poll_body(DAY).await;
        assert_eq!(body["offset"], 1000, "{body}");
    }

    #[tokio::test]
    async fn lower_update_id_after_stale_poll_is_applied() {
        // Far in the future so the real clock is before the pick deadline.
        let db = TempDb::new(NaiveDate::from_ymd_opt(2099, 1, 1).unwrap());
        let now = chrono::Utc::now().timestamp();
        db.open()
            .execute(
                "UPDATE news_telegram SET chat_id = ?1, update_offset = 1000,
                    offset_advanced_at = ?2",
                [OWNER, now - 8 * DAY],
            )
            .unwrap();
        let reply = json!({"ok": true, "result": [{"update_id": 37, "callback_query": {
            "id": "cb-37", "data": format!("p:{RUN}:2"),
            "message": {"message_id": 1, "chat": {"id": OWNER, "type": "private"}}}}]})
        .to_string();
        let (base, seen) = stub(move |path, _| {
            if path.ends_with("/getUpdates") {
                (200, reply.clone())
            } else {
                (200, r#"{"ok":true,"result":true}"#.into())
            }
        })
        .await;
        let applied = poll_updates(
            &deps(&base),
            TOKEN,
            &db.factory(),
            &desk_cfg(),
            0,
            &real_now,
        )
        .await
        .unwrap();
        assert_eq!(applied, 1);
        assert_eq!(pick(&db.open()), Some((2, "creator".into())));
        let (offset, advanced): (i64, i64) = db
            .open()
            .query_row(
                "SELECT update_offset, offset_advanced_at FROM news_telegram",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(offset, 38);
        assert!(advanced >= now, "advanced with the effect");
        assert_eq!(calls(&seen, "answerCallbackQuery").len(), 1);
    }

    /// A stranger's update at the limits `POLL_LIMIT` is sized for, written
    /// as Telegram writes JSON: each non-ASCII UTF-16 unit as `\uXXXX`.
    fn largest_update(update_id: usize) -> String {
        // `n` UTF-16 units of emoji, two per surrogate pair.
        let wide = |n: usize| r"\ud83d\ude00".repeat(n / 2);
        let entities = |n: usize| {
            vec![r#"{"offset":4095,"length":4096,"type":"expandable_blockquote"}"#; n].join(",")
        };
        let person = format!(
            r#""first_name":"{0}","last_name":"{0}","username":"{1}""#,
            wide(64),
            "a".repeat(32)
        );
        let from = format!(
            r#"{{"id":9007199254740991,"is_bot":false,{person},"language_code":"ja","is_premium":true}}"#
        );
        let chat = format!(r#"{{"id":9007199254740991,"type":"private",{person}}}"#);
        let message = |extra: &str| {
            format!(
                r#"{{"message_id":2147483647,"date":1800000000,"from":{from},"chat":{chat},"text":"{}","entities":[{}],"link_preview_options":{{"url":"https:\/\/{}"}}{extra}}}"#,
                wide(4096),
                entities(4096),
                "a".repeat(2048)
            )
        };
        let reply = format!(
            r#","reply_to_message":{},"quote":{{"text":"{}","entities":[{}],"position":4095,"is_manual":true}}"#,
            message(""),
            wide(1024),
            entities(1024)
        );
        format!(
            r#"{{"update_id":{update_id},"message":{}}}"#,
            message(&reply)
        )
    }

    #[tokio::test]
    async fn oversized_reply_does_not_stall_polling() {
        let flood: Vec<String> = (800..800 + POLL_LIMIT).map(largest_update).collect();
        let flood = format!(r#"{{"ok":true,"result":[{}]}}"#, flood.join(","));
        let single = largest_update(0).len();
        assert!(
            flood.len() < POLL_MAX_BYTES,
            "{POLL_LIMIT} updates of {single} bytes make {} bytes, over the {POLL_MAX_BYTES} cap",
            flood.len()
        );
        let oversized = format!(
            r#"{{"ok":true,"result":[],"pad":"{}"}}"#,
            "x".repeat(POLL_MAX_BYTES)
        );
        let db = TempDb::new(date());
        db.open()
            .execute("UPDATE news_telegram SET chat_id = ?1", [OWNER])
            .unwrap();
        let polls = AtomicUsize::new(0);
        let (base, seen) = stub(move |_, _| match polls.fetch_add(1, Ordering::SeqCst) {
            0 => (200, oversized.clone()),
            _ => (200, flood.clone()),
        })
        .await;
        let deps = deps(&base);
        let err = poll_updates(&deps, TOKEN, &db.factory(), &desk_cfg(), 0, &real_now)
            .await
            .unwrap_err();
        assert!(
            matches!(err, NewsError::Fetch(FetchError::TooLarge)),
            "{err:?}"
        );
        assert_eq!(desk(&db.open()).2, 0, "an over-cap reply keeps the offset");
        let applied = poll_updates(&deps, TOKEN, &db.factory(), &desk_cfg(), 0, &real_now)
            .await
            .unwrap();
        assert_eq!(applied, POLL_LIMIT, "every stranger update is counted");
        assert_eq!(
            desk(&db.open()),
            (Some(OWNER), None, (800 + POLL_LIMIT) as i64)
        );
        let polled = calls(&seen, "getUpdates");
        assert_eq!(polled.len(), 2);
        for body in polled {
            assert_eq!(body["limit"], POLL_LIMIT, "{body}");
        }
    }

    #[tokio::test]
    async fn poll_updates_pairs_then_takes_picks() {
        // Far in the future so the real clock is before the pick deadline.
        let db = TempDb::new(NaiveDate::from_ymd_opt(2099, 1, 1).unwrap());
        let code = start_pairing(&db.open(), chrono::Utc::now().timestamp()).unwrap();
        let pairing = PAIR.replace("K7QX2M9P", &code);
        let polls = AtomicUsize::new(0);
        let (base, seen) = stub(move |path, _| {
            if path.ends_with("/answerCallbackQuery") {
                return (500, "{}".into()); // a failed answer keeps the pick
            }
            match polls.fetch_add(1, Ordering::SeqCst) {
                0 => (200, pairing.clone()),
                1 => (200, PICK.into()),
                _ => (409, r#"{"ok":false,"description":"Conflict"}"#.into()),
            }
        })
        .await;
        let deps = deps(&base);
        let applied = poll_updates(&deps, TOKEN, &db.factory(), &desk_cfg(), 0, &real_now)
            .await
            .unwrap();
        assert_eq!(applied, 3);
        assert_eq!(desk(&db.open()), (Some(OWNER), None, 503));
        let applied = poll_updates(&deps, TOKEN, &db.factory(), &desk_cfg(), 0, &real_now)
            .await
            .unwrap();
        assert_eq!(applied, 3);
        assert_eq!(pick(&db.open()), Some((3, "creator".into())));
        assert!(
            poll_updates(&deps, TOKEN, &db.factory(), &desk_cfg(), 0, &real_now)
                .await
                .is_err()
        );
        assert_eq!(desk(&db.open()).2, 603, "a refused poll keeps the offset");
        let polled = calls(&seen, "getUpdates");
        assert_eq!(
            polled[0],
            json!({"offset": 0, "limit": POLL_LIMIT, "timeout": 0,
                "allowed_updates": ["message", "callback_query"]})
        );
        assert_eq!(polled[1]["offset"], 503);
        let answers = calls(&seen, "answerCallbackQuery");
        let ids: Vec<&str> = answers
            .iter()
            .map(|a| a["callback_query_id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["cb-1", "cb-2", "cb-3"]);
        assert_eq!(answers[2]["text"], "#3を深掘りします。");
    }

    // ---- the weekly show ----

    mod week {
        use super::*;
        use crate::news::shows::{JPLAUNCH_SHOW, builtin_show};
        use crate::news::week::{RelistedPage, Selection, WeekDoc, WeekStory};

        const WEEK: &str = "nr_aaaaaaaaaaaaaaaaaaaaaaaa";
        /// Last week's run, whose deadline passed long ago.
        const LAST_WEEK: &str = "nr_bbbbbbbbbbbbbbbbbbbbbbbb";
        const LABELS: [&str; 7] = ["観光", "ルール", "交通", "季節", "アニメ", "その他", "観光"];

        fn week_cfg() -> NewsConfig {
            NewsConfig::from_def(
                builtin_show(JPLAUNCH_SHOW).unwrap(),
                chrono_tz::America::Chicago,
            )
        }

        fn on(date: NaiveDate, h: u32, m: u32) -> i64 {
            cutoff_at(date, NaiveTime::from_hms_opt(h, m, 0).unwrap())
        }

        /// Saturday 2026-12-12, the morning after the cutoff.
        fn sat(h: u32, m: u32) -> i64 {
            on(date().succ_opt().unwrap(), h, m)
        }

        fn story(n: usize, unconfirmed: bool) -> WeekStory {
            WeekStory {
                key: format!("{}{n}", if unconfirmed { "u" } else { "w" }),
                position: u8::try_from(n).unwrap(),
                tier: (!unconfirmed).then_some(Tier::A),
                category: "sightseeing".into(),
                category_label: LABELS[(n - 1) % LABELS.len()].into(),
                headline: if unconfirmed {
                    format!("公式待ち {n}")
                } else {
                    format!("週の話題 {n}")
                },
                primary: (!unconfirmed).then(|| item(n, "www.mlit.go.jp")),
                publishers: 2,
                items: vec![item(n, "www.mlit.go.jp")],
                unconfirmed,
            }
        }

        /// The week ending Friday 2026-12-11 21:00 JST (`run_date` given).
        fn week_doc(run_date: NaiveDate, stories: usize, watch: usize) -> WeekDoc {
            let cutoff = on(run_date, 21, 0);
            WeekDoc {
                schema: "news-week/v1".into(),
                show_id: JPLAUNCH_SHOW.into(),
                run_date: run_date.format("%Y-%m-%d").to_string(),
                cutoff_at: cutoff,
                window_start: cutoff - 7 * 86_400,
                top_n: 7,
                stories: (1..=stories).map(|n| story(n, false)).collect(),
                watch: (1..=watch).map(|n| story(n, true)).collect(),
                problems: vec![],
                relisted: vec![],
            }
        }

        /// The show's defaults: keep 1 to 5, shorts 1 to 3.
        fn defaults(shown: usize) -> Vec<Selection> {
            (1..=u8::try_from(shown).unwrap())
                .map(|p| Selection {
                    position: p,
                    kept: p <= 5,
                    short: p <= 3,
                    by_creator: false,
                })
                .collect()
        }

        /// A ranked weekly run, its stories and its default selections. The
        /// deadline is the next morning at 09:00 JST.
        fn add_week_run(conn: &Connection, id: &str, doc: &WeekDoc) {
            conn.execute(
                "INSERT OR IGNORE INTO news_shows(id, name, cadence)
                 VALUES ('jplaunch-news', 'Jplaunch News', 'weekly')",
                [],
            )
            .unwrap();
            let run_date = NaiveDate::parse_from_str(&doc.run_date, "%Y-%m-%d").unwrap();
            conn.execute(
                "INSERT INTO news_runs(id, show_id, run_date, state, cutoff_at, window_start,
                    ranked_json, created_at, pick_deadline_at)
                 VALUES (?1, 'jplaunch-news', ?2, 'ranked', ?3, ?4, ?5, ?3, ?6)",
                params![
                    id,
                    doc.run_date,
                    doc.cutoff_at,
                    doc.window_start,
                    serde_json::to_string(doc).unwrap(),
                    on(run_date.succ_opt().unwrap(), 9, 0)
                ],
            )
            .unwrap();
            for s in &doc.stories {
                conn.execute(
                    "INSERT INTO news_run_stories(run_id, story_key, position, tier, headline,
                        publishers, category)
                     VALUES (?1, ?2, ?3, 'A', ?4, ?5, ?6)",
                    params![id, s.key, s.position, s.headline, s.publishers, s.category],
                )
                .unwrap();
            }
            let shown = doc.stories.len().min(usize::from(doc.top_n));
            for sel in defaults(shown) {
                conn.execute(
                    "INSERT INTO news_run_selections(run_id, position, kept, short, changed_by,
                        updated_at)
                     VALUES (?1, ?2, ?3, ?4, 'default', ?5)",
                    params![id, sel.position, sel.kept, sel.short, doc.cutoff_at],
                )
                .unwrap();
            }
        }

        /// Paired, with the daily run `RUN` and this week's run `WEEK` of 7
        /// stories and one watch story.
        fn week_setup() -> Connection {
            let conn = setup();
            pair(&conn);
            add_week_run(&conn, WEEK, &week_doc(date(), 7, 1));
            conn
        }

        fn press(conn: &mut Connection, data: &str, now: i64) -> UpdateEffect {
            let next: i64 = conn
                .query_row("SELECT update_offset FROM news_telegram", [], |r| r.get(0))
                .unwrap();
            apply_update(conn, &desk_cfg(), &callback(next, data), now).unwrap()
        }

        fn k(n: u8) -> String {
            format!("w:{WEEK}:{n}:k")
        }

        fn s(n: u8) -> String {
            format!("w:{WEEK}:{n}:s")
        }

        /// `(position, kept, short, changed_by, updated_at)` of every row of `run`.
        fn rows_of(conn: &Connection, run: &str) -> Vec<(u8, bool, bool, String, i64)> {
            conn.prepare(
                "SELECT position, kept, short, changed_by, updated_at FROM news_run_selections
                 WHERE run_id = ?1 ORDER BY position",
            )
            .unwrap()
            .query_map([run], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
        }

        /// The kept and short positions of `WEEK`.
        fn lists(conn: &Connection) -> (Vec<u8>, Vec<u8>) {
            let rows = rows_of(conn, WEEK);
            (
                rows.iter().filter(|r| r.1).map(|r| r.0).collect(),
                rows.iter().filter(|r| r.2).map(|r| r.0).collect(),
            )
        }

        fn said(effect: &UpdateEffect) -> &str {
            &effect.answer().unwrap().text
        }

        fn body_text(conn: &Connection, run: &str, kind: &str) -> Option<String> {
            conn.query_row(
                "SELECT body FROM news_telegram_messages WHERE run_id = ?1 AND kind = ?2",
                [run, kind],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .unwrap()
            .map(|body| {
                let body: Value = serde_json::from_str(&body).unwrap();
                assert_eq!(body["schema"], MESSAGE_SCHEMA);
                body["text"].as_str().unwrap().to_string()
            })
        }

        fn closed(conn: &Connection, run: &str) -> Option<(String, i64)> {
            conn.query_row(
                "SELECT source, closed_at FROM news_run_selection_close WHERE run_id = ?1",
                [run],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .unwrap()
        }

        fn compose(doc: &WeekDoc, sel: &[Selection]) -> OutgoingMessage {
            compose_week(&RunId(WEEK.into()), doc, &week_cfg(), sat(9, 0), sel)
        }

        #[tokio::test]
        async fn stored_v1_body_still_sends() {
            let db = TempDb::new(date());
            let conn = db.open();
            pair(&conn);
            let body = json!({
                "schema": "news-telegram-message/1",
                "text": "old <b>body</b>",
                "buttons": [["1を深掘り", format!("p:{RUN}:1")], ["2を深掘り", format!("p:{RUN}:2")]],
            });
            conn.execute(
                "INSERT INTO news_telegram_messages(run_id, kind, body) VALUES (?1, 'top3', ?2)",
                params![RUN, body.to_string()],
            )
            .unwrap();
            let none = json!({"schema": "news-telegram-message/1", "text": "plain", "buttons": []});
            conn.execute(
                "INSERT INTO news_telegram_messages(run_id, kind, body) VALUES (?1, 'problem', ?2)",
                params![RUN, none.to_string()],
            )
            .unwrap();
            let (base, seen) =
                stub(|_, _| (200, r#"{"ok":true,"result":{"message_id":7}}"#.into())).await;
            let sent = send_pending(&deps(&base), TOKEN, &db.factory(), &|| 100)
                .await
                .unwrap();
            assert_eq!(sent, 2);
            let bodies = calls(&seen, "sendMessage");
            assert_eq!(bodies[0]["text"], "old <b>body</b>");
            assert_eq!(
                bodies[0]["reply_markup"]["inline_keyboard"],
                json!([[
                    {"text": "1を深掘り", "callback_data": format!("p:{RUN}:1")},
                    {"text": "2を深掘り", "callback_data": format!("p:{RUN}:2")},
                ]])
            );
            assert!(bodies[1].get("reply_markup").is_none(), "{}", bodies[1]);
        }

        #[tokio::test]
        async fn stored_v2_body_sends_every_row() {
            let db = TempDb::new(date());
            let conn = db.open();
            pair(&conn);
            add_week_run(&conn, WEEK, &week_doc(date(), 3, 0));
            queue_week(&conn, WEEK, &week_cfg()).unwrap();
            let (base, seen) =
                stub(|_, _| (200, r#"{"ok":true,"result":{"message_id":7}}"#.into())).await;
            assert_eq!(
                send_pending(&deps(&base), TOKEN, &db.factory(), &|| 100)
                    .await
                    .unwrap(),
                1
            );
            let bodies = calls(&seen, "sendMessage");
            assert_eq!(
                bodies[0]["reply_markup"]["inline_keyboard"][2],
                json!([
                    {"text": "3 動画", "callback_data": format!("w:{WEEK}:3:k")},
                    {"text": "3 ショート", "callback_data": format!("w:{WEEK}:3:s")},
                ])
            );
            assert_eq!(
                bodies[0]["reply_markup"]["inline_keyboard"]
                    .as_array()
                    .unwrap()
                    .len(),
                3
            );
        }

        #[test]
        fn week_message_names_show_and_lists_defaults() {
            let m = compose(&week_doc(date(), 7, 0), &defaults(7));
            assert!(
                m.text
                    .starts_with("<b>Jplaunch News</b> 今週のニュース（12月11日）\n"),
                "{}",
                m.text
            );
            // Fri 21:00 JST is 06:00 CST; Sat 09:00 JST is Fri 18:00 CST.
            assert!(
                m.text
                    .contains("\n締め: 12/11 06:00 CST （金 21:00 JST）\n"),
                "{}",
                m.text
            );
            assert!(
                m.text.contains("<b>1.</b> 【観光】週の話題 1\n"),
                "{}",
                m.text
            );
            assert!(m.text.contains("<b>2.</b> 【ルール】週の話題 2\n"));
            assert!(m.text.contains("公式: www.mlit.go.jp / 報道 2社 / A\n"));
            let marks: Vec<&str> = m.text.lines().filter(|l| l.starts_with("動画 ")).collect();
            assert_eq!(
                marks,
                [
                    "動画 ✓  ショート ✓",
                    "動画 ✓  ショート ✓",
                    "動画 ✓  ショート ✓",
                    "動画 ✓  ショート –",
                    "動画 ✓  ショート –",
                    "動画 –  ショート –",
                    "動画 –  ショート –",
                ]
            );
            assert!(
                m.text.ends_with(
                    "選択の締め切り: 12/11 18:00 CST（12月12日(土) 09:00 JST）。\
                     選ばなければ上位5本を動画に、上位3本をショートに。"
                ),
                "{}",
                m.text
            );
            assert!(!m.text.contains("未確認"), "{}", m.text);
            assert!(!m.text.contains("取得できないソース"), "{}", m.text);
            assert_eq!(m.rows.len(), 7);
            assert!(m.rows.iter().all(|row| row.len() == 2));
            assert_eq!(m.rows[1][0].1, format!("w:{WEEK}:2:k"));
            assert_eq!(
                m.rows[0],
                [
                    ("1 動画".to_string(), format!("w:{WEEK}:1:k")),
                    ("1 ショート".to_string(), format!("w:{WEEK}:1:s")),
                ]
            );

            // A story without an official source, and the creator's marks.
            let mut doc = week_doc(date(), 7, 0);
            doc.stories[0].primary = None;
            doc.stories[0].tier = Some(Tier::C);
            let mut sel = defaults(7);
            sel[0].short = false;
            sel[6].kept = true;
            let m = compose(&doc, &sel);
            assert!(
                m.text
                    .contains("公式: なし / 報道 2社 / C\n動画 ✓  ショート –\n")
            );
            assert!(m.text.contains("<b>7.</b> 【観光】週の話題 7\n公式: www.mlit.go.jp / 報道 2社 / A\n動画 ✓  ショート –"));
        }

        #[test]
        fn week_message_shows_only_top_n() {
            let mut doc = week_doc(date(), 9, 0);
            doc.top_n = 7;
            let m = compose(&doc, &defaults(7));
            assert_eq!(m.rows.len(), 7);
            assert!(!m.text.contains("<b>8.</b>"), "{}", m.text);
            let empty = compose(&week_doc(date(), 0, 0), &[]);
            assert!(empty.rows.is_empty());
            assert!(!empty.text.contains("選択の締め切り"), "{}", empty.text);
        }

        #[test]
        fn a_week_with_no_ranked_story_says_so() {
            let empty = compose(&week_doc(date(), 0, 0), &[]);
            assert_eq!(
                empty.text,
                "<b>Jplaunch News</b> 今週のニュース（12月11日）\n\
                 締め: 12/11 06:00 CST （金 21:00 JST）\n\
                 \n\
                 今週は候補がありません。"
            );
            // Watch stories alone are not candidates: the line stays.
            let watch_only = compose(&week_doc(date(), 0, 1), &[]);
            assert!(
                watch_only
                    .text
                    .contains("\n\n今週は候補がありません。\n\n未確認（公式発表待ち）\n"),
                "{}",
                watch_only.text
            );
            let full = compose(&week_doc(date(), 2, 0), &defaults(2));
            assert!(!full.text.contains("候補がありません"), "{}", full.text);
        }

        fn units(text: &str) -> usize {
            text.encode_utf16().count()
        }

        #[test]
        fn week_message_stays_under_4096_units() {
            let headline = format!("<&>{}", "長".repeat(297));
            assert_eq!(headline.chars().count(), 300);
            for top_n in [7u8, 9] {
                let mut doc = week_doc(date(), usize::from(top_n), 3);
                doc.top_n = top_n;
                for story in doc.stories.iter_mut().chain(doc.watch.iter_mut()) {
                    story.headline = headline.clone();
                    if let Some(primary) = story.primary.as_mut() {
                        primary.publisher = "<p>".repeat(100);
                    }
                }
                doc.problems = (0..20)
                    .map(|n| SourceProblem {
                        name: format!("<{n}>{}", "源".repeat(196)),
                        since: 0,
                    })
                    .collect();
                doc.relisted = (0..20)
                    .map(|n| RelistedPage {
                        name: format!("<r{n}>{}", "頁".repeat(196)),
                        at: 0,
                    })
                    .collect();
                let m = compose(&doc, &defaults(usize::from(top_n)));
                assert!(units(&m.text) <= 4096, "{} units", units(&m.text));
                let bare = m.text.replace("<b>", "").replace("</b>", "");
                assert!(!bare.contains('<'), "{}", m.text);
                assert!(!bare.contains('>'), "{}", m.text);
                assert_eq!(
                    m.text.matches("&lt;&amp;&gt;").count(),
                    usize::from(top_n) + 3,
                    "every headline is escaped"
                );
                assert!(m.text.contains("&lt;0&gt;"));
                assert!(m.text.contains(" ほか15件"), "{}", m.text);
                assert!(
                    m.text.contains("再取得したページ: &lt;r0&gt;"),
                    "{}",
                    m.text
                );
                assert_eq!(m.text.matches(" ほか15件").count(), 2, "{}", m.text);
                assert!(m.text.contains("選択の締め切り"), "the deadline survives");
                assert_eq!(m.rows.len(), usize::from(top_n));
            }
        }

        #[test]
        fn relisted_pages_have_their_own_line() {
            let mut doc = week_doc(date(), 2, 0);
            doc.relisted = vec![RelistedPage {
                name: "観光庁 新着".into(),
                at: on(date(), 9, 0),
            }];
            let m = compose(&doc, &defaults(2));
            assert!(
                m.text.contains("\n\n再取得したページ: 観光庁 新着\n"),
                "{}",
                m.text
            );
            assert!(!m.text.contains("取得できないソース"), "{}", m.text);
            doc.relisted = (1..=7)
                .map(|n| RelistedPage {
                    name: format!("ページ{n}"),
                    at: 0,
                })
                .collect();
            let m = compose(&doc, &defaults(2));
            assert!(
                m.text.contains(
                    "再取得したページ: ページ1, ページ2, ページ3, ページ4, ページ5 ほか2件"
                ),
                "{}",
                m.text
            );
            let none = compose(&week_doc(date(), 2, 0), &defaults(2));
            assert!(!none.text.contains("再取得"), "{}", none.text);
        }

        #[test]
        fn watch_list_marks_unconfirmed() {
            let m = compose(&week_doc(date(), 2, 2), &defaults(2));
            assert!(
                m.text.contains(
                    "\n未確認（公式発表待ち）\n【未確認】公式待ち 1\n【未確認】公式待ち 2\n"
                ),
                "{}",
                m.text
            );
            assert_eq!(m.rows.len(), 2, "no buttons for watch stories");
            let data: Vec<&str> = m.rows.iter().flatten().map(|(_, d)| d.as_str()).collect();
            assert!(data.iter().all(|d| d.contains(":1:") || d.contains(":2:")));
        }

        #[test]
        fn parse_week_reads_only_weekly_presses() {
            assert_eq!(
                parse_week(&format!("w:{WEEK}:3:k")),
                Some((WEEK, 3, SelectionField::Keep))
            );
            assert_eq!(
                parse_week(&format!("w:{WEEK}:9:s")),
                Some((WEEK, 9, SelectionField::Short))
            );
            for bad in [
                format!("w:{WEEK}:0:k"),
                format!("w:{WEEK}:01:k"),
                format!("w:{WEEK}:10:k"),
                format!("w:{WEEK}:1:x"),
                format!("w:{WEEK}:1:k:"),
                format!("w:{WEEK}:1"),
                format!("w:{WEEK}:+1:k"),
                format!("p:{WEEK}:1"),
                "w:nr_AAAAAAAAAAAAAAAAAAAAAAAA:1:k".to_string(),
                "w:nr_aaaa:1:k".to_string(),
            ] {
                assert_eq!(parse_week(&bad), None, "{bad}");
            }
        }

        /// `(callback data, time, answer, kept, shorts)`.
        type Step = (String, i64, &'static str, &'static [u8], &'static [u8]);

        #[test]
        fn toggle_keep_and_short() {
            let mut conn = week_setup();
            let steps: [Step; 4] = [
                (
                    k(6),
                    sat(1, 0),
                    "#6を動画に入れました。動画: 1,2,3,4,5,6 / ショート: 1,2,3",
                    &[1, 2, 3, 4, 5, 6],
                    &[1, 2, 3],
                ),
                (
                    s(4),
                    sat(1, 1),
                    "#4をショートにしました。動画: 1,2,3,4,5,6 / ショート: 1,2,3,4",
                    &[1, 2, 3, 4, 5, 6],
                    &[1, 2, 3, 4],
                ),
                (
                    s(4),
                    sat(1, 2),
                    "#4をショートから外しました。動画: 1,2,3,4,5,6 / ショート: 1,2,3",
                    &[1, 2, 3, 4, 5, 6],
                    &[1, 2, 3],
                ),
                (
                    k(6),
                    sat(1, 3),
                    "#6を動画から外しました。動画: 1,2,3,4,5 / ショート: 1,2,3",
                    &[1, 2, 3, 4, 5],
                    &[1, 2, 3],
                ),
            ];
            for (data, at, text, kept, short) in steps {
                let effect = press(&mut conn, &data, at);
                assert!(
                    matches!(&effect, UpdateEffect::Selected { changed: true, .. }),
                    "{effect:?}"
                );
                assert_eq!(said(&effect), text);
                assert_eq!(effect.answer().unwrap().callback_query_id, "cb-x");
                assert_eq!(lists(&conn), (kept.to_vec(), short.to_vec()), "{data}");
            }
            let effect = press(&mut conn, &s(5), sat(1, 4));
            let UpdateEffect::Selected {
                run_id,
                position,
                field,
                changed,
                ..
            } = effect
            else {
                panic!("{effect:?}");
            };
            assert_eq!(
                (run_id.0.as_str(), position, field, changed),
                (WEEK, 5, SelectionField::Short, true)
            );
            let rows = rows_of(&conn, WEEK);
            assert_eq!(rows[3], (4, true, false, "creator".into(), sat(1, 2)));
            assert_eq!(rows[5], (6, false, false, "creator".into(), sat(1, 3)));
            assert_eq!(rows[4], (5, true, true, "creator".into(), sat(1, 4)));
            assert_eq!(rows[6], (7, false, false, "default".into(), date_cutoff()));
            assert_eq!(rows[0].3, "default", "an untouched row stays the default");
            // Only presses change rows: no message is edited or queued.
            assert_eq!(body_text(&conn, WEEK, "week"), None);
            assert_eq!(body_text(&conn, WEEK, "week-confirm"), None);
        }

        fn date_cutoff() -> i64 {
            on(date(), 21, 0)
        }

        /// Presses `data` and checks it is refused with `text` and changes nothing.
        fn refused(conn: &mut Connection, data: &str, text: &str) {
            let before = rows_of(conn, WEEK);
            let effect = press(conn, data, sat(2, 0));
            assert!(
                matches!(&effect, UpdateEffect::Selected { changed: false, .. }),
                "{effect:?}"
            );
            assert_eq!(said(&effect), text, "{data}");
            assert_eq!(rows_of(conn, WEEK), before, "{data} changed nothing");
        }

        #[test]
        fn limits_refuse() {
            let mut conn = week_setup();
            press(&mut conn, &k(5), sat(1, 0));
            assert_eq!(lists(&conn).0, [1, 2, 3, 4]);
            refused(&mut conn, &k(4), "動画は4本より少なくできません。");
            press(&mut conn, &k(5), sat(1, 0));
            press(&mut conn, &k(6), sat(1, 0));
            assert_eq!(lists(&conn).0, [1, 2, 3, 4, 5, 6]);
            refused(
                &mut conn,
                &k(7),
                "動画は6本までです。先にほかを外してください。",
            );
            press(&mut conn, &s(4), sat(1, 0));
            press(&mut conn, &s(5), sat(1, 0));
            assert_eq!(lists(&conn).1, [1, 2, 3, 4, 5]);
            refused(&mut conn, &s(6), "ショートは5本までです。");
            press(&mut conn, &s(5), sat(1, 0));
            press(&mut conn, &s(4), sat(1, 0));
            assert_eq!(lists(&conn).1, [1, 2, 3]);
            refused(&mut conn, &s(3), "ショートは3本より少なくできません。");
        }

        #[test]
        fn minimums_shrink_to_the_stories_shown() {
            let mut conn = setup();
            pair(&conn);
            add_week_run(&conn, WEEK, &week_doc(date(), 2, 0));
            assert_eq!(lists(&conn), (vec![1, 2], vec![1, 2]));
            // Two stories: the effective minimums are two, so nothing drops.
            refused(&mut conn, &k(1), "動画は2本より少なくできません。");
            refused(&mut conn, &s(2), "ショートは2本より少なくできません。");
        }

        #[test]
        fn short_implies_keep() {
            let mut conn = week_setup();
            let effect = press(&mut conn, &s(6), sat(1, 0));
            assert_eq!(
                said(&effect),
                "#6をショートにしました。動画: 1,2,3,4,5,6 / ショート: 1,2,3,6"
            );
            assert_eq!(rows_of(&conn, WEEK)[5].3, "creator");
            // The long video is full: a short that would add a seventh is refused.
            refused(
                &mut conn,
                &s(7),
                "動画は6本までです。先にほかを外してください。",
            );
        }

        #[test]
        fn drop_unmarks_short() {
            let mut conn = week_setup();
            press(&mut conn, &s(4), sat(1, 0));
            let effect = press(&mut conn, &k(4), sat(1, 1));
            assert_eq!(
                said(&effect),
                "#4を動画から外しました。動画: 1,2,3,5 / ショート: 1,2,3"
            );
            assert_eq!(
                rows_of(&conn, WEEK)[3],
                (4, false, false, "creator".into(), sat(1, 1))
            );
            // Dropping a short when shorts are at their minimum is refused.
            press(&mut conn, &k(6), sat(1, 2));
            refused(&mut conn, &k(3), "ショートは3本より少なくできません。");
        }

        #[test]
        fn presses_after_deadline_are_refused() {
            let mut conn = week_setup();
            add_week_run(
                &conn,
                LAST_WEEK,
                &week_doc(date() - chrono::Days::new(7), 7, 0),
            );
            let after = "締め切り後です。動画: 1,2,3,4,5 / ショート: 1,2,3";
            let check = |conn: &mut Connection, data: &str, at: i64| {
                let before = (rows_of(conn, WEEK), rows_of(conn, LAST_WEEK));
                let effect = press(conn, data, at);
                assert!(
                    matches!(&effect, UpdateEffect::Refused { .. }),
                    "{effect:?}"
                );
                assert_eq!(said(&effect), after, "{data}");
                assert_eq!((rows_of(conn, WEEK), rows_of(conn, LAST_WEEK)), before);
            };
            // Last week's message, pressed this week.
            check(&mut conn, &format!("w:{LAST_WEEK}:6:k"), sat(1, 0));
            // This week's, at and after its deadline.
            check(&mut conn, &k(6), sat(9, 0));
            check(&mut conn, &s(1), sat(12, 0));
            // Before the deadline but after the close.
            let mut conn = week_setup();
            press(&mut conn, &k(6), sat(1, 0));
            conn.execute(
                "INSERT INTO news_run_selection_close(run_id, source, closed_at)
                 VALUES (?1, 'creator', ?2)",
                params![WEEK, sat(1, 1)],
            )
            .unwrap();
            let before = rows_of(&conn, WEEK);
            let effect = press(&mut conn, &k(6), sat(1, 2));
            assert!(
                matches!(&effect, UpdateEffect::Refused { .. }),
                "{effect:?}"
            );
            assert_eq!(
                said(&effect),
                "締め切り後です。動画: 1,2,3,4,5,6 / ショート: 1,2,3"
            );
            assert_eq!(rows_of(&conn, WEEK), before);
        }

        #[test]
        fn unknown_weekly_position_or_run_is_not_found() {
            let mut conn = week_setup();
            for data in [k(8), "w:nr_cccccccccccccccccccccccc:1:k".to_string()] {
                let effect = press(&mut conn, &data, sat(1, 0));
                assert_eq!(said(&effect), NOT_FOUND, "{data}");
                assert!(matches!(effect, UpdateEffect::Refused { .. }));
            }
            assert_eq!(lists(&conn), (vec![1, 2, 3, 4, 5], vec![1, 2, 3]));
        }

        #[test]
        fn daily_pick_on_weekly_run_is_refused() {
            let mut conn = week_setup();
            let before = rows_of(&conn, WEEK);
            let effect = press(&mut conn, &format!("p:{WEEK}:1"), sat(1, 0));
            assert!(
                matches!(&effect, UpdateEffect::Refused { .. }),
                "{effect:?}"
            );
            assert_eq!(said(&effect), NOT_FOUND);
            let picks: i64 = conn
                .query_row("SELECT count(*) FROM news_run_picks", [], |r| r.get(0))
                .unwrap();
            assert_eq!(picks, 0);
            assert_eq!(rows_of(&conn, WEEK), before);
            assert_eq!(body_text(&conn, WEEK, "pick-confirm"), None);
        }

        #[test]
        fn week_press_on_daily_run_is_refused() {
            let mut conn = week_setup();
            for data in [format!("w:{RUN}:1:k"), format!("w:{RUN}:2:s")] {
                let effect = press(&mut conn, &data, jst(5, 0));
                assert!(
                    matches!(&effect, UpdateEffect::Refused { .. }),
                    "{effect:?}"
                );
                assert_eq!(said(&effect), NOT_FOUND);
            }
            assert!(rows_of(&conn, RUN).is_empty());
            assert_eq!(pick(&conn), None);
            // The daily run still takes its own pick.
            let effect = press(&mut conn, &format!("p:{RUN}:2"), jst(5, 0));
            assert!(
                matches!(&effect, UpdateEffect::Picked { position: 2, .. }),
                "{effect:?}"
            );
        }

        #[test]
        fn week_deadline_closes_with_defaults() {
            let mut conn = week_setup();
            let cfg = week_cfg();
            assert_eq!(
                apply_week_deadline(&mut conn, &cfg, sat(8, 59)).unwrap(),
                None
            );
            assert_eq!(closed(&conn, WEEK), None);
            let run = apply_week_deadline(&mut conn, &cfg, sat(9, 0)).unwrap();
            assert_eq!(run, Some(RunId(WEEK.into())));
            assert_eq!(closed(&conn, WEEK), Some(("deadline".into(), sat(9, 0))));
            let text = body_text(&conn, WEEK, "week-confirm").unwrap();
            assert_eq!(
                text,
                "<b>Jplaunch News</b>（12月11日の週）\n\
                 締め切りになりました。（既定: 上位5本・上位3本）\n\
                 動画:\n\
                 #1 週の話題 1\n\
                 #2 週の話題 2\n\
                 #3 週の話題 3\n\
                 #4 週の話題 4\n\
                 #5 週の話題 5\n\
                 ショート: #1, #2, #3"
            );
            assert_eq!(
                apply_week_deadline(&mut conn, &cfg, sat(9, 1)).unwrap(),
                None
            );
            // The daily deadline leaves the weekly run alone, and the reverse.
            assert_eq!(apply_deadline(&mut conn, &cfg, sat(9, 2)).unwrap(), None);
            let effect = press(&mut conn, &k(6), sat(9, 3));
            assert!(matches!(effect, UpdateEffect::Refused { .. }));
        }

        #[test]
        fn week_deadline_handles_one_run_per_call() {
            let mut conn = week_setup();
            add_week_run(
                &conn,
                LAST_WEEK,
                &week_doc(date() - chrono::Days::new(7), 7, 0),
            );
            let cfg = week_cfg();
            let first = apply_week_deadline(&mut conn, &cfg, sat(9, 0)).unwrap();
            assert_eq!(first, Some(RunId(WEEK.into())), "the newest first");
            assert_eq!(closed(&conn, LAST_WEEK), None);
            let second = apply_week_deadline(&mut conn, &cfg, sat(9, 1)).unwrap();
            assert_eq!(second, Some(RunId(LAST_WEEK.into())));
            assert_eq!(
                apply_week_deadline(&mut conn, &cfg, sat(9, 2)).unwrap(),
                None
            );
        }

        #[test]
        fn a_confirm_names_its_week() {
            let mut conn = setup();
            pair(&conn);
            add_week_run(
                &conn,
                LAST_WEEK,
                &week_doc(date() - chrono::Days::new(7), 7, 0),
            );
            apply_week_deadline(&mut conn, &week_cfg(), sat(9, 0)).unwrap();
            let text = body_text(&conn, LAST_WEEK, "week-confirm").unwrap();
            assert!(
                text.starts_with("<b>Jplaunch News</b>（12月4日の週）\n"),
                "{text}"
            );
        }

        #[test]
        fn a_show_that_is_off_closes_its_weeks_silently() {
            let mut conn = week_setup();
            add_week_run(
                &conn,
                LAST_WEEK,
                &week_doc(date() - chrono::Days::new(7), 7, 0),
            );
            press(&mut conn, &k(6), sat(8, 0));
            let cfg = week_cfg();
            // Before this week's deadline only last week's run closes.
            assert_eq!(
                close_weeks_silently(&mut conn, &cfg, sat(8, 59)).unwrap(),
                1
            );
            assert_eq!(closed(&conn, WEEK), None);
            assert_eq!(
                closed(&conn, LAST_WEEK),
                Some(("deadline".into(), sat(8, 59)))
            );
            assert_eq!(close_weeks_silently(&mut conn, &cfg, sat(9, 0)).unwrap(), 1);
            assert_eq!(closed(&conn, WEEK), Some(("creator".into(), sat(9, 0))));
            for run in [WEEK, LAST_WEEK] {
                assert_eq!(body_text(&conn, run, "week-confirm"), None, "{run}");
            }
            // Turned on again, nothing is left to confirm.
            assert_eq!(
                apply_week_deadline(&mut conn, &cfg, sat(10, 0)).unwrap(),
                None
            );
            assert_eq!(
                close_weeks_silently(&mut conn, &cfg, sat(10, 0)).unwrap(),
                0
            );
            for run in [WEEK, LAST_WEEK] {
                assert_eq!(body_text(&conn, run, "week-confirm"), None, "{run}");
            }
        }

        #[test]
        fn an_empty_week_closes_at_its_deadline_without_a_confirm() {
            let mut conn = setup();
            pair(&conn);
            add_week_run(&conn, WEEK, &week_doc(date(), 0, 1));
            let cfg = week_cfg();
            assert_eq!(
                apply_week_deadline(&mut conn, &cfg, sat(8, 59)).unwrap(),
                None
            );
            assert_eq!(closed(&conn, WEEK), None);
            assert_eq!(
                apply_week_deadline(&mut conn, &cfg, sat(9, 0)).unwrap(),
                None
            );
            assert_eq!(closed(&conn, WEEK), Some(("deadline".into(), sat(9, 0))));
            assert_eq!(body_text(&conn, WEEK, "week-confirm"), None);
            // It has left the open runs: a later week still closes.
            add_week_run(
                &conn,
                LAST_WEEK,
                &week_doc(date() - chrono::Days::new(7), 3, 0),
            );
            assert_eq!(
                apply_week_deadline(&mut conn, &cfg, sat(9, 1)).unwrap(),
                Some(RunId(LAST_WEEK.into()))
            );
        }

        #[test]
        fn a_missed_week_does_not_blame_the_server() {
            let text = missed_run_text(date(), &week_cfg());
            assert_eq!(
                text,
                "12/11(金) 21:00 JST の締めの時間に実行されませんでした。今週のランキングはありません。"
            );
            assert!(!text.contains("サーバー"), "{text}");
        }

        #[test]
        fn week_deadline_after_presses_is_the_creators() {
            let mut conn = week_setup();
            press(&mut conn, &k(6), sat(8, 0));
            press(&mut conn, &s(6), sat(8, 1));
            let run = apply_week_deadline(&mut conn, &week_cfg(), sat(9, 0)).unwrap();
            assert_eq!(run, Some(RunId(WEEK.into())));
            assert_eq!(closed(&conn, WEEK), Some(("creator".into(), sat(9, 0))));
            let text = body_text(&conn, WEEK, "week-confirm").unwrap();
            assert!(
                text.starts_with(
                    "<b>Jplaunch News</b>（12月11日の週）\n締め切りになりました。（あなたの選択）\n"
                ),
                "{text}"
            );
            assert!(text.contains("\n#6 週の話題 6\n"), "{text}");
            assert!(text.ends_with("\nショート: #1, #2, #3, #6"), "{text}");
            assert!(!text.contains("既定"), "{text}");
        }

        #[test]
        fn stranger_cannot_toggle() {
            let mut conn = week_setup();
            let before = rows_of(&conn, WEEK);
            let update = parse_update(&json!({"update_id": 9, "callback_query": {
                "id": "cb-stranger", "data": k(6),
                "message": {"message_id": 1, "chat": {"id": 31_415_926, "type": "private"}}}}))
            .unwrap();
            let effect = apply_update(&mut conn, &desk_cfg(), &update, sat(1, 0)).unwrap();
            assert_eq!(effect, UpdateEffect::Stranger);
            assert_eq!(rows_of(&conn, WEEK), before);
            assert!(!dump(&conn).contains("cb-stranger"));
        }

        #[test]
        fn every_message_names_its_show() {
            let mut conn = week_setup();
            queue_top3(&conn, RUN, &cfg()).unwrap();
            queue_problem(&conn, RUN, &cfg(), "a < b").unwrap();
            queue_week(&conn, WEEK, &week_cfg()).unwrap();
            queue_week(&conn, WEEK, &week_cfg()).unwrap();
            let weeks: i64 = conn
                .query_row(
                    "SELECT count(*) FROM news_telegram_messages WHERE kind = 'week'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(weeks, 1, "queued once");
            press(&mut conn, &format!("p:{RUN}:2"), jst(5, 0));
            assert!(
                apply_week_deadline(&mut conn, &week_cfg(), sat(9, 0))
                    .unwrap()
                    .is_some()
            );
            assert!(
                body_text(&conn, RUN, "top3")
                    .unwrap()
                    .starts_with("<b>AI news</b> ")
            );
            assert_eq!(
                body_text(&conn, RUN, "problem").unwrap(),
                "AI news\na &lt; b"
            );
            assert_eq!(
                body_text(&conn, RUN, "pick-confirm").unwrap(),
                "<b>AI news</b>\n<b>#2を深掘りします。</b>\nStory 2"
            );
            assert!(
                body_text(&conn, WEEK, "week")
                    .unwrap()
                    .starts_with("<b>Jplaunch News</b> 今週のニュース")
            );
            assert!(
                body_text(&conn, WEEK, "week-confirm")
                    .unwrap()
                    .starts_with("<b>Jplaunch News</b>（12月11日の週）\n")
            );
            // The deadline pick names the show too.
            let mut conn = setup();
            apply_deadline(&mut conn, &cfg(), six()).unwrap();
            assert_eq!(
                body_text(&conn, RUN, "pick-confirm").unwrap(),
                "<b>AI news</b>\n締め切りになりました。<b>#1を深掘りします。</b>\nStory 1"
            );
            // A show name is escaped like the rest of a problem notice.
            let mut odd = cfg();
            odd.show_name = "A<B>".into();
            let conn = setup();
            queue_problem(&conn, RUN, &odd, "x").unwrap();
            assert_eq!(body_text(&conn, RUN, "problem").unwrap(), "A&lt;B&gt;\nx");
        }

        #[test]
        fn queue_week_needs_a_ranked_weekly_run() {
            let conn = week_setup();
            assert!(queue_week(&conn, RUN, &week_cfg()).is_err(), "a daily run");
            assert!(queue_week(&conn, "nr_dddddddddddddddddddddddd", &week_cfg()).is_err());
            // The message shows the run's own selections.
            conn.execute(
                "UPDATE news_run_selections SET kept = 1, changed_by = 'creator'
                 WHERE run_id = ?1 AND position = 7",
                [WEEK],
            )
            .unwrap();
            queue_week(&conn, WEEK, &week_cfg()).unwrap();
            let text = body_text(&conn, WEEK, "week").unwrap();
            let marks: Vec<&str> = text.lines().filter(|l| l.starts_with("動画 ")).collect();
            assert_eq!(marks[6], "動画 ✓  ショート –");
            assert!(
                text.contains("\n未確認（公式発表待ち）\n【未確認】公式待ち 1\n"),
                "{text}"
            );
        }
    }
}
