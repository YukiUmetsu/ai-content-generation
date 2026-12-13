//! Writes an `EvidenceBundle` into the source tables.
//!
//! Records are keyed by `canonical_uri` and versions by
//! `(source_id, content_sha256, parser_version)`, so writing the same bytes
//! again changes nothing and new bytes become a new version of the same record.

use contentgen_core::{DomainError, EvidenceBundle, Validate};
use rusqlite::{OptionalExtension, Transaction, params};

#[derive(Debug, thiserror::Error)]
pub enum EvidenceStoreError {
    #[error("invalid evidence bundle: {0}")]
    Invalid(#[from] DomainError),

    #[error("evidence encoding failed: {0}")]
    Encode(#[from] serde_json::Error),

    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InsertedVersion {
    pub source_id: String,
    pub version_id: String,
    /// False when this exact content was already stored for the record.
    pub created: bool,
}

fn enum_text<T: serde::Serialize>(value: &T) -> Result<String, EvidenceStoreError> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(text) => Ok(text),
        other => Ok(other.to_string()),
    }
}

pub fn insert_bundle(
    tx: &Transaction,
    bundle: &EvidenceBundle,
) -> Result<InsertedVersion, EvidenceStoreError> {
    bundle.validate()?;
    let source = &bundle.source;
    let version = &bundle.version;

    let existing_source: Option<String> = tx
        .query_row(
            "SELECT id FROM source_records WHERE canonical_uri = ?1",
            [&source.canonical_uri],
            |row| row.get(0),
        )
        .optional()?;
    let source_id = match existing_source {
        Some(id) => id,
        None => {
            tx.execute(
                "INSERT INTO source_records(id, schema_version, source_kind, canonical_uri, title,
                    publisher, rights_status, metadata_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    source.id,
                    source.schema_version,
                    enum_text(&source.source_kind)?,
                    source.canonical_uri,
                    source.title,
                    source.publisher,
                    enum_text(&source.rights_status)?,
                    serde_json::to_string(&source.metadata)?,
                    source.created_at,
                ],
            )?;
            source.id.clone()
        }
    };

    let existing_version: Option<String> = tx
        .query_row(
            "SELECT id FROM source_versions
             WHERE source_id = ?1 AND content_sha256 = ?2 AND parser_version = ?3",
            params![source_id, version.content_sha256, version.parser_version],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(version_id) = existing_version {
        return Ok(InsertedVersion {
            source_id,
            version_id,
            created: false,
        });
    }

    tx.execute(
        "INSERT INTO source_versions(id, schema_version, source_id, content_sha256, retrieved_at,
            media_type, byte_size, parser_version, raw_artifact_id, metadata_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            version.id,
            version.schema_version,
            source_id,
            version.content_sha256,
            version.retrieved_at,
            version.media_type,
            version.byte_size as i64,
            version.parser_version,
            version.raw_artifact_id,
            serde_json::to_string(&version.metadata)?,
            version.created_at,
        ],
    )?;
    for passage in &bundle.passages {
        tx.execute(
            "INSERT INTO source_passages(id, schema_version, source_version_id, passage_order,
                locator_kind, locator_json, language, body, body_sha256, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                passage.id,
                passage.schema_version,
                version.id,
                passage.passage_order,
                passage.locator.kind(),
                serde_json::to_string(&passage.locator)?,
                passage.language,
                passage.body,
                passage.body_sha256,
                passage.created_at,
            ],
        )?;
    }
    Ok(InsertedVersion {
        source_id,
        version_id: version.id.clone(),
        created: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use contentgen_core::{
        EVIDENCE_SCHEMA_VERSION, EvidenceBundle, PassageLocator, RightsStatus, SourceKind,
        sha256_hex,
    };
    use std::collections::BTreeMap;

    fn bundle(uri: &str, content: &str, source_id: &str, version_id: &str) -> EvidenceBundle {
        let body = format!("passage of {content}");
        let created = "2026-12-10T19:00:00Z".to_string();
        EvidenceBundle {
            schema_version: 1,
            source: contentgen_core::SourceRecord {
                schema_version: EVIDENCE_SCHEMA_VERSION,
                id: source_id.into(),
                source_kind: SourceKind::Web,
                canonical_uri: uri.into(),
                title: "Title".into(),
                publisher: None,
                rights_status: RightsStatus::Unknown,
                created_at: created.clone(),
                metadata: BTreeMap::new(),
            },
            version: contentgen_core::SourceVersion {
                schema_version: EVIDENCE_SCHEMA_VERSION,
                id: version_id.into(),
                source_id: source_id.into(),
                content_sha256: sha256_hex(content.as_bytes()),
                retrieved_at: created.clone(),
                media_type: "text/html".into(),
                byte_size: content.len() as u64,
                parser_version: "news-capture/1".into(),
                raw_artifact_id: None,
                created_at: created.clone(),
                metadata: BTreeMap::new(),
            },
            passages: vec![contentgen_core::SourcePassage {
                schema_version: EVIDENCE_SCHEMA_VERSION,
                id: format!("{version_id}_p0"),
                source_version_id: version_id.into(),
                passage_order: 0,
                locator: PassageLocator::CharOffset {
                    start: 0,
                    end: body.chars().count() as u64,
                },
                language: "en".into(),
                body_sha256: sha256_hex(body.as_bytes()),
                body,
                created_at: created,
            }],
        }
    }

    fn count(conn: &rusqlite::Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    fn migrated() -> rusqlite::Connection {
        let mut conn = db::open_in_memory().unwrap();
        db::migrate(&mut conn).unwrap();
        conn
    }

    #[test]
    fn insert_bundle_is_idempotent_by_content() {
        let mut conn = migrated();
        let first = bundle("https://example.com/a", "one", "src_a", "ver_a");
        let tx = conn.transaction().unwrap();
        let a = insert_bundle(&tx, &first).unwrap();
        tx.commit().unwrap();
        assert!(a.created);

        let again = bundle("https://example.com/a", "one", "src_other", "ver_other");
        let tx = conn.transaction().unwrap();
        let b = insert_bundle(&tx, &again).unwrap();
        tx.commit().unwrap();
        assert!(!b.created);
        assert_eq!((&a.source_id, &a.version_id), (&b.source_id, &b.version_id));
        assert_eq!(count(&conn, "source_versions"), 1);
        assert_eq!(count(&conn, "source_records"), 1);
        assert_eq!(count(&conn, "source_passages"), 1);
    }

    #[test]
    fn new_content_makes_a_new_version_of_the_same_record() {
        let mut conn = migrated();
        let tx = conn.transaction().unwrap();
        let a = insert_bundle(
            &tx,
            &bundle("https://example.com/a", "one", "src_a", "ver_a"),
        )
        .unwrap();
        let b = insert_bundle(
            &tx,
            &bundle("https://example.com/a", "two", "src_b", "ver_b"),
        )
        .unwrap();
        tx.commit().unwrap();
        assert!(a.created && b.created);
        assert_eq!(a.source_id, b.source_id);
        assert_eq!(a.source_id, "src_a");
        assert_ne!(a.version_id, b.version_id);
        assert_eq!(count(&conn, "source_records"), 1);
        assert_eq!(count(&conn, "source_versions"), 2);
        assert_eq!(count(&conn, "source_passages"), 2);
        let owner: String = conn
            .query_row(
                "SELECT source_id FROM source_versions WHERE id='ver_b'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(owner, "src_a");
    }

    #[test]
    fn invalid_bundle_is_rejected_before_writing() {
        let mut conn = migrated();
        let mut bad = bundle("https://example.com/a", "one", "src_a", "ver_a");
        bad.passages[0].body_sha256 = sha256_hex(b"different");
        let tx = conn.transaction().unwrap();
        assert!(matches!(
            insert_bundle(&tx, &bad),
            Err(EvidenceStoreError::Invalid(_))
        ));
        tx.commit().unwrap();
        assert_eq!(count(&conn, "source_records"), 0);
    }
}
