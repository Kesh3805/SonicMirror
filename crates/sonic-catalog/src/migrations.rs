//! Ordered, embedded schema migrations tracked by `PRAGMA user_version`.

use rusqlite::Connection;

use crate::{CatalogError, Result};

/// Migrations in order. Index `i` upgrades the schema from version `i` to `i + 1`.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_initial_schema.sql"),
    include_str!("../migrations/0002_atlas_snapshots.sql"),
    include_str!("../migrations/0003_collections.sql"),
    include_str!("../migrations/0004_sources_and_jobs.sql"),
    include_str!("../migrations/0005_albums_and_moves.sql"),
    include_str!("../migrations/0006_scouts.sql"),
    include_str!("../migrations/0007_feature_conditions.sql"),
    include_str!("../migrations/0008_streams.sql"),
];

/// Latest schema version this build understands.
#[allow(clippy::cast_possible_truncation)] // a handful of migrations, checked at compile time
pub const LATEST: u32 = MIGRATIONS.len() as u32;

pub fn apply(conn: &mut Connection) -> Result<()> {
    let current: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if current > LATEST {
        return Err(CatalogError::Invalid(
            "catalog was created by a newer version of SonicMirror",
        ));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        let version =
            u32::try_from(index + 1).map_err(|_| CatalogError::Invalid("migration count"))?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_all_migrations_once() {
        let mut conn = Connection::open_in_memory().unwrap();
        apply(&mut conn).unwrap();
        apply(&mut conn).unwrap();
        let version: u32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, LATEST);
    }

    #[test]
    fn rebuilding_the_artifacts_keeps_them() {
        let mut conn = Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..7] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 7).unwrap();
        let hash = "a".repeat(64);
        conn.execute_batch(&format!(
            "INSERT INTO analysis_runs (id, cache_key, content_hash, engine_version,
                feature_schema_version, configuration_hash, configuration_json, status,
                completed_at_ms)
             VALUES ('r', '{hash}', '{hash}', 'e', 'f', '{hash}', '{{}}', 'complete', 1);
             INSERT INTO analysis_artifacts VALUES ('r', 'waveform', 1, 'w', '{hash}', 9, 1);"
        ))
        .unwrap();
        apply(&mut conn).unwrap();
        let kept: (String, i64) = conn
            .query_row(
                "SELECT relative_path, size_bytes FROM analysis_artifacts",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(kept, ("w".to_owned(), 9));
        // The new kind is allowed, others still are not, and runs still own them.
        let add = |kind: &str| {
            let sql = "INSERT INTO analysis_artifacts VALUES ('r', ?1, 1, 's', ?2, 9, 1)";
            conn.execute(sql, [kind, &hash])
        };
        assert!(add("streams").is_ok() && add("matrix").is_err());
        conn.execute_batch("PRAGMA foreign_keys = ON; DELETE FROM analysis_runs;")
            .unwrap();
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM analysis_artifacts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn refuses_newer_schema() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", LATEST + 1)
            .unwrap();
        assert!(matches!(apply(&mut conn), Err(CatalogError::Invalid(_))));
    }
}
