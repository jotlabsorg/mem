use std::sync::Mutex;

use crate::{Error, Result};

/// Trait for embedding text into vectors.
pub trait Embedder: Send + Sync {
    fn embed(&self, text: &str) -> Result<Vec<f32>>;
    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>>;
    fn dimension(&self) -> usize;
}

/// Local embedder using fastembed (ONNX, all-MiniLM-L6-v2).
pub struct FastEmbedder {
    model: Mutex<fastembed::TextEmbedding>,
}

impl FastEmbedder {
    pub fn new() -> Result<Self> {
        let model = fastembed::TextEmbedding::try_new(
            fastembed::InitOptions::new(fastembed::EmbeddingModel::AllMiniLML6V2)
                .with_show_download_progress(true),
        )
        .map_err(|e| Error::Other(format!("fastembed init: {e}")))?;
        Ok(Self {
            model: Mutex::new(model),
        })
    }
}

impl Embedder for FastEmbedder {
    fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let mut model = self.model.lock().map_err(|e| Error::Other(e.to_string()))?;
        let results = model
            .embed(vec![text], None)
            .map_err(|e| Error::Other(format!("fastembed embed: {e}")))?;
        results
            .into_iter()
            .next()
            .ok_or_else(|| Error::Other("empty embedding result".into()))
    }

    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        let mut model = self.model.lock().map_err(|e| Error::Other(e.to_string()))?;
        let docs: Vec<String> = texts.iter().map(|t| t.to_string()).collect();
        let results = model
            .embed(docs, None)
            .map_err(|e| Error::Other(format!("fastembed embed_batch: {e}")))?;
        Ok(results)
    }

    fn dimension(&self) -> usize {
        384
    }
}

/// OpenAI API embedder (fallback).
#[cfg(feature = "openai")]
pub struct OpenAIEmbedder {
    api_key: String,
    client: reqwest::Client,
    rt: tokio::runtime::Runtime,
}

#[cfg(feature = "openai")]
impl OpenAIEmbedder {
    pub fn new(api_key: String) -> Result<Self> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| Error::Other(format!("tokio runtime: {e}")))?;
        Ok(Self {
            api_key,
            client: reqwest::Client::new(),
            rt,
        })
    }

    async fn embed_async(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        let body = serde_json::json!({
            "model": "text-embedding-3-small",
            "input": texts,
        });

        let resp = self
            .client
            .post("https://api.openai.com/v1/embeddings")
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await
            .map_err(|e| Error::Other(format!("openai request: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(Error::Other(format!("openai {status}: {text}")));
        }

        let json: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| Error::Other(format!("openai parse: {e}")))?;

        let data = json["data"]
            .as_array()
            .ok_or_else(|| Error::Other("openai: missing data".into()))?;

        let mut embeddings = Vec::with_capacity(data.len());
        for item in data {
            let emb: Vec<f32> = item["embedding"]
                .as_array()
                .ok_or_else(|| Error::Other("openai: missing embedding".into()))?
                .iter()
                .filter_map(|v| v.as_f64().map(|f| f as f32))
                .collect();
            embeddings.push(emb);
        }

        Ok(embeddings)
    }
}

#[cfg(feature = "openai")]
impl Embedder for OpenAIEmbedder {
    fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let mut results = self.rt.block_on(self.embed_async(&[text]))?;
        results
            .pop()
            .ok_or_else(|| Error::Other("empty openai result".into()))
    }

    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>> {
        self.rt.block_on(self.embed_async(texts))
    }

    fn dimension(&self) -> usize {
        1536 // text-embedding-3-small default
    }
}

/// Create the best available embedder: fastembed first, OpenAI fallback.
pub fn create_embedder() -> Result<Box<dyn Embedder>> {
    match FastEmbedder::new() {
        Ok(e) => Ok(Box::new(e)),
        Err(fast_err) => {
            #[cfg(feature = "openai")]
            {
                if let Ok(key) = std::env::var("OPENAI_API_KEY") {
                    eprintln!("[mem] fastembed unavailable ({fast_err}), falling back to OpenAI");
                    return OpenAIEmbedder::new(key).map(|e| Box::new(e) as Box<dyn Embedder>);
                }
            }
            Err(Error::Other(format!(
                "no embedder available (fastembed: {fast_err})"
            )))
        }
    }
}
