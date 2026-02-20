/// Split text into chunks of approximately `max_tokens` whitespace-separated words,
/// with `overlap` words shared between consecutive chunks.
///
/// This is a simple word-boundary chunker. Good enough for embedding models that
/// tokenize on sub-word units — the word count approximates token count closely enough.
pub fn chunk_text(text: &str, max_tokens: usize, overlap: usize) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();

    if words.is_empty() {
        return vec![];
    }

    if words.len() <= max_tokens {
        return vec![words.join(" ")];
    }

    let step = max_tokens.saturating_sub(overlap).max(1);
    let mut chunks = Vec::new();
    let mut start = 0;

    while start < words.len() {
        let end = (start + max_tokens).min(words.len());
        chunks.push(words[start..end].join(" "));
        start += step;
    }

    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_short_text_single_chunk() {
        let text = "hello world this is short";
        let chunks = chunk_text(text, 500, 50);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0], text);
    }

    #[test]
    fn test_empty_text() {
        let chunks = chunk_text("", 500, 50);
        assert!(chunks.is_empty());
    }

    #[test]
    fn test_chunking_with_overlap() {
        let words: Vec<String> = (0..100).map(|i| format!("word{i}")).collect();
        let text = words.join(" ");

        let chunks = chunk_text(&text, 30, 5);
        assert!(chunks.len() > 1);

        // Each chunk should have <= 30 words
        for chunk in &chunks {
            assert!(chunk.split_whitespace().count() <= 30);
        }

        // Adjacent chunks should overlap
        let c0_words: Vec<&str> = chunks[0].split_whitespace().collect();
        let c1_words: Vec<&str> = chunks[1].split_whitespace().collect();
        let tail = &c0_words[c0_words.len() - 5..];
        let head = &c1_words[..5];
        assert_eq!(tail, head);
    }

    #[test]
    fn test_whitespace_normalization() {
        let text = "  lots   of    spaces  \n\n  and newlines  ";
        let chunks = chunk_text(text, 500, 50);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0], "lots of spaces and newlines");
    }
}
