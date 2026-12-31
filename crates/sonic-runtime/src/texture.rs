//! Search by texture: tracks that sound alike at any given moment, whatever
//! their dynamics. It needs only a few windows of a track, so it works as soon
//! as the quick first pass has reached it (ADR-017).

use std::collections::BTreeMap;

use serde::Serialize;
use sonic_catalog::{TextureRow, TrackRecord};
use sonic_core::similarity::vector::texture_vector;
use sonic_core::similarity::{MIN_POINTS, Normalizer, contributions, nearest};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextureMatch {
    pub track_id: String,
    pub title: String,
    pub artist: Option<String>,
    pub distance: f64,
    /// Share of squared distance per feature group, summing to 1.
    pub contributions: BTreeMap<&'static str, f64>,
    /// `preview` when the match was heard in a few windows only.
    pub coverage: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextureSearch {
    /// `none`, `preview` or `full`: what the query track was measured from.
    pub coverage: String,
    /// Other tracks that could be compared. Below [`Self::needed`] there is no
    /// basis for a distance, and no matches are given.
    pub compared: usize,
    pub needed: usize,
    pub matches: Vec<TextureMatch>,
}

/// The `k` tracks closest in texture to `track`.
pub(crate) fn search(track: &TrackRecord, rows: &[TextureRow], k: usize) -> TextureSearch {
    let (rows, raw): (Vec<&TextureRow>, Vec<Vec<f64>>) = rows
        .iter()
        .filter_map(|r| Some((r, texture_vector(&r.features).ok()?)))
        .unzip();
    let query = rows.iter().position(|r| r.track_id == track.id);
    let mut found = TextureSearch {
        coverage: query.map_or("none", |q| rows[q].coverage).to_owned(),
        compared: rows.len() - usize::from(query.is_some()),
        needed: MIN_POINTS - 1,
        matches: Vec::new(),
    };
    let (Some(query), true) = (query, rows.len() >= MIN_POINTS) else {
        return found;
    };
    let Some(space) = Normalizer::fit(&raw) else {
        return found;
    };
    let points: Vec<Vec<f64>> = raw.iter().map(|v| space.apply(v)).collect();
    let weights = space.weights();
    found.matches = nearest(&points, query, k, &weights)
        .into_iter()
        .map(|n| {
            let r = rows[n.index];
            let mut contributions = contributions(&points[query], &points[n.index], &weights);
            contributions.remove("Dynamics");
            TextureMatch {
                track_id: r.track_id.clone(),
                title: r.title.clone(),
                artist: r.artist.clone(),
                distance: n.distance,
                contributions,
                coverage: r.coverage.to_owned(),
            }
        })
        .collect();
    found
}
