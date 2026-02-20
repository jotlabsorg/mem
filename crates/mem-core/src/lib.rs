pub mod chunker;
pub mod db;
pub mod embedder;
pub mod error;
pub mod model;
pub mod search;

pub use db::Database;
pub use embedder::{create_embedder, Embedder};
pub use error::Error;
pub use model::{ArtifactChunk, NewCapture, SearchResult, TabArtifact};

pub type Result<T> = std::result::Result<T, Error>;
