use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{Html, Json};
use axum::routing::{get, post};
use axum::Router;
use mem_core::model::NewCapture;
use mem_core::{Database, Embedder, SearchResult};
use serde::{Deserialize, Serialize};
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

struct AppState {
    db: Mutex<Database>,
    embedder: Box<dyn Embedder>,
}

impl AppState {
    fn db(&self) -> std::sync::MutexGuard<'_, Database> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn db_path() -> PathBuf {
    if let Ok(p) = std::env::var("MEM_DB_PATH") {
        return PathBuf::from(p);
    }
    let home = dirs_home().unwrap_or_else(|| PathBuf::from("."));
    home.join(".mem").join("mem.db")
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var("HOME").ok().map(PathBuf::from)
}

fn web_dist_path() -> PathBuf {
    if let Ok(p) = std::env::var("MEM_WEB_DIR") {
        return PathBuf::from(p);
    }
    // Default: look relative to the binary for the ui/dist/web directory.
    // During development, set MEM_WEB_DIR to point to the built web assets.
    let exe = std::env::current_exe().unwrap_or_default();
    let project_root = exe
        .ancestors()
        .find(|p| p.join("ui").is_dir())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    project_root.join("ui").join("dist").join("web")
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let path = db_path();
    tracing::info!("opening database at {}", path.display());
    let db = Database::open(&path).expect("failed to open database");

    tracing::info!("loading embedding model...");
    let embedder = mem_core::create_embedder().expect("failed to create embedder");
    tracing::info!("embedder ready (dim={})", embedder.dimension());

    let state = Arc::new(AppState {
        db: Mutex::new(db),
        embedder,
    });

    let web_dir = web_dist_path();
    tracing::info!("serving web UI from {}", web_dir.display());

    let app = Router::new()
        .route("/", get(serve_index))
        .route("/api/health", get(health))
        .route("/api/capture", post(capture))
        .route("/api/search", get(search))
        .route("/api/artifacts", get(list_artifacts))
        .nest_service("/static", ServeDir::new(&web_dir))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let addr = "127.0.0.1:7745";
    tracing::info!("listening on {addr}");
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}

async fn serve_index() -> Result<Html<String>, (StatusCode, String)> {
    let web_dir = web_dist_path();
    let index = web_dir.join("index.html");
    std::fs::read_to_string(&index).map(Html).map_err(|e| {
        (
            StatusCode::NOT_FOUND,
            format!("index.html not found at {}: {e}", index.display()),
        )
    })
}

async fn health() -> &'static str {
    "ok"
}

#[derive(Serialize)]
struct CaptureResponse {
    id: i64,
    chunks: usize,
}

async fn capture(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<NewCapture>,
) -> Result<Json<CaptureResponse>, (StatusCode, String)> {
    let db = state.db();

    if db
        .artifact_exists_by_url(&payload.url)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    {
        tracing::debug!(url = payload.url, "url already exists, skipping");
        return Err((StatusCode::CONFLICT, "url already exists".into()));
    }

    let id = db
        .store_artifact(&payload)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let chunks = mem_core::chunker::chunk_text(&payload.content_text, 500, 50);
    let chunk_ids = db
        .store_chunks(id, &chunks)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // Generate and store embeddings
    let chunk_refs: Vec<&str> = chunks.iter().map(|s| s.as_str()).collect();
    match state.embedder.embed_batch(&chunk_refs) {
        Ok(embeddings) => {
            if let Err(e) = db.store_embeddings(&chunk_ids, &embeddings) {
                tracing::warn!(id, "failed to store embeddings: {e}");
            }
        }
        Err(e) => {
            tracing::warn!(id, "failed to generate embeddings: {e}");
        }
    }

    tracing::info!(
        id,
        url = payload.url,
        chunks = chunk_ids.len(),
        "captured tab"
    );

    Ok(Json(CaptureResponse {
        id,
        chunks: chunk_ids.len(),
    }))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    20
}

#[derive(Serialize)]
struct SearchResponse {
    results: Vec<SearchResult>,
}

async fn search(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<SearchResponse>, (StatusCode, String)> {
    let db = state.db();

    let results = mem_core::search::hybrid_search(&db, state.embedder.as_ref(), &query.q, query.limit)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(Json(SearchResponse { results }))
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default = "default_limit")]
    limit: usize,
    #[serde(default)]
    offset: usize,
}

#[derive(Serialize)]
struct ListResponse {
    artifacts: Vec<mem_core::model::TabArtifact>,
    total: i64,
}

async fn list_artifacts(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ListQuery>,
) -> Result<Json<ListResponse>, (StatusCode, String)> {
    let db = state.db();

    let artifacts = db
        .list_artifacts(query.limit, query.offset)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let total = db
        .artifact_count()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(ListResponse { artifacts, total }))
}
