use crate::errors::AppError;
use crate::types::TranscriptSegment;
use std::collections::HashMap;
use uuid::Uuid;

pub struct Document {
    pub page_content: String,
    pub metadata: HashMap<String, serde_json::Value>,
}

pub enum Source {
    Meeting(Uuid),
    Document(Uuid),
    Session(Uuid),
}

const CHUNK_SIZE: usize = 400;
const CHUNK_OVERLAP: usize = 80;

pub struct KnowledgeService;

impl KnowledgeService {
    /// Chunk a transcript into documents with metadata.
    pub fn chunk_transcript(
        segments: &[TranscriptSegment],
        meeting_id: Uuid,
        meeting_date: i64,
    ) -> Vec<Document> {
        let mut docs = Vec::new();

        for seg in segments {
            let sub_chunks = split_text(&seg.text, CHUNK_SIZE, CHUNK_OVERLAP);
            for text in sub_chunks {
                let mut metadata: HashMap<String, serde_json::Value> = HashMap::new();
                metadata.insert(
                    "meeting_id".to_string(),
                    serde_json::json!(meeting_id.to_string()),
                );
                metadata.insert("start".to_string(), serde_json::json!(seg.start_time));
                metadata.insert("end".to_string(), serde_json::json!(seg.end_time));
                metadata.insert("chunk_type".to_string(), serde_json::json!("transcript"));

                if !seg.speaker.is_empty() {
                    metadata.insert("speaker".to_string(), serde_json::json!(seg.speaker));
                }
                metadata.insert(
                    "timestamp".to_string(),
                    serde_json::json!(meeting_date + (seg.start_time * 1000.0) as i64),
                );

                docs.push(Document {
                    page_content: text,
                    metadata,
                });
            }
        }
        docs
    }

    /// Persist chunks alongside their parent. The database trigger creates
    /// durable embedding jobs in this same transaction.
    pub async fn persist(
        tx: &mut sqlx::PgConnection,
        source: Source,
        docs: &[Document],
        now: i64,
    ) -> Result<(), AppError> {
        let (meeting, document, session) = match source {
            Source::Meeting(id) => (Some(id), None, None),
            Source::Document(id) => (None, Some(id), None),
            Source::Session(id) => (None, None, Some(id)),
        };
        for doc in docs {
            sqlx::query(
                "INSERT INTO knowledge_chunks (meeting_id, document_id, session_id, text, speaker,
                    timestamp, chunk_type, metadata, created_at)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            )
            .bind(meeting)
            .bind(document)
            .bind(session)
            .bind(&doc.page_content)
            .bind(doc.metadata.get("speaker").and_then(|v| v.as_str()))
            .bind(doc.metadata.get("timestamp").and_then(|v| v.as_i64()))
            .bind(doc.metadata.get("chunk_type").and_then(|v| v.as_str()))
            .bind(sqlx::types::Json(&doc.metadata))
            .bind(now)
            .execute(&mut *tx)
            .await?;
        }
        Ok(())
    }
}

/// Paragraph-aware chunking: splits on blank lines first, keeping paragraphs intact.
/// Paragraphs that exceed `max_words` are word-windowed. Carries the last paragraph
/// of each chunk forward as overlap context for the next.
pub fn split_text_paragraphs(text: &str, max_words: usize) -> Vec<String> {
    let paragraphs: Vec<String> = text
        .split("\n\n")
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();

    let mut chunks: Vec<String> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut current_words: usize = 0;

    for para in paragraphs {
        let para_words = para.split_whitespace().count();

        if para_words >= max_words {
            // Flush accumulator first
            if !current.is_empty() {
                chunks.push(current.join("\n\n"));
                current.clear();
                current_words = 0;
            }
            // Word-window this oversized paragraph with ~20% overlap
            for c in split_text(&para, max_words, max_words / 5) {
                chunks.push(c);
            }
        } else if current_words + para_words > max_words && !current.is_empty() {
            chunks.push(current.join("\n\n"));
            // Carry last paragraph forward as overlap
            let prev = current.pop().unwrap();
            let prev_words = prev.split_whitespace().count();
            current.clear();
            current.push(prev);
            current_words = prev_words;
            current.push(para);
            current_words += para_words;
        } else {
            current.push(para);
            current_words += para_words;
        }
    }

    if !current.is_empty() {
        chunks.push(current.join("\n\n"));
    }

    chunks
}

pub fn split_text(text: &str, size: usize, overlap: usize) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut chunks = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let end = (i + size).min(words.len());
        let chunk = words[i..end].join(" ");
        if !chunk.trim().is_empty() {
            chunks.push(chunk.trim().to_string());
        }
        i += size - overlap;
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_text_basic() {
        let text = "The quick brown fox jumps over the lazy dog";
        let chunks = split_text(text, 4, 1);
        assert!(!chunks.is_empty(), "Should produce at least one chunk");
        for chunk in &chunks {
            let word_count = chunk.split_whitespace().count();
            assert!(word_count <= 4, "Chunk should not exceed size limit");
        }
    }

    #[test]
    fn test_split_text_overlap() {
        let text = "word1 word2 word3 word4 word5 word6 word7 word8 word9 word10";
        let chunks = split_text(text, 4, 2);
        // Verify overlap: chunk[i] should share last 2 words with chunk[i+1]'s first 2 words
        for i in 0..chunks.len().saturating_sub(1) {
            let end_words: Vec<&str> = chunks[i]
                .split_whitespace()
                .rev()
                .take(2)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let start_words: Vec<&str> = chunks[i + 1].split_whitespace().take(2).collect();
            assert_eq!(
                end_words, start_words,
                "Adjacent chunks should overlap by 2 words"
            );
        }
    }

    #[test]
    fn test_split_text_short_text() {
        let text = "short text";
        let chunks = split_text(text, 400, 80);
        assert_eq!(
            chunks.len(),
            1,
            "Short text should produce exactly one chunk"
        );
        assert_eq!(chunks[0], "short text");
    }

    #[test]
    fn test_split_text_empty() {
        let chunks = split_text("", 400, 80);
        assert!(chunks.is_empty(), "Empty text should produce no chunks");
    }

    #[test]
    fn test_split_text_single_word() {
        let chunks = split_text("hello", 400, 80);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0], "hello");
    }

    #[test]
    fn test_split_text_preserves_content() {
        let words: Vec<String> = (0..500).map(|i| format!("word{}", i)).collect();
        let text = words.join(" ");
        let chunks = split_text(&text, 400, 80);
        let reconstructed = chunks.join(" ");
        let original_words: Vec<&str> = text.split_whitespace().collect();
        let reconstructed_words: Vec<&str> = reconstructed.split_whitespace().collect();
        // Every original word should appear in reconstructed text
        for word in &original_words {
            assert!(
                reconstructed_words.contains(word),
                "Word '{}' should be in reconstructed text",
                word
            );
        }
    }

    #[test]
    fn test_split_text_large_overlap() {
        let text = "a b c d e f g h i j";
        let chunks = split_text(text, 5, 4);
        // With size=5 and overlap=4, step is 1, so many chunks
        assert!(
            chunks.len() >= 5,
            "Large overlap should produce many chunks"
        );
    }
}
