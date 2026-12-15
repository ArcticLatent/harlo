//! Local semantic matching shared by the memory browser and server index.

// Rust guideline compliant 2026-10-09

#[expect(
    dead_code,
    clippy::unreadable_literal,
    reason = "ese generates model metadata and quantized constants verbatim"
)]
mod potion {
    ese::include_model!();
}

/// A normalized vector for one note or search query, never persisted.
#[derive(Debug, Clone)]
pub struct Embedding([f32; potion::DIMENSIONS]);

impl Embedding {
    /// Embed the text without network access or a model service.
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self(potion::encode_single(text))
    }

    /// Short identifiers and punctuation should only match literally.
    #[must_use]
    pub fn query(text: &str) -> Option<Self> {
        text.chars()
            .filter(|c| c.is_alphabetic())
            .nth(2)
            .map(|_| Self::new(text))
    }

    /// Cosine similarity, with one indicating the same direction.
    #[must_use]
    pub fn similarity(&self, other: &Self) -> f32 {
        potion::similarity(&self.0, &other.0)
    }

    /// Ignore weak associations instead of filling a search with unrelated notes.
    #[must_use]
    pub fn relevance(&self, other: &Self) -> Option<f32> {
        let score = self.similarity(other);
        (score >= 0.50).then_some(score)
    }
}
