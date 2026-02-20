use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabArtifact {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub content_text: String,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactChunk {
    pub id: i64,
    pub artifact_id: i64,
    pub chunk_index: i32,
    pub chunk_text: String,
}

/// What the extension sends to POST /api/capture
#[derive(Debug, Clone, Deserialize)]
pub struct NewCapture {
    pub url: String,
    pub title: String,
    pub content_text: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub snippets: Vec<String>,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub score: f64,
}
