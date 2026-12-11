//! robots.txt, matched as RFC 9309 describes: the group for `ContentGenNews`
//! (else `*`), `Allow` and `Disallow` rules with `*` and `$`, the longest match
//! winning and `Allow` winning a tie. The file is untrusted data.

use std::collections::HashMap;

use url::Url;

use super::safe_http::{FetchError, FetchRequest, Fetched, SafeHttp};

const ROBOTS_MAX_BYTES: usize = 500_000;
const ROBOTS_ACCEPT: &str = "text/plain";
const ROBOTS_TTL_SECS: i64 = 86_400;
const ROBOTS_RETRY_SECS: i64 = 900;
const MAX_RULES: usize = 1_000;
const MAX_PATTERN_BYTES: usize = 1_024;
const AGENT_TOKEN: &str = "contentgennews";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    allow: bool,
    pattern: String,
}

/// The rules that apply to us, after group selection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RobotsRules {
    rules: Vec<Rule>,
}

/// Percent-encode non-ASCII and normalise existing escapes to upper case, so a
/// rule written in raw Japanese meets the encoded path `Url` produces.
fn encode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            out.push('%');
            out.push(bytes[i + 1].to_ascii_uppercase() as char);
            out.push(bytes[i + 2].to_ascii_uppercase() as char);
            i += 3;
        } else if b.is_ascii() && !b.is_ascii_control() && b != b' ' {
            out.push(b as char);
            i += 1;
        } else {
            out.push_str(&format!("%{b:02X}"));
            i += 1;
        }
    }
    out
}

/// Whether `pattern` (with `*` and a trailing `$`) matches the start of `target`.
fn pattern_matches(pattern: &str, target: &str) -> bool {
    let (body, anchored) = match pattern.strip_suffix('$') {
        Some(body) => (body, true),
        None => (pattern, false),
    };
    let parts: Vec<&str> = body.split('*').collect();
    let (first, rest) = (parts[0], &parts[1..]);
    let Some(mut tail) = target.strip_prefix(first) else {
        return false;
    };
    let Some((last, middle)) = rest.split_last() else {
        return !anchored || tail.is_empty();
    };
    for part in middle {
        match tail.find(part) {
            Some(at) => tail = &tail[at + part.len()..],
            None => return false,
        }
    }
    if anchored {
        tail.ends_with(last) && tail.len() >= last.len()
    } else {
        tail.contains(last)
    }
}

impl RobotsRules {
    /// Parse robots.txt text. Consecutive `User-agent` lines share a group; our own
    /// group wins over `*`; lines without a colon, comments and unknown directives
    /// are ignored, and an empty rule value matches nothing.
    pub fn parse(text: &str) -> Self {
        struct Group {
            ours: bool,
            star: bool,
            rules: Vec<Rule>,
        }
        let mut groups: Vec<Group> = Vec::new();
        let mut after_agent = false;
        for raw in text.trim_start_matches('\u{feff}').lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "user-agent" => {
                    let token = value.split('/').next().unwrap_or("").trim();
                    if !after_agent || groups.is_empty() {
                        groups.push(Group {
                            ours: false,
                            star: false,
                            rules: Vec::new(),
                        });
                    }
                    if let Some(group) = groups.last_mut() {
                        group.star |= token == "*";
                        group.ours |= token.eq_ignore_ascii_case(AGENT_TOKEN);
                    }
                    after_agent = true;
                }
                directive @ ("allow" | "disallow") => {
                    after_agent = false;
                    let pattern = encode(value);
                    if let Some(group) = groups.last_mut()
                        && !pattern.is_empty()
                        && pattern.len() <= MAX_PATTERN_BYTES
                        && group.rules.len() < MAX_RULES
                    {
                        group.rules.push(Rule {
                            allow: directive == "allow",
                            pattern,
                        });
                    }
                }
                _ => after_agent = false,
            }
        }
        let ours = groups.iter().any(|g| g.ours);
        let rules = groups
            .into_iter()
            .filter(|g| if ours { g.ours } else { g.star })
            .flat_map(|g| g.rules)
            .take(MAX_RULES)
            .collect();
        Self { rules }
    }

    /// `target` is the path plus `?query`, percent-encoded as `Url` gives it.
    pub fn allows(&self, target: &str) -> bool {
        let mut best: Option<(usize, bool)> = None;
        for rule in &self.rules {
            if !pattern_matches(&rule.pattern, target) {
                continue;
            }
            let len = rule.pattern.len();
            best = match best {
                Some((n, _)) if n > len => best,
                Some((n, true)) if n == len => best,
                _ => Some((len, rule.allow)),
            };
        }
        best.is_none_or(|(_, allow)| allow)
    }
}

/// What robots.txt says about one URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Robots {
    Allowed,
    Disallowed,
    /// The server answered robots.txt with a 5xx. RFC 9309 says to assume a
    /// complete disallow; it is asked again after `ROBOTS_RETRY_SECS`.
    /// `requested` is true when this check asked for robots.txt, and false
    /// when the answer came from the cache.
    Unavailable {
        requested: bool,
    },
}

/// Per-origin robots.txt answers, kept for 24 hours. A missing robots.txt
/// (4xx) means allowed and a 5xx means disallowed (RFC 9309). Any other
/// failure means allowed. A failure other than "not found" is remembered only
/// briefly so a dead host is not asked again for every item.
#[derive(Debug, Default)]
pub struct RobotsCache {
    /// `None` rules: the server answered with a 5xx.
    entries: HashMap<String, (i64, Option<RobotsRules>)>,
}

impl RobotsCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn check(&mut self, http: &SafeHttp, url: &Url, now: i64) -> Robots {
        let origin = url.origin().ascii_serialization();
        let fresh = self
            .entries
            .get(&origin)
            .is_some_and(|(expires, _)| now < *expires);
        if !fresh {
            let entry = match url.join("/robots.txt") {
                Ok(robots_url) => fetch_robots(http, &robots_url, now).await,
                Err(_) => (now + ROBOTS_RETRY_SECS, Some(RobotsRules::default())),
            };
            self.entries.insert(origin.clone(), entry);
        }
        let Some((_, rules)) = self.entries.get(&origin) else {
            return Robots::Allowed;
        };
        let Some(rules) = rules else {
            return Robots::Unavailable { requested: !fresh };
        };
        let target = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_string(),
        };
        if rules.allows(&target) {
            Robots::Allowed
        } else {
            Robots::Disallowed
        }
    }
}

async fn fetch_robots(http: &SafeHttp, url: &Url, now: i64) -> (i64, Option<RobotsRules>) {
    let result = http
        .get(FetchRequest {
            url,
            max_bytes: ROBOTS_MAX_BYTES,
            etag: None,
            last_modified: None,
            accept: ROBOTS_ACCEPT,
        })
        .await;
    match result {
        Ok(Fetched::Body { bytes, .. }) => (
            now + ROBOTS_TTL_SECS,
            Some(RobotsRules::parse(&String::from_utf8_lossy(&bytes))),
        ),
        Err(FetchError::Status(code)) if (400..500).contains(&code) => {
            (now + ROBOTS_TTL_SECS, Some(RobotsRules::default()))
        }
        Err(FetchError::Status(code)) if (500..600).contains(&code) => {
            (now + ROBOTS_RETRY_SECS, None)
        }
        _ => (now + ROBOTS_RETRY_SECS, Some(RobotsRules::default())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../tests/fixtures/news/robots-disallow.txt");

    fn rules(text: &str) -> RobotsRules {
        RobotsRules::parse(text)
    }

    #[test]
    fn fixture_blocks_prefixes_and_ignores_junk() {
        let r = rules(FIXTURE);
        assert!(!r.allows("/private/a"));
        assert!(!r.allows("/secret"));
        assert!(!r.allows("/secret/x?y=1"));
        assert!(r.allows("/public"));
        assert!(rules("Disallow: /orphan").allows("/orphan"));
        assert!(rules("\0\0not robots at all <html>").allows("/x"));
        assert!(rules("User-agent: other\nDisallow: /").allows("/x"));
    }

    #[test]
    fn wildcard_question_mark_blocks_any_query() {
        let r = rules("User-agent: *\nDisallow: /*?");
        assert!(!r.allows("/a?x=1"));
        assert!(!r.allows("/a/b?"));
        assert!(r.allows("/a/b"));
    }

    #[test]
    fn dollar_anchors_the_end() {
        let r = rules("User-agent: *\nDisallow: /*.pdf$");
        assert!(!r.allows("/files/a.pdf"));
        assert!(!r.allows("/a.pdf"));
        assert!(r.allows("/files/a.pdf?download=1"));
        assert!(r.allows("/files/a.pdfx"));
        assert!(!rules("User-agent: *\nDisallow: /end$").allows("/end"));
        assert!(rules("User-agent: *\nDisallow: /end$").allows("/end/more"));
    }

    #[test]
    fn longest_rule_wins_and_allow_wins_a_tie() {
        let r = rules("User-agent: *\nDisallow: /docs/\nAllow: /docs/public/");
        assert!(!r.allows("/docs/secret"));
        assert!(r.allows("/docs/public/page"));
        let tie = rules("User-agent: *\nDisallow: /same\nAllow: /same");
        assert!(tie.allows("/same"));
        let tie_reversed = rules("User-agent: *\nAllow: /same\nDisallow: /same");
        assert!(tie_reversed.allows("/same"));
        let longer_disallow = rules("User-agent: *\nAllow: /a\nDisallow: /a/b");
        assert!(!longer_disallow.allows("/a/b/c"));
        assert!(rules("User-agent: *\nDisallow:").allows("/anything"));
    }

    #[test]
    fn japanese_rule_matches_the_encoded_path() {
        let r = rules("User-agent: *\nDisallow: /記事/下書き");
        let url = Url::parse("https://example.jp/記事/下書き/1").unwrap();
        assert!(!r.allows(url.path()));
        let other = Url::parse("https://example.jp/記事/公開").unwrap();
        assert!(r.allows(other.path()));
        assert!(!rules("User-agent: *\nDisallow: /%e8%a8%98").allows(url.path()));
    }

    #[test]
    fn specific_agent_group_overrides_star_and_agents_share_groups() {
        let text = "User-agent: *\nDisallow: /\n\nUser-agent: Googlebot\nUser-agent: ContentGenNews\nAllow: /\nDisallow: /nope\n";
        let r = rules(text);
        assert!(r.allows("/anything"));
        assert!(!r.allows("/nope/x"));
        let only_star =
            rules("User-agent: Googlebot\nDisallow: /g\n\nUser-agent: *\nDisallow: /s\n");
        assert!(only_star.allows("/g"));
        assert!(!only_star.allows("/s"));
        assert!(rules("\u{feff}User-agent: contentgennews/1.0\nDisallow: /x").allows("/y"));
    }
}
