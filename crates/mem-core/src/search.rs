use std::collections::HashMap;

use chrono::Utc;

use crate::db::Database;
use crate::embedder::Embedder;
use crate::model::SearchResult;
use crate::Result;

/// Hybrid search combining semantic similarity, FTS5, and recency.
pub fn hybrid_search(
    db: &Database,
    embedder: &dyn Embedder,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchResult>> {
    let query_embedding = embedder.embed(query)?;

    // Fetch more candidates than the final limit for better merging
    let k = limit * 3;

    // -- Semantic path --
    let semantic_hits = db.search_semantic(&query_embedding, k)?;

    // Group by artifact: best distance per artifact, collect snippets
    let mut semantic_by_artifact: HashMap<i64, (f64, Vec<String>)> = HashMap::new();
    for (chunk_id, distance) in &semantic_hits {
        if let Ok((artifact, chunk_text)) = db.get_artifact_for_chunk(*chunk_id) {
            let entry = semantic_by_artifact
                .entry(artifact.id)
                .or_insert_with(|| (*distance, Vec::new()));
            if *distance < entry.0 {
                entry.0 = *distance;
            }
            if entry.1.len() < 2 {
                let snippet = truncate_snippet(&chunk_text, 200);
                entry.1.push(snippet);
            }
        }
    }

    // -- FTS path --
    let fts_results = db.search_fts(query, k).unwrap_or_default();

    // -- Merge & rerank --
    let mut candidates: HashMap<i64, SearchResult> = HashMap::new();
    let now = Utc::now();

    // Normalize semantic distances to [0, 1] similarity scores
    let max_dist = semantic_by_artifact
        .values()
        .map(|(d, _)| *d)
        .fold(f64::MIN, f64::max)
        .max(0.001);

    for (artifact_id, (distance, snippets)) in &semantic_by_artifact {
        if let Ok(artifact) = db.get_artifact(*artifact_id) {
            let semantic_score = 1.0 - (distance / max_dist);
            let days = (now - artifact.created_at).num_hours() as f64 / 24.0;
            let recency = 1.0 / (1.0 + days * 0.01);
            let score = 0.7 * semantic_score + 0.1 * recency;

            candidates.insert(
                *artifact_id,
                SearchResult {
                    id: artifact.id,
                    url: artifact.url,
                    title: artifact.title,
                    snippets: snippets.clone(),
                    note: artifact.note,
                    created_at: artifact.created_at,
                    score,
                },
            );
        }
    }

    // Normalize FTS scores
    let max_fts = fts_results
        .iter()
        .map(|r| r.score)
        .fold(f64::MIN, f64::max)
        .max(0.001);

    for fts in &fts_results {
        let fts_norm = fts.score / max_fts;
        let entry = candidates.entry(fts.id).or_insert_with(|| {
            let days = (now - fts.created_at).num_hours() as f64 / 24.0;
            let recency = 1.0 / (1.0 + days * 0.01);
            SearchResult {
                id: fts.id,
                url: fts.url.clone(),
                title: fts.title.clone(),
                snippets: fts.snippets.clone(),
                note: fts.note.clone(),
                created_at: fts.created_at,
                score: 0.1 * recency,
            }
        });
        entry.score += 0.2 * fts_norm;
        // Merge FTS snippets if semantic didn't produce any
        if entry.snippets.is_empty() {
            entry.snippets.clone_from(&fts.snippets);
        }
    }

    let mut results: Vec<SearchResult> = candidates.into_values().collect();
    results.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    results.truncate(limit);

    Ok(results)
}

fn truncate_snippet(text: &str, max_chars: usize) -> String {
    let byte_limit = text
        .char_indices()
        .nth(max_chars)
        .map(|(i, _)| i)
        .unwrap_or(text.len());

    if byte_limit >= text.len() {
        text.to_string()
    } else {
        let boundary = text[..byte_limit]
            .rfind(char::is_whitespace)
            .unwrap_or(byte_limit);
        format!("{}...", &text[..boundary])
    }
}
