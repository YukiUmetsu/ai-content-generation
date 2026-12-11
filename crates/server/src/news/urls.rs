//! URL canonicalization and primary-domain matching.

use url::{Host, Url};

const DROPPED_KEYS: [&str; 4] = ["fbclid", "gclid", "ref", "ref_src"];

/// Canonical form used to compare links: http(s) only, lowercase host without
/// `www.`, no fragment, tracking query keys removed, remaining keys sorted and
/// no trailing slash on non-root paths.
pub fn canonical_url(raw: &str) -> Option<Url> {
    let mut url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    url.set_fragment(None);
    if let Some(Host::Domain(host)) = url.host() {
        let host = host.to_ascii_lowercase();
        let stripped = host.strip_prefix("www.").filter(|rest| rest.contains('.'));
        url.set_host(Some(stripped.unwrap_or(&host))).ok()?;
    }
    url.host()?;

    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| {
            let key = key.to_ascii_lowercase();
            !key.starts_with("utm_") && !DROPPED_KEYS.contains(&key.as_str())
        })
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    pairs.sort();
    if pairs.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(&pairs);
    }

    let path = url.path();
    if path.len() > 1 && path.ends_with('/') {
        let trimmed = path.trim_end_matches('/');
        let trimmed = if trimmed.is_empty() { "/" } else { trimmed }.to_string();
        url.set_path(&trimmed);
    }
    Some(url)
}

/// True when the host equals one of `domains` or is a subdomain of one.
pub fn is_primary_domain(url: &Url, domains: &[String]) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    domains.iter().any(|domain| {
        let domain = domain.to_ascii_lowercase();
        host == domain || host.ends_with(&format!(".{domain}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_url_strips_tracking_and_www() {
        let url = canonical_url("https://www.Example.com/a/?utm_source=x&b=2&a=1#top").unwrap();
        assert_eq!(url.as_str(), "https://example.com/a?a=1&b=2");
        assert_eq!(
            canonical_url("https://example.com/?fbclid=1&ref=x")
                .unwrap()
                .as_str(),
            "https://example.com/"
        );
        assert!(canonical_url("ftp://example.com/").is_none());
        assert!(canonical_url("not a url").is_none());
    }

    #[test]
    fn primary_domain_matches_subdomains_only() {
        let domains = vec!["openai.com".to_string()];
        let check = |u: &str| is_primary_domain(&Url::parse(u).unwrap(), &domains);
        assert!(check("https://openai.com/x"));
        assert!(check("https://news.openai.com/x"));
        assert!(!check("https://notopenai.com/x"));
        assert!(!check("https://openai.com.evil.example/x"));
    }
}
