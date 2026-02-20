use std::path::Path;

use chrono::Utc;
use rusqlite::ffi::sqlite3_auto_extension;
use rusqlite::{params, Connection};
use sqlite_vec::sqlite3_vec_init;
use zerocopy::IntoBytes;

use crate::model::{ArtifactChunk, NewCapture, SearchResult, TabArtifact};
use crate::{Error, Result};

pub const EMBEDDING_DIM: usize = 384;

pub struct Database {
    conn: Connection,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS tab_artifacts (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    url          TEXT NOT NULL UNIQUE,
    title        TEXT NOT NULL,
    content_text TEXT NOT NULL,
    note         TEXT,
    created_at   TEXT NOT NULL DEFAULT (datetime('now')),
    source       TEXT NOT NULL DEFAULT 'browser'
);

CREATE TABLE IF NOT EXISTS artifact_chunks (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    artifact_id   INTEGER NOT NULL REFERENCES tab_artifacts(id) ON DELETE CASCADE,
    chunk_index   INTEGER NOT NULL,
    chunk_text    TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS artifacts_fts USING fts5(
    title, content_text,
    content='tab_artifacts', content_rowid='id'
);

-- Triggers to keep FTS index in sync with tab_artifacts
CREATE TRIGGER IF NOT EXISTS artifacts_fts_insert AFTER INSERT ON tab_artifacts BEGIN
    INSERT INTO artifacts_fts(rowid, title, content_text) VALUES (new.id, new.title, new.content_text);
END;

CREATE TRIGGER IF NOT EXISTS artifacts_fts_delete AFTER DELETE ON tab_artifacts BEGIN
    INSERT INTO artifacts_fts(artifacts_fts, rowid, title, content_text) VALUES ('delete', old.id, old.title, old.content_text);
END;

CREATE TRIGGER IF NOT EXISTS artifacts_fts_update AFTER UPDATE ON tab_artifacts BEGIN
    INSERT INTO artifacts_fts(artifacts_fts, rowid, title, content_text) VALUES ('delete', old.id, old.title, old.content_text);
    INSERT INTO artifacts_fts(rowid, title, content_text) VALUES (new.id, new.title, new.content_text);
END;
"#;

const VEC_SCHEMA: &str = r#"
CREATE VIRTUAL TABLE IF NOT EXISTS chunk_embeddings USING vec0(
    chunk_id INTEGER PRIMARY KEY,
    embedding float[384]
);
"#;

/// Register sqlite-vec as an auto-extension. Must be called before any Connection::open.
fn register_sqlite_vec() {
    unsafe {
        sqlite3_auto_extension(Some(std::mem::transmute(sqlite3_vec_init as *const ())));
    }
}

fn open_conn(conn: Connection) -> Result<Database> {
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")?;
    conn.execute_batch(SCHEMA)?;
    conn.execute_batch(VEC_SCHEMA)?;
    Ok(Database { conn })
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::Other(format!("failed to create db dir: {e}")))?;
        }
        register_sqlite_vec();
        let conn = Connection::open(path)?;
        open_conn(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        register_sqlite_vec();
        let conn = Connection::open_in_memory()?;
        open_conn(conn)
    }

    /// Insert a new captured tab. If the URL already exists, update the content.
    pub fn store_artifact(&self, capture: &NewCapture) -> Result<i64> {
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            r#"INSERT INTO tab_artifacts (url, title, content_text, note, created_at)
               VALUES (?1, ?2, ?3, ?4, ?5)
               ON CONFLICT(url) DO UPDATE SET
                   title = excluded.title,
                   content_text = excluded.content_text,
                   note = COALESCE(excluded.note, tab_artifacts.note),
                   created_at = excluded.created_at"#,
            params![capture.url, capture.title, capture.content_text, capture.note, now],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(id)
    }

    pub fn store_chunks(&self, artifact_id: i64, chunks: &[String]) -> Result<Vec<i64>> {
        self.conn.execute(
            "DELETE FROM artifact_chunks WHERE artifact_id = ?1",
            params![artifact_id],
        )?;

        let mut ids = Vec::with_capacity(chunks.len());
        let mut stmt = self.conn.prepare(
            "INSERT INTO artifact_chunks (artifact_id, chunk_index, chunk_text) VALUES (?1, ?2, ?3)",
        )?;
        for (i, chunk) in chunks.iter().enumerate() {
            stmt.execute(params![artifact_id, i as i32, chunk])?;
            ids.push(self.conn.last_insert_rowid());
        }
        Ok(ids)
    }

    /// Store embedding vectors for chunks. `chunk_ids` and `embeddings` must be parallel arrays.
    pub fn store_embeddings(
        &self,
        chunk_ids: &[i64],
        embeddings: &[Vec<f32>],
    ) -> Result<()> {
        // Remove any old embeddings for these chunk IDs
        for &cid in chunk_ids {
            self.conn.execute(
                "DELETE FROM chunk_embeddings WHERE chunk_id = ?1",
                params![cid],
            )?;
        }

        let mut stmt = self.conn.prepare(
            "INSERT INTO chunk_embeddings (chunk_id, embedding) VALUES (?1, ?2)",
        )?;
        for (&cid, emb) in chunk_ids.iter().zip(embeddings.iter()) {
            stmt.execute(params![cid, emb.as_bytes()])?;
        }
        Ok(())
    }

    /// Semantic vector search: find the top-K closest chunk embeddings.
    /// Returns (chunk_id, distance) pairs ordered by ascending distance.
    pub fn search_semantic(
        &self,
        query_embedding: &[f32],
        limit: usize,
    ) -> Result<Vec<(i64, f64)>> {
        let mut stmt = self.conn.prepare(
            r#"SELECT chunk_id, distance
               FROM chunk_embeddings
               WHERE embedding MATCH ?1
               ORDER BY distance
               LIMIT ?2"#,
        )?;

        let rows = stmt.query_map(
            params![query_embedding.as_bytes(), limit as i64],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?)),
        )?;

        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Full-text search using FTS5 with BM25 ranking.
    pub fn search_fts(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>> {
        let mut stmt = self.conn.prepare(
            r#"SELECT a.id, a.url, a.title, a.note, a.created_at,
                      snippet(artifacts_fts, 1, '<b>', '</b>', '...', 32) as snip,
                      bm25(artifacts_fts) as rank
               FROM artifacts_fts f
               JOIN tab_artifacts a ON a.id = f.rowid
               WHERE artifacts_fts MATCH ?1
               ORDER BY rank
               LIMIT ?2"#,
        )?;

        let rows = stmt.query_map(params![query, limit as i64], |row| {
            let snip: String = row.get(5)?;
            let rank: f64 = row.get(6)?;
            Ok(SearchResult {
                id: row.get(0)?,
                url: row.get(1)?,
                title: row.get(2)?,
                note: row.get(3)?,
                created_at: row.get::<_, String>(4)?
                    .parse()
                    .unwrap_or_else(|_| Utc::now()),
                snippets: vec![snip],
                score: -rank,
            })
        })?;

        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    /// Look up the artifact that owns a given chunk.
    pub fn get_artifact_for_chunk(&self, chunk_id: i64) -> Result<(TabArtifact, String)> {
        let row = self.conn.query_row(
            r#"SELECT a.id, a.url, a.title, a.content_text, a.note, a.created_at, a.source, c.chunk_text
               FROM artifact_chunks c
               JOIN tab_artifacts a ON a.id = c.artifact_id
               WHERE c.id = ?1"#,
            params![chunk_id],
            |row| {
                Ok((
                    TabArtifact {
                        id: row.get(0)?,
                        url: row.get(1)?,
                        title: row.get(2)?,
                        content_text: row.get(3)?,
                        note: row.get(4)?,
                        created_at: row.get::<_, String>(5)?
                            .parse()
                            .unwrap_or_else(|_| Utc::now()),
                        source: row.get(6)?,
                    },
                    row.get::<_, String>(7)?,
                ))
            },
        ).map_err(|_| Error::NotFound(format!("chunk {chunk_id}")))?;
        Ok(row)
    }

    pub fn get_artifact(&self, id: i64) -> Result<TabArtifact> {
        self.conn
            .query_row(
                "SELECT id, url, title, content_text, note, created_at, source FROM tab_artifacts WHERE id = ?1",
                params![id],
                |row| {
                    Ok(TabArtifact {
                        id: row.get(0)?,
                        url: row.get(1)?,
                        title: row.get(2)?,
                        content_text: row.get(3)?,
                        note: row.get(4)?,
                        created_at: row.get::<_, String>(5)?
                            .parse()
                            .unwrap_or_else(|_| Utc::now()),
                        source: row.get(6)?,
                    })
                },
            )
            .map_err(|_| Error::NotFound(format!("artifact {id}")))
    }

    pub fn get_artifact_by_url(&self, url: &str) -> Result<TabArtifact> {
        self.conn
            .query_row(
                "SELECT id, url, title, content_text, note, created_at, source FROM tab_artifacts WHERE url = ?1",
                params![url],
                |row| {
                    Ok(TabArtifact {
                        id: row.get(0)?,
                        url: row.get(1)?,
                        title: row.get(2)?,
                        content_text: row.get(3)?,
                        note: row.get(4)?,
                        created_at: row.get::<_, String>(5)?
                            .parse()
                            .unwrap_or_else(|_| Utc::now()),
                        source: row.get(6)?,
                    })
                },
            )
            .map_err(|_| Error::NotFound(format!("artifact with url {url}")))
    }

    pub fn get_chunks(&self, artifact_id: i64) -> Result<Vec<ArtifactChunk>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, artifact_id, chunk_index, chunk_text FROM artifact_chunks WHERE artifact_id = ?1 ORDER BY chunk_index",
        )?;
        let rows = stmt.query_map(params![artifact_id], |row| {
            Ok(ArtifactChunk {
                id: row.get(0)?,
                artifact_id: row.get(1)?,
                chunk_index: row.get(2)?,
                chunk_text: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn list_artifacts(&self, limit: usize, offset: usize) -> Result<Vec<TabArtifact>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, url, title, content_text, note, created_at, source FROM tab_artifacts ORDER BY created_at DESC LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit as i64, offset as i64], |row| {
            Ok(TabArtifact {
                id: row.get(0)?,
                url: row.get(1)?,
                title: row.get(2)?,
                content_text: row.get(3)?,
                note: row.get(4)?,
                created_at: row.get::<_, String>(5)?
                    .parse()
                    .unwrap_or_else(|_| Utc::now()),
                source: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
    }

    pub fn artifact_exists_by_url(&self, url: &str) -> Result<bool> {
        let exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tab_artifacts WHERE url = ?1)",
            params![url],
            |row| row.get(0),
        )?;
        Ok(exists)
    }

    pub fn artifact_count(&self) -> Result<i64> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM tab_artifacts", [], |row| row.get(0))?;
        Ok(count)
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_store_and_retrieve() {
        let db = Database::open_in_memory().unwrap();
        let capture = NewCapture {
            url: "https://example.com/article".into(),
            title: "Test Article".into(),
            content_text: "This is the full text of the article about Rust and memory.".into(),
            note: Some("good overview".into()),
        };

        let id = db.store_artifact(&capture).unwrap();
        assert!(id > 0);

        let artifact = db.get_artifact(id).unwrap();
        assert_eq!(artifact.url, capture.url);
        assert_eq!(artifact.title, capture.title);
        assert_eq!(artifact.note.as_deref(), Some("good overview"));
    }

    #[test]
    fn test_upsert_on_same_url() {
        let db = Database::open_in_memory().unwrap();
        let capture1 = NewCapture {
            url: "https://example.com".into(),
            title: "First".into(),
            content_text: "first content".into(),
            note: None,
        };
        let capture2 = NewCapture {
            url: "https://example.com".into(),
            title: "Updated".into(),
            content_text: "updated content".into(),
            note: Some("added note".into()),
        };

        db.store_artifact(&capture1).unwrap();
        db.store_artifact(&capture2).unwrap();

        assert_eq!(db.artifact_count().unwrap(), 1);
        let a = db.get_artifact_by_url("https://example.com").unwrap();
        assert_eq!(a.title, "Updated");
    }

    #[test]
    fn test_fts_search() {
        let db = Database::open_in_memory().unwrap();
        db.store_artifact(&NewCapture {
            url: "https://a.com".into(),
            title: "Rust Arena Allocator".into(),
            content_text: "Arena allocators pre-allocate a block of memory for fast allocation.".into(),
            note: None,
        }).unwrap();
        db.store_artifact(&NewCapture {
            url: "https://b.com".into(),
            title: "JavaScript Promises".into(),
            content_text: "Promises represent eventual completion of async operations.".into(),
            note: None,
        }).unwrap();

        let results = db.search_fts("arena allocator", 10).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Rust Arena Allocator");
    }

    #[test]
    fn test_chunks() {
        let db = Database::open_in_memory().unwrap();
        let id = db.store_artifact(&NewCapture {
            url: "https://c.com".into(),
            title: "Chunked".into(),
            content_text: "long text".into(),
            note: None,
        }).unwrap();

        let chunks = vec!["chunk one".into(), "chunk two".into(), "chunk three".into()];
        let chunk_ids = db.store_chunks(id, &chunks).unwrap();
        assert_eq!(chunk_ids.len(), 3);

        let stored = db.get_chunks(id).unwrap();
        assert_eq!(stored.len(), 3);
        assert_eq!(stored[0].chunk_text, "chunk one");
        assert_eq!(stored[2].chunk_index, 2);
    }

    #[test]
    fn test_sqlite_vec_loaded() {
        let db = Database::open_in_memory().unwrap();
        let version: String = db
            .conn
            .query_row("SELECT vec_version()", [], |row| row.get(0))
            .unwrap();
        assert!(!version.is_empty());
    }

    #[test]
    fn test_store_and_search_embeddings() {
        let db = Database::open_in_memory().unwrap();
        let id = db.store_artifact(&NewCapture {
            url: "https://d.com".into(),
            title: "Vectors".into(),
            content_text: "testing vector storage".into(),
            note: None,
        }).unwrap();

        let chunks = vec!["chunk alpha".into(), "chunk beta".into()];
        let chunk_ids = db.store_chunks(id, &chunks).unwrap();

        // Fake 384-dim embeddings
        let emb1: Vec<f32> = (0..EMBEDDING_DIM).map(|i| i as f32 / EMBEDDING_DIM as f32).collect();
        let emb2: Vec<f32> = (0..EMBEDDING_DIM).map(|i| 1.0 - i as f32 / EMBEDDING_DIM as f32).collect();

        db.store_embeddings(&chunk_ids, &[emb1.clone(), emb2]).unwrap();

        // Search with a query close to emb1
        let results = db.search_semantic(&emb1, 5).unwrap();
        assert!(!results.is_empty());
        assert_eq!(results[0].0, chunk_ids[0]); // closest match should be chunk 1
    }
}
