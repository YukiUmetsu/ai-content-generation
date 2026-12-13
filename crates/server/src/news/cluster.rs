//! Story clustering: group feed items about the same news.
//!
//! A pure, deterministic function. Items join when they share a canonical URL,
//! when one links to another's canonical URL, or, within a time window, when
//! they share a version term (one with a digit, `GPT-5.5`, `Gemini 3`) or two
//! other distinctive terms (`NotebookLM` and `PyTorch`). One shared product
//! name is not enough: every ChatGPT headline of a week is not one story. Retrieved titles are untrusted data and are only
//! scanned for tokens, never interpreted.

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};
use url::Url;

#[derive(Debug, Clone, PartialEq)]
pub struct ClusterItem {
    pub id: String,
    pub source_id: String,
    /// The source's role for this show, a name from the show file.
    pub role: String,
    pub canonical_url: Url,
    pub title: String,
    pub first_seen_at: i64,
    /// The publication time the source gave, if any. Only the
    /// term-corroboration window reads it (see `ClusterItem::seen_or_published`).
    pub published_at: Option<i64>,
    pub is_primary: bool,
    pub links: Vec<Url>,
    pub publisher_host: String,
    /// False when the item's source backs up stories but never makes one.
    pub standalone: bool,
    /// True when the item's source reports leaks.
    pub unconfirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Story {
    pub key: String,
    /// Item ids ordered by `(first_seen_at, id)`.
    pub items: Vec<String>,
    pub primary_item: Option<String>,
    pub terms: BTreeSet<String>,
    /// The items split by joins on a URL, a link or a version term (and,
    /// with `term_corroboration_secs`, shared terms within that time). A
    /// part that reaches the others only through other shared names is its
    /// own part.
    pub strong_parts: Vec<Vec<String>>,
}

/// Distinctive terms of a title: Latin tokens with a digit or inner mixed case,
/// or a name followed by a version number (`Gemini 3` -> `gemini 3`).
///
/// `stop` is matched case-insensitively. A version attaches only to a name of
/// at least two letters that is not a stop term, and only when the integer
/// part has one or two digits and is not followed by `%` (so `AI in 2026`,
/// `Top 10` and `up 5%` never become terms). Scanning is by `char`, so
/// Japanese text next to a Latin token is safe.
pub fn distinctive_terms(title: &str, stop: &BTreeSet<String>) -> BTreeSet<String> {
    terms_with_lowercase_stop(title, &lowercase_set(stop))
}

fn lowercase_set(stop: &BTreeSet<String>) -> BTreeSet<String> {
    stop.iter().map(|t| t.to_lowercase()).collect()
}

fn terms_with_lowercase_stop(title: &str, stop: &BTreeSet<String>) -> BTreeSet<String> {
    let chars: Vec<char> = title.chars().collect();
    let mut out = BTreeSet::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        if !chars[i].is_ascii_alphabetic() {
            // A run that starts with a digit is not a name token; skip it whole.
            i = skip_alnum(&chars, i);
            continue;
        }
        let start = i;
        i = skip_alnum(&chars, i);
        while i + 1 < chars.len()
            && (chars[i] == '.' || chars[i] == '-')
            && chars[i + 1].is_ascii_alphanumeric()
        {
            i = skip_alnum(&chars, i + 1);
        }
        let token: String = chars[start..i].iter().collect();
        let has_digit = token.chars().any(|c| c.is_ascii_digit());
        let mut term = None;
        let lower = token.to_lowercase();
        let is_name = !has_digit && token.chars().filter(char::is_ascii_alphabetic).count() >= 2;
        if let Some((version, end)) =
            version_after(&chars, i).filter(|_| is_name && !stop.contains(&lower))
        {
            term = Some(format!("{lower} {version}"));
            i = end;
        }
        let term = match term {
            Some(t) => t,
            None if has_digit || has_inner_case(&token) => lower,
            None => continue,
        };
        if !stop.contains(&term) {
            out.insert(term);
        }
    }
    out
}

fn skip_alnum(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && chars[i].is_ascii_alphanumeric() {
        i += 1;
    }
    i
}

/// `\d{1,2}(\.\d+)*` plus an optional lowercase letter, after a single space,
/// ending at a word boundary and not followed by `%`. Returns the version text and the end index.
fn version_after(chars: &[char], at: usize) -> Option<(String, usize)> {
    if chars.get(at) != Some(&' ') || !chars.get(at + 1)?.is_ascii_digit() {
        return None;
    }
    let mut i = at + 1;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    if i - (at + 1) > 2 {
        return None;
    }
    while i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
        i += 1;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < chars.len() && chars[i].is_ascii_lowercase() {
        i += 1;
    }
    if i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '%') {
        return None;
    }
    Some((chars[at + 1..i].iter().collect(), i))
}

/// A lowercase letter directly followed by an uppercase one (`NotebookLM`).
fn has_inner_case(token: &str) -> bool {
    let mut prev_lower = false;
    for c in token.chars() {
        if c.is_ascii_uppercase() && prev_lower {
            return true;
        }
        prev_lower = c.is_ascii_lowercase();
    }
    false
}

impl ClusterItem {
    /// When the item's news happened, as far as the desk can tell: its
    /// publication time when that is earlier than first seen, else first
    /// seen. One poll after days off first sees a whole backlog at once, so
    /// first seen alone would put a week of news within one moment.
    pub fn seen_or_published(&self) -> i64 {
        self.published_at
            .map_or(self.first_seen_at, |at| at.min(self.first_seen_at))
    }
}

/// Per-show clustering switches.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClusterOptions {
    /// Also read kanji and katakana runs of a title as distinctive terms.
    pub japanese_terms: bool,
    /// When set, a join by shared terms is also strong if its two items
    /// happened at most this many seconds apart (`seen_or_published`).
    /// Unset, such a join only groups.
    pub term_corroboration_secs: Option<i64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Script {
    Kanji,
    Katakana,
}

fn script_of(c: char) -> Option<Script> {
    match c {
        '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々' => Some(Script::Kanji),
        // The middle dot (U+30FB) separates names; it is not part of a term.
        '\u{30FB}' => None,
        '\u{30A0}'..='\u{30FF}' => Some(Script::Katakana),
        _ => None,
    }
}

/// Japanese terms of a title: maximal runs of kanji or of katakana (with the
/// long-vowel mark), 2 to 10 characters, that are not stop terms. The run
/// breaks where the script changes. These count as "other" terms, never as
/// version terms.
pub fn japanese_terms(title: &str, stop: &BTreeSet<String>) -> BTreeSet<String> {
    japanese_terms_with_lowercase_stop(title, &lowercase_set(stop))
}

fn japanese_terms_with_lowercase_stop(title: &str, stop: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut run = String::new();
    let mut run_script = None;
    let mut flush = |run: &mut String| {
        let len = run.chars().count();
        if (2..=10).contains(&len) && !stop.contains(run.as_str()) {
            out.insert(run.clone());
        }
        run.clear();
    };
    for c in title.chars() {
        let script = script_of(c);
        if script != run_script {
            flush(&mut run);
            run_script = script;
        }
        if script.is_some() {
            run.push(c);
        }
    }
    flush(&mut run);
    out
}

struct Sets {
    parent: Vec<usize>,
}

impl Sets {
    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.parent[a.max(b)] = a.min(b);
        }
    }
}

/// A term with a digit names one release (`gpt-5.5`, `gemini 3`, `o3`).
fn is_version_term(term: &str) -> bool {
    term.chars().any(|c| c.is_ascii_digit())
}

/// `group` split by `strong`, each part in group order, parts ordered by
/// their first item.
fn strong_parts(group: &[usize], strong: &mut Sets, items: &[ClusterItem]) -> Vec<Vec<String>> {
    let mut roots: Vec<usize> = Vec::new();
    let mut parts: Vec<Vec<String>> = Vec::new();
    for &i in group {
        let root = strong.find(i);
        let at = match roots.iter().position(|&r| r == root) {
            Some(at) => at,
            None => {
                roots.push(root);
                parts.push(Vec::new());
                parts.len() - 1
            }
        };
        parts[at].push(items[i].id.clone());
    }
    parts
}

/// Group items into stories. The result does not depend on input order:
/// stories are sorted by key, items by `(first_seen_at, id)`.
///
/// Joins are transitive (union-find), so a story can span more than
/// `window_secs` from end to end.
pub fn cluster(
    items: &[ClusterItem],
    stop: &BTreeSet<String>,
    window_secs: i64,
    opts: ClusterOptions,
) -> Vec<Story> {
    let mut sets = Sets {
        parent: (0..items.len()).collect(),
    };
    // The same joins without those made by shared names alone.
    let mut strong = Sets {
        parent: (0..items.len()).collect(),
    };

    // Rules 1 and 2: shared URL, and links to another item's URL.
    let mut by_url: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, item) in items.iter().enumerate() {
        by_url
            .entry(item.canonical_url.as_str())
            .or_default()
            .push(i);
    }
    for group in by_url.values() {
        for &i in &group[1..] {
            sets.union(group[0], i);
            strong.union(group[0], i);
        }
    }
    for (i, item) in items.iter().enumerate() {
        for link in &item.links {
            if let Some(group) = by_url.get(link.as_str()) {
                sets.union(i, group[0]);
                strong.union(i, group[0]);
            }
        }
    }

    // Rule 3, within the window: a shared version term joins at once; other
    // terms join a pair only when it shares two of them.
    let stop = lowercase_set(stop);
    let item_terms: Vec<BTreeSet<String>> = items
        .iter()
        .map(|item| {
            let mut found = terms_with_lowercase_stop(&item.title, &stop);
            if opts.japanese_terms {
                found.extend(japanese_terms_with_lowercase_stop(&item.title, &stop));
            }
            found
        })
        .collect();
    let mut buckets: BTreeMap<&str, Vec<(i64, usize)>> = BTreeMap::new();
    for (i, found) in item_terms.iter().enumerate() {
        for term in found {
            buckets
                .entry(term.as_str())
                .or_default()
                .push((items[i].first_seen_at, i));
        }
    }
    let mut shared_names: BTreeMap<(usize, usize), u32> = BTreeMap::new();
    for (term, bucket) in &mut buckets {
        bucket.sort_unstable();
        let version = is_version_term(term);
        for (a, &(at, i)) in bucket.iter().enumerate() {
            for &(other_at, j) in &bucket[a + 1..] {
                if other_at.saturating_sub(at) > window_secs {
                    break;
                }
                if version {
                    sets.union(i, j);
                    strong.union(i, j);
                } else {
                    *shared_names.entry((i.min(j), i.max(j))).or_default() += 1;
                }
            }
        }
    }
    for (&(i, j), &count) in &shared_names {
        if count >= 2 {
            sets.union(i, j);
        }
        // Coverage of one event clusters in time; two titles that share
        // words days apart are more likely two events. Within the limit
        // the join backs, beyond it it only groups.
        if let Some(limit) = opts.term_corroboration_secs
            && count >= 2
            && items[i]
                .seen_or_published()
                .abs_diff(items[j].seen_or_published())
                <= limit.unsigned_abs()
        {
            strong.union(i, j);
        }
    }

    let mut members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..items.len() {
        let root = sets.find(i);
        members.entry(root).or_default().push(i);
    }

    let mut stories: Vec<Story> = members
        .into_values()
        .map(|mut group| {
            group.sort_by(|&a, &b| {
                (items[a].first_seen_at, &items[a].id).cmp(&(items[b].first_seen_at, &items[b].id))
            });
            let oldest = group
                .iter()
                .min_by(|&&a, &&b| {
                    (items[a].first_seen_at, items[a].canonical_url.as_str())
                        .cmp(&(items[b].first_seen_at, items[b].canonical_url.as_str()))
                })
                .copied()
                .expect("a group has members");
            let digest = Sha256::digest(items[oldest].canonical_url.as_str().as_bytes());
            let key: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
            Story {
                key,
                primary_item: group
                    .iter()
                    .find(|&&i| items[i].is_primary)
                    .map(|&i| items[i].id.clone()),
                terms: group
                    .iter()
                    .flat_map(|&i| item_terms[i].iter().cloned())
                    .collect(),
                items: group.iter().map(|&i| items[i].id.clone()).collect(),
                strong_parts: strong_parts(&group, &mut strong, items),
            }
        })
        .collect();
    stories.sort_by(|a, b| a.key.cmp(&b.key));
    stories
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: i64 = 72 * 3600;

    fn stop(words: &[&str]) -> BTreeSet<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    fn real_stop() -> BTreeSet<String> {
        crate::news::shows::builtin_show(crate::news::shows::AI_SHOW)
            .unwrap()
            .cluster
            .stop_terms
            .iter()
            .map(|t| t.to_lowercase())
            .collect()
    }

    fn item(id: &str, url: &str, title: &str, at: i64) -> ClusterItem {
        ClusterItem {
            id: id.into(),
            source_id: format!("src-{id}"),
            role: "other".into(),
            canonical_url: Url::parse(url).unwrap(),
            title: title.into(),
            first_seen_at: at,
            published_at: None,
            is_primary: false,
            links: vec![],
            publisher_host: Url::parse(url).unwrap().host_str().unwrap().into(),
            standalone: true,
            unconfirmed: false,
        }
    }

    fn ids(stories: &[Story]) -> Vec<Vec<&str>> {
        stories
            .iter()
            .map(|s| s.items.iter().map(String::as_str).collect())
            .collect()
    }

    fn set<const N: usize>(words: [&str; N]) -> BTreeSet<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    const JP_ON: ClusterOptions = ClusterOptions {
        japanese_terms: true,
        term_corroboration_secs: None,
    };

    #[test]
    fn japanese_terms_are_kanji_and_katakana_runs() {
        let empty = BTreeSet::new();
        assert_eq!(
            japanese_terms("京都市、宿泊税を最大1万円に引き上げへ", &empty),
            set(["京都市", "宿泊税", "最大", "万円"])
        );
        assert_eq!(
            japanese_terms("東京ディズニーシー新エリア開業", &set(["東京", "開業"])),
            set(["ディズニーシー", "エリア"])
        );
    }

    #[test]
    fn japanese_terms_keep_two_to_ten_characters() {
        let empty = BTreeSet::new();
        assert!(japanese_terms("車と猫", &empty).is_empty());
        assert_eq!(japanese_terms("アイウエオカキクケコサ", &empty), set([]));
        assert_eq!(
            japanese_terms("コンピューター・サイエンス", &empty),
            set(["コンピューター", "サイエンス"])
        );
    }

    #[test]
    fn two_shared_japanese_terms_join_a_story() {
        let items = vec![
            item("a", "https://a.example/1", "京都市が宿泊税を引き上げ", 100),
            item(
                "b",
                "https://b.example/2",
                "宿泊税、京都市で最大1万円に",
                200,
            ),
        ];
        assert_eq!(cluster(&items, &stop(&[]), WINDOW, JP_ON).len(), 1);
        assert_eq!(
            cluster(&items, &stop(&[]), WINDOW, ClusterOptions::default()).len(),
            2
        );
        let s = cluster(&items, &stop(&[]), WINDOW, JP_ON);
        assert_eq!(s[0].strong_parts.len(), 2, "names alone are not strong");
    }

    #[test]
    fn shared_terms_are_strong_only_within_the_corroboration_time() {
        let timed = ClusterOptions {
            term_corroboration_secs: Some(150),
            ..JP_ON
        };
        let at = |b_at| {
            vec![
                item("a", "https://a.example/1", "京都市が宿泊税を引き上げ", 100),
                item(
                    "b",
                    "https://b.example/2",
                    "宿泊税、京都市で最大1万円に",
                    b_at,
                ),
            ]
        };
        let near = cluster(&at(250), &stop(&[]), WINDOW, timed);
        assert_eq!(near.len(), 1);
        assert_eq!(near[0].strong_parts.len(), 1, "within the time: strong");
        let far = cluster(&at(251), &stop(&[]), WINDOW, timed);
        assert_eq!(far.len(), 1, "still one story");
        assert_eq!(far[0].strong_parts.len(), 2, "beyond the time: names only");
    }

    #[test]
    fn one_shared_japanese_term_does_not_join() {
        let items = vec![
            item("a", "https://a.example/1", "北陸新幹線の新駅", 100),
            item("b", "https://b.example/2", "北陸新幹線が延伸", 200),
        ];
        assert_eq!(cluster(&items, &stop(&[]), WINDOW, JP_ON).len(), 2);
    }

    #[test]
    fn japanese_stop_terms_do_not_join() {
        let items = vec![
            item("a", "https://a.example/1", "京都市が宿泊税を引き上げ", 100),
            item(
                "b",
                "https://b.example/2",
                "宿泊税、京都市で最大1万円に",
                200,
            ),
        ];
        assert_eq!(cluster(&items, &stop(&["京都市"]), WINDOW, JP_ON).len(), 2);
    }

    fn terms(title: &str) -> Vec<String> {
        distinctive_terms(title, &real_stop()).into_iter().collect()
    }

    #[test]
    fn same_url_from_two_feeds_is_one_story() {
        let items = vec![
            item("a", "https://openai.com/index/x", "Intro", 100),
            item("b", "https://openai.com/index/x", "Intro again", 200),
        ];
        let stories = cluster(&items, &stop(&[]), WINDOW, ClusterOptions::default());
        assert_eq!(ids(&stories), vec![vec!["a", "b"]]);
    }

    #[test]
    fn press_linking_to_announcement_joins_it() {
        let mut press = item("p", "https://news.example/story", "A new model", 500);
        press.links = vec![Url::parse("https://openai.com/index/x").unwrap()];
        let items = vec![
            item("o", "https://openai.com/index/x", "Introducing", 100),
            press,
            item("z", "https://other.example/unrelated", "Weather", 100),
        ];
        let stories = cluster(&items, &stop(&[]), WINDOW, ClusterOptions::default());
        assert_eq!(stories.len(), 2);
        assert!(stories.iter().any(|s| s.items == vec!["o", "p"]));
    }

    #[test]
    fn japanese_title_joins_by_version_term() {
        let items = vec![
            item("jp", "https://jp.example/a", "OpenAI、GPT-5.5を発表", 1000),
            item("en", "https://openai.com/b", "Introducing GPT-5.5", 2000),
        ];
        let stories = cluster(&items, &real_stop(), WINDOW, ClusterOptions::default());
        assert_eq!(stories.len(), 1);
        assert!(stories[0].terms.contains("gpt-5.5"));
    }

    #[test]
    fn company_name_alone_does_not_join() {
        let items = vec![
            item("a", "https://x.example/a", "OpenAI hires CFO", 100),
            item("b", "https://y.example/b", "OpenAI ships GPT-5.5", 200),
        ];
        assert_eq!(
            cluster(
                &items,
                &stop(&["openai"]),
                WINDOW,
                ClusterOptions::default()
            )
            .len(),
            2
        );
        // The shipped data must hold the same line.
        assert_eq!(
            cluster(&items, &real_stop(), WINDOW, ClusterOptions::default()).len(),
            2
        );
    }

    #[test]
    fn terms_older_than_window_do_not_join() {
        let a = item("a", "https://x.example/a", "GPT-5.5 lands", 0);
        let b = item("b", "https://y.example/b", "GPT-5.5 review", WINDOW + 1);
        let c = item("c", "https://z.example/c", "GPT-5.5 review", WINDOW);
        assert_eq!(
            cluster(
                &[a.clone(), b],
                &stop(&[]),
                WINDOW,
                ClusterOptions::default()
            )
            .len(),
            2
        );
        assert_eq!(
            cluster(&[a, c], &stop(&[]), WINDOW, ClusterOptions::default()).len(),
            1
        );
    }

    #[test]
    fn cluster_is_order_independent() {
        let mut items = vec![
            item("a", "https://x.example/a", "GPT-5.5 lands", 100),
            item("b", "https://y.example/b", "Notes on GPT-5.5", 200),
            item("c", "https://z.example/c", "DeepSeek V4 out", 300),
            item("d", "https://w.example/d", "DeepSeek V4 tested", 400),
            item("e", "https://v.example/e", "nothing here", 500),
        ];
        let expected = cluster(&items, &stop(&[]), WINDOW, ClusterOptions::default());
        for rotate in 0..items.len() {
            items.rotate_left(1);
            assert_eq!(
                cluster(&items, &stop(&[]), WINDOW, ClusterOptions::default()),
                expected,
                "{rotate}"
            );
        }
        items.reverse();
        assert_eq!(
            cluster(&items, &stop(&[]), WINDOW, ClusterOptions::default()),
            expected
        );
    }

    #[test]
    fn story_without_primary_has_none() {
        let mut p = item("p", "https://openai.com/a", "x", 200);
        p.is_primary = true;
        let mut q = item("q", "https://openai.com/a", "x", 100);
        q.is_primary = true;
        let plain = item("n", "https://news.example/a", "x", 50);
        let none = cluster(
            std::slice::from_ref(&plain),
            &stop(&[]),
            WINDOW,
            ClusterOptions::default(),
        );
        assert_eq!(none[0].primary_item, None);
        let mut linked = plain;
        linked.links = vec![p.canonical_url.clone()];
        let s = cluster(
            &[linked, p, q],
            &stop(&[]),
            WINDOW,
            ClusterOptions::default(),
        );
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].primary_item.as_deref(), Some("q"));
    }

    #[test]
    fn key_is_stable_when_a_later_item_joins() {
        let first = item("a", "https://m.example/m", "GPT-5.5 lands", 100);
        let before = cluster(
            std::slice::from_ref(&first),
            &stop(&[]),
            WINDOW,
            ClusterOptions::default(),
        );
        let later = item("b", "https://a.example/a", "GPT-5.5 again", 200);
        let after = cluster(
            &[first, later],
            &stop(&[]),
            WINDOW,
            ClusterOptions::default(),
        );
        assert_eq!(after.len(), 1);
        assert_eq!(before[0].key, after[0].key);
        assert_eq!(before[0].key.len(), 16);
    }

    #[test]
    fn output_is_sorted_and_edge_inputs_are_safe() {
        assert!(cluster(&[], &stop(&[]), WINDOW, ClusterOptions::default()).is_empty());
        let items = vec![
            item("b", "https://x.example/1", "same", 100),
            item("a", "https://x.example/1", "same", 100),
        ];
        let s = cluster(&items, &stop(&[]), WINDOW, ClusterOptions::default());
        assert_eq!(ids(&s), vec![vec!["a", "b"]]);
        let many = vec![
            item("1", "https://x.example/1", "plain words", 1),
            item("2", "https://x.example/2", "more words", 2),
        ];
        let s = cluster(&many, &stop(&[]), WINDOW, ClusterOptions::default());
        assert_eq!(s.len(), 2);
        assert!(s[0].key < s[1].key);
        assert!(s[0].terms.is_empty());
    }

    #[test]
    fn term_scanning_rules() {
        assert_eq!(terms("OpenAI、GPT-5.5を発表"), vec!["gpt-5.5"]);
        assert_eq!(terms("OpenAI released GPT-5."), vec!["gpt-5"]);
        assert_eq!(terms("Llama 4.1 is out"), vec!["llama 4.1"]);
        assert_eq!(terms("Llama 4 is out"), vec!["llama 4"]);
        assert_eq!(terms("Llama 4.1."), vec!["llama 4.1"]);
        // DeepSeek is a stop term: the name alone names no one release.
        assert_eq!(
            terms("Gemini 3 and NotebookLM and DeepSeek"),
            vec!["gemini 3", "notebooklm"]
        );
        assert_eq!(terms("新しいモデルを発表"), Vec::<String>::new());
        assert_eq!(terms("o3 beats Claude"), vec!["o3"]);
        assert_eq!(terms("Claude 5o rocks"), vec!["claude 5o"]);
        assert_eq!(terms("Google shipped Gemini 3pro"), Vec::<String>::new());
        assert_ne!(terms("GPT-5.5"), terms("GPT-5"));
    }

    fn raw_stop() -> BTreeSet<String> {
        crate::news::shows::builtin_show(crate::news::shows::AI_SHOW)
            .unwrap()
            .cluster
            .stop_terms
            .iter()
            .cloned()
            .collect()
    }

    #[test]
    fn generic_phrases_with_numbers_do_not_join() {
        let pairs = [
            ("AI in 2026: what changes", "Robots in 2026 forecast"),
            ("Top 10 tools for writers", "Top 10 hiking trails"),
            ("Startup raises 6 billion", "Chipmaker raises 6 more"),
            ("Event on December 10", "Report due December 10"),
            ("Shares up 5% today", "Prices up 5% again"),
        ];
        for (n, (a, b)) in pairs.iter().enumerate() {
            let items = vec![
                item("a", &format!("https://x.example/{n}a"), a, 100),
                item("b", &format!("https://y.example/{n}b"), b, 200),
            ];
            assert_eq!(
                cluster(&items, &raw_stop(), WINDOW, ClusterOptions::default()).len(),
                2,
                "{a} / {b}"
            );
        }
    }

    #[test]
    fn real_versioned_names_still_join() {
        let pairs = [
            ("Google unveils Gemini 3", "Hands on with Gemini 3 today"),
            ("Meta ships Llama 4.1", "Llama 4.1 benchmarks"),
            ("Anthropic launches Claude 5", "Claude 5 reviewed"),
        ];
        for (n, (a, b)) in pairs.iter().enumerate() {
            let items = vec![
                item("a", &format!("https://x.example/{n}a"), a, 100),
                item("b", &format!("https://y.example/{n}b"), b, 200),
            ];
            assert_eq!(
                cluster(&items, &raw_stop(), WINDOW, ClusterOptions::default()).len(),
                1,
                "{a} / {b}"
            );
        }
    }

    #[test]
    fn one_shared_product_name_does_not_join() {
        let items = vec![
            item("a", "https://x.example/a", "ChatGPT gets group chats", 100),
            item(
                "b",
                "https://y.example/b",
                "Teachers ban ChatGPT in exams",
                200,
            ),
        ];
        // The shipped stop list drops the name ...
        assert_eq!(
            cluster(&items, &raw_stop(), WINDOW, ClusterOptions::default()).len(),
            2
        );
        // ... and one shared name is not enough on its own.
        assert_eq!(
            cluster(&items, &stop(&[]), WINDOW, ClusterOptions::default()).len(),
            2
        );
    }

    #[test]
    fn common_product_names_are_stop_terms() {
        for title in [
            "ChatGPT",
            "iPhone",
            "DeepSeek",
            "YouTube",
            "TypeScript",
            "macOS",
            "iOS",
            "iPad",
            "JavaScript",
            "LinkedIn",
            "WhatsApp",
            "TikTok",
            "PowerPoint",
            "PyTorch",
        ] {
            assert!(terms(title).is_empty(), "{title}");
        }
        // A platform version is not a news event; a model version is.
        assert!(terms("Windows 11 update").is_empty());
        assert!(terms("Android 16 beta").is_empty());
        assert!(terms("Q3 earnings, H1 results").is_empty());
        assert_eq!(terms("Gemini 3 is here"), vec!["gemini 3"]);
    }

    #[test]
    fn two_shared_names_or_one_version_term_join() {
        let names = vec![
            item(
                "a",
                "https://x.example/a",
                "NotebookLM reads PyTorch docs",
                100,
            ),
            item(
                "b",
                "https://y.example/b",
                "PyTorch docs land in NotebookLM",
                200,
            ),
        ];
        assert_eq!(
            cluster(&names, &stop(&[]), WINDOW, ClusterOptions::default()).len(),
            1
        );
        let version = vec![
            item("a", "https://x.example/a", "GPT-5.5 lands", 100),
            item("b", "https://y.example/b", "We tried GPT-5.5", 200),
        ];
        assert_eq!(
            cluster(&version, &stop(&[]), WINDOW, ClusterOptions::default()).len(),
            1
        );
    }

    #[test]
    fn strong_parts_keep_a_join_by_names_apart() {
        let items = vec![
            item(
                "a",
                "https://x.example/a",
                "NotebookLM and ChatGPT team up",
                100,
            ),
            item("b", "https://x.example/a", "Partnership news", 200),
            item(
                "c",
                "https://zenn.example/c",
                "ChatGPTとNotebookLMで勉強",
                300,
            ),
            item("d", "https://y.example/d", "GPT-5.5 lands", 400),
            item("e", "https://w.example/e", "GPT-5.5を試す", 500),
        ];
        let stories = cluster(&items, &stop(&[]), WINDOW, ClusterOptions::default());
        assert_eq!(ids(&stories).len(), 2);
        let names = stories.iter().find(|s| s.items.len() == 3).unwrap();
        assert_eq!(
            names.strong_parts,
            vec![
                vec!["a".to_string(), "b".to_string()],
                vec!["c".to_string()]
            ]
        );
        let version = stories.iter().find(|s| s.items.len() == 2).unwrap();
        assert_eq!(
            version.strong_parts,
            vec![vec!["d".to_string(), "e".to_string()]]
        );
    }

    #[test]
    fn stop_terms_match_whatever_the_caller_casing() {
        let mixed = stop(&["OpenAI"]);
        assert!(distinctive_terms("OpenAI hires CFO", &mixed).is_empty());
        let items = vec![
            item("a", "https://x.example/a", "OpenAI hires CFO", 100),
            item("b", "https://y.example/b", "OpenAI ships a thing", 200),
        ];
        assert_eq!(
            cluster(&items, &mixed, WINDOW, ClusterOptions::default()).len(),
            2
        );
    }
}
