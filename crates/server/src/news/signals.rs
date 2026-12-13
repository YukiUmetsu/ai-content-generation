//! Hacker News attention signal: a story's points per hour.
//!
//! Hit text is untrusted. Only the numeric fields, the id and the URL are read.

use rusqlite::{Connection, params};
use serde::Deserialize;
use url::Url;

use super::safe_http::{FetchError, FetchRequest, Fetched, SafeHttp};
use super::urls::canonical_url;

const MAX_BYTES: usize = 500_000;

/// The default Algolia host; `NewsDeps` overrides it in tests.
pub const DEFAULT_HN_BASE: &str = "https://hn.algolia.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HnHit {
    pub object_id: String,
    pub points: u32,
    pub comments: u32,
    /// Unix seconds.
    pub created_at: i64,
}

#[derive(Deserialize)]
struct SearchResponse {
    hits: Vec<RawHit>,
}

#[derive(Deserialize)]
struct RawHit {
    #[serde(rename = "objectID")]
    object_id: Option<String>,
    points: Option<u32>,
    num_comments: Option<u32>,
    created_at_i: Option<i64>,
    url: Option<String>,
}

/// Looks the story URL up on Hacker News. `Ok(None)` when no hit matches or
/// the body is not the expected JSON. The caller treats `Err` as `None` too.
pub async fn hn_for_url(
    http: &SafeHttp,
    base: &Url,
    url: &Url,
) -> Result<Option<HnHit>, FetchError> {
    let mut search = base
        .join("api/v1/search")
        .map_err(|_| FetchError::Network)?;
    search
        .query_pairs_mut()
        .append_pair("query", url.as_str())
        .append_pair("restrictSearchableAttributes", "url")
        .append_pair("tags", "story")
        .append_pair("hitsPerPage", "5");
    let fetched = http
        .get(FetchRequest {
            url: &search,
            max_bytes: MAX_BYTES,
            etag: None,
            last_modified: None,
            accept: "application/json",
        })
        .await?;
    let Fetched::Body { bytes, .. } = fetched else {
        return Ok(None);
    };
    let Ok(parsed) = serde_json::from_slice::<SearchResponse>(&bytes) else {
        return Ok(None);
    };
    let Some(wanted) = canonical_url(url.as_str()) else {
        return Ok(None);
    };
    let best = parsed
        .hits
        .into_iter()
        .filter_map(|raw| {
            let hit_url = canonical_url(raw.url.as_deref()?)?;
            if hit_url != wanted {
                return None;
            }
            Some(HnHit {
                object_id: raw.object_id.filter(|id| !id.trim().is_empty())?,
                points: raw.points.unwrap_or(0),
                comments: raw.num_comments.unwrap_or(0),
                created_at: raw.created_at_i?,
            })
        })
        // Most points; ties go to the earliest post, then the smaller id.
        .min_by(|a, b| {
            b.points
                .cmp(&a.points)
                .then(a.created_at.cmp(&b.created_at))
                .then(a.object_id.cmp(&b.object_id))
        });
    Ok(best)
}

/// Points per hour since the post, with the age floored at one hour.
pub fn points_per_hour(hit: &HnHit, now: i64) -> f64 {
    let hours = (now.saturating_sub(hit.created_at) as f64 / 3600.0).max(1.0);
    f64::from(hit.points) / hours
}

/// Stores one observation. Recording again at the same `now` replaces it.
pub fn record(
    conn: &Connection,
    item_id: &str,
    hit: &HnHit,
    now: i64,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT OR REPLACE INTO news_signals
            (item_id, provider, observed_at, points, comments, external_id, external_created_at)
         VALUES (?1, 'hn', ?2, ?3, ?4, ?5, ?6)",
        params![
            item_id,
            now,
            hit.points,
            hit.comments,
            hit.object_id,
            hit.created_at
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const HN_JSON: &str = include_str!("../../tests/fixtures/news/hn-search.json");

    /// Serves one canned reply on loopback and records the raw request lines.
    async fn stub(status: &str, content_type: &str, body: &str) -> (Url, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                log.lock()
                    .unwrap()
                    .push(request.lines().next().unwrap_or("").to_string());
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        (Url::parse(&format!("http://{addr}/")).unwrap(), seen)
    }

    fn story() -> Url {
        Url::parse("https://example.com/post").unwrap()
    }

    fn hit(points: u32, created_at: i64) -> HnHit {
        HnHit {
            object_id: "1".to_string(),
            points,
            comments: 0,
            created_at,
        }
    }

    #[tokio::test]
    async fn picks_matching_hit_with_most_points() {
        let (base, seen) = stub("200 OK", "application/json", HN_JSON).await;
        let http = SafeHttp::for_testing().unwrap();
        let found = hn_for_url(&http, &base, &story()).await.unwrap().unwrap();
        // 50 points beats 12; the 50-point tie goes to id 200 over 300; the
        // other-URL, null-URL and missing-URL hits never count.
        assert_eq!(found.object_id, "200");
        assert_eq!(found.points, 50);
        assert_eq!(found.comments, 9);
        assert_eq!(found.created_at, 1_765_403_600);
        let line = seen.lock().unwrap()[0].clone();
        assert!(
            line.contains("query=https%3A%2F%2Fexample.com%2Fpost&"),
            "{line}"
        );
        assert!(line.contains("restrictSearchableAttributes=url"), "{line}");
        assert!(line.contains("tags=story"), "{line}");
        assert!(line.contains("hitsPerPage=5"), "{line}");
    }

    #[tokio::test]
    async fn tie_on_points_prefers_earliest_post() {
        let body = r#"{"hits":[
            {"objectID":"b","points":5,"created_at_i":200,"url":"https://example.com/post"},
            {"objectID":"a","points":5,"created_at_i":100,"url":"https://example.com/post"}]}"#;
        let (base, _) = stub("200 OK", "application/json", body).await;
        let http = SafeHttp::for_testing().unwrap();
        let found = hn_for_url(&http, &base, &story()).await.unwrap().unwrap();
        assert_eq!((found.object_id.as_str(), found.comments), ("a", 0));
    }

    #[tokio::test]
    async fn no_matching_url_is_none() {
        let body = r#"{"hits":[{"objectID":"1","points":9,"created_at_i":1,"url":"https://example.com/other"},
            {"objectID":"2","points":9,"created_at_i":1,"url":null}]}"#;
        let (base, _) = stub("200 OK", "application/json", body).await;
        let http = SafeHttp::for_testing().unwrap();
        assert_eq!(hn_for_url(&http, &base, &story()).await.unwrap(), None);
    }

    #[tokio::test]
    async fn bad_bodies_and_statuses_never_panic() {
        let http = SafeHttp::for_testing().unwrap();
        for body in ["<html>nope</html>", r#"{"hits":"x"}"#, "[]", ""] {
            let (base, _) = stub("200 OK", "application/json", body).await;
            assert_eq!(hn_for_url(&http, &base, &story()).await.unwrap(), None);
        }
        let (base, _) = stub("503 Service Unavailable", "text/plain", "down").await;
        assert!(hn_for_url(&http, &base, &story()).await.is_err());
    }

    #[test]
    fn velocity_floors_age_at_one_hour() {
        let created = 1_000_000;
        // 30 minutes old counts as one hour.
        assert_eq!(points_per_hour(&hit(40, created), created + 1_800), 40.0);
        // Four hours old.
        assert_eq!(points_per_hour(&hit(40, created), created + 4 * 3600), 10.0);
    }

    #[test]
    fn future_created_at_floors_at_one_hour() {
        let v = points_per_hour(&hit(40, 2_000_000), 1_000_000);
        assert_eq!(v, 40.0);
        assert!(v.is_finite());
    }

    #[test]
    fn hostile_timestamps_do_not_overflow() {
        for created in [i64::MIN, i64::MAX] {
            for now in [i64::MIN, 0, i64::MAX] {
                let v = points_per_hour(&hit(40, created), now);
                assert!(v.is_finite() && v >= 0.0, "{created} {now} {v}");
            }
        }
        // A far-past post is almost zero velocity, a far-future one floors at one hour.
        assert!(points_per_hour(&hit(40, i64::MIN), 0) < 1e-9);
        assert_eq!(points_per_hour(&hit(40, i64::MAX), 0), 40.0);
    }

    #[test]
    fn record_writes_one_row_and_repeats_at_same_time() {
        let dir = tempfile::tempdir().unwrap();
        let mut conn = db::open(dir.path().join("news.db")).unwrap();
        db::migrate(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO news_sources(id,name,url,lens,language,capture_pages,poll_active_minutes,poll_idle_minutes)
             VALUES('s1','S','https://example.com/feed','official','en',1,10,60)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO news_items(id,source_id,guid,canonical_url,title,first_seen_at,language,is_primary,capture_state)
             VALUES('i1','s1','g1','https://example.com/post','T',1,'en',0,'pending')",
            [],
        )
        .unwrap();
        record(&conn, "i1", &hit(10, 5), 100).unwrap();
        record(&conn, "i1", &hit(25, 5), 100).unwrap();
        record(&conn, "i1", &hit(30, 5), 200).unwrap();
        let rows: Vec<(String, i64, i64)> = conn
            .prepare("SELECT provider, observed_at, points FROM news_signals ORDER BY observed_at")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![("hn".to_string(), 100, 25), ("hn".to_string(), 200, 30)]
        );
    }
}
