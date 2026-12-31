//! Recognising files that were moved or renamed.
//!
//! A track that went missing and a newer track with the same content digest
//! are one recording at a new path. The missing track keeps its identity, and
//! with it its collections and saved Atlas positions, and takes over the path.

use rusqlite::{OptionalExtension, Transaction, params};

use crate::Result;

/// The missing track that the file of `found` used to be, if there is one. A
/// file catalogued while the other was still in place is a copy, not a move.
/// Among several, one with the same file name wins.
fn origin_of(tx: &Transaction<'_>, found: &str) -> Result<Option<String>> {
    let mut stmt = tx.prepare_cached(
        "SELECT m.id, m.path_display, f.path_display
         FROM tracks f JOIN tracks m ON m.content_hash = f.content_hash
         WHERE f.id = ?1 AND f.availability = 'available'
            AND m.availability = 'missing' AND m.last_seen_at_ms < f.created_at_ms
         ORDER BY m.last_seen_at_ms DESC, m.id",
    )?;
    let rows = stmt.query_map([found], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let candidates = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let name = |p: &str| p.rsplit(['/', '\\']).next().map(str::to_lowercase);
    Ok(candidates
        .iter()
        .find(|(_, old, new)| name(old) == name(new))
        .or(candidates.first())
        .map(|(id, ..)| id.clone()))
}

/// If the file of `found` is a missing track at a new path, merge the two.
/// Returns the id the recording goes by from now on.
pub(crate) fn follow(tx: &Transaction<'_>, found: &str, now: i64) -> Result<String> {
    let Some(kept) = origin_of(tx, found)? else {
        return Ok(found.to_owned());
    };
    // Everything recorded for the new path moves over, except where the kept
    // track has its own.
    tx.execute(
        "UPDATE OR IGNORE collection_items SET track_id = ?1 WHERE track_id = ?2",
        params![kept, found],
    )?;
    tx.execute(
        "UPDATE OR REPLACE source_tracks SET track_id = ?1 WHERE track_id = ?2",
        params![kept, found],
    )?;
    tx.execute(
        "UPDATE OR REPLACE track_analysis SET track_id = ?1 WHERE track_id = ?2",
        params![kept, found],
    )?;
    tx.execute("DELETE FROM analysis_jobs WHERE track_id = ?1", [&kept])?;
    tx.execute(
        "UPDATE tracks SET
            (path_native, path_display, size_bytes, modified_at_ms, title, artist_display,
             album_display, album_artist, disc_number, track_number, tags_version, genre,
             release_year, duration_ms, sample_rate_hz, channel_count, codec, last_seen_at_ms)
            = (SELECT path_native, path_display, size_bytes, modified_at_ms, title,
             artist_display, album_display, album_artist, disc_number, track_number,
             tags_version, genre, release_year, duration_ms, sample_rate_hz, channel_count,
             codec, last_seen_at_ms FROM tracks WHERE id = ?2),
            availability = 'available', diagnostic_code = NULL, updated_at_ms = ?3
         WHERE id = ?1",
        params![kept, found, now],
    )?;
    // Paths are unique, so the old row has to go before its key is taken over.
    let key: Vec<u8> = tx.query_row(
        "DELETE FROM tracks WHERE id = ?1 RETURNING path_key",
        [found],
        |r| r.get(0),
    )?;
    tx.execute(
        "UPDATE tracks SET path_key = ?2 WHERE id = ?1",
        params![kept, key],
    )?;
    Ok(kept)
}

/// After tracks went missing, look for files with the same content that were
/// catalogued before they were noticed gone. Returns how many had only moved.
pub(crate) fn follow_missing(tx: &Transaction<'_>, missing: &[String], now: i64) -> Result<u64> {
    let mut moved = 0;
    for id in missing {
        let found: Option<String> = tx
            .prepare_cached(
                "SELECT f.id FROM tracks m JOIN tracks f ON f.content_hash = m.content_hash
                 WHERE m.id = ?1 AND m.availability = 'missing'
                    AND f.availability = 'available' AND f.created_at_ms > m.last_seen_at_ms
                 ORDER BY f.created_at_ms, f.id LIMIT 1",
            )?
            .query_row([id], |r| r.get(0))
            .optional()?;
        if let Some(found) = found {
            follow(tx, &found, now)?;
            moved += 1;
        }
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use sonic_core::domain::ContentDigest;

    use crate::sources::tests::file;
    use crate::{Catalog, Claim, FileFacts, Finished, NewAnalysis, ScanPass, Seen};

    /// Analyze everything queued, as if each file's audio were its size.
    fn measure(c: &mut Catalog) {
        while let Claim::Job(job) = c.claim_job().unwrap() {
            let hash = ContentDigest::of_bytes(&job.size_bytes.to_le_bytes());
            let new = NewAnalysis {
                cache_key: hash.as_str(),
                content_hash: &hash,
                engine_version: "e",
                feature_schema_version: sonic_core::analysis::FEATURE_SCHEMA_VERSION,
                configuration_json: "{}",
                features: &[],
                artifacts: &[],
            };
            let facts = FileFacts {
                content_hash: hash.clone(),
                duration_ms: 1,
            };
            c.complete_job(&job, &facts, &Finished::New(&new)).unwrap();
        }
    }

    /// Scan `/m`, finding exactly these files; returns how many had moved.
    fn scan(c: &mut Catalog, files: &[(&str, u64)]) -> u64 {
        // Times are compared in milliseconds.
        std::thread::sleep(std::time::Duration::from_millis(3));
        let source = c.request_scan(Path::new("/m")).unwrap();
        let pass = ScanPass {
            source_id: &source.id,
            generation: c.begin_scan(&source.id).unwrap(),
        };
        let seen: Vec<Seen> = files
            .iter()
            .map(|&(path, size)| {
                let mut f = file(path);
                f.size_bytes = size;
                Seen::File(Box::new(f))
            })
            .collect();
        c.register(&seen, Some(pass)).unwrap();
        let gone: Vec<String> = c.unseen(pass).unwrap().into_iter().map(|u| u.0).collect();
        c.finish_scan(&source.id, &gone).unwrap()
    }

    fn listed(c: &Catalog) -> Vec<(String, String, String)> {
        let mut all: Vec<_> = c
            .tracks()
            .unwrap()
            .into_iter()
            .map(|t| {
                (
                    t.path.to_string_lossy().into_owned(),
                    t.id,
                    t.availability + "/" + &t.analysis_state,
                )
            })
            .collect();
        all.sort();
        all
    }

    #[test]
    fn a_moved_file_keeps_its_identity_and_collections() {
        // Whether the new path is measured before or after the scan ends.
        for early in [false, true] {
            let mut c = Catalog::open_in_memory().unwrap();
            scan(&mut c, &[("/m/a.wav", 1), ("/m/b.wav", 2)]);
            measure(&mut c);
            let id = listed(&c)[0].1.clone();
            let folder = c
                .create_collection("Mine", std::slice::from_ref(&id))
                .unwrap()
                .id;

            if early {
                let mut moved = file("/m/new/a.wav");
                moved.size_bytes = 1;
                std::thread::sleep(std::time::Duration::from_millis(3));
                c.add(moved);
                measure(&mut c);
            }
            let moved = scan(&mut c, &[("/m/new/a.wav", 1), ("/m/b.wav", 2)]);
            assert_eq!(moved, u64::from(early));
            measure(&mut c);

            let tracks = listed(&c);
            assert_eq!(tracks.len(), 2, "{tracks:?}");
            assert_eq!(tracks[1].0, "/m/new/a.wav");
            assert_eq!(tracks[1].1, id);
            assert_eq!(tracks[1].2, "available/ready");
            assert_eq!(c.collection_tracks(&folder).unwrap()[0].id, id);
            // Settled: another scan finds nothing to do.
            scan(&mut c, &[("/m/new/a.wav", 1), ("/m/b.wav", 2)]);
            assert_eq!(listed(&c), tracks);
        }
    }

    #[test]
    fn losing_one_of_two_copies_is_not_a_move() {
        let mut c = Catalog::open_in_memory().unwrap();
        scan(&mut c, &[("/m/a.wav", 1), ("/m/copy.wav", 1)]);
        measure(&mut c);
        assert_eq!(scan(&mut c, &[("/m/copy.wav", 1)]), 0);
        let tracks = listed(&c);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].2, "missing/ready");
    }

    #[test]
    fn copies_that_move_together_are_told_apart_by_name() {
        let mut c = Catalog::open_in_memory().unwrap();
        scan(&mut c, &[("/m/a.wav", 1), ("/m/b.wav", 1)]);
        measure(&mut c);
        let before = listed(&c);
        scan(&mut c, &[("/m/x/a.wav", 1), ("/m/x/b.wav", 1)]);
        measure(&mut c);
        let after = listed(&c);
        assert_eq!(after.len(), 2);
        for (old, new) in before.iter().zip(&after) {
            assert_eq!(old.1, new.1);
        }
    }
}
