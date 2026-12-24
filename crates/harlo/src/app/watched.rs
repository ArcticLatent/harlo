//! A value that tells whether it may have changed.

// Rust guideline compliant 2026-10-09

use std::ops::{Deref, DerefMut};

/// A value that counts how often it was taken to be changed.
///
/// What is drawn from a large one needn't be made again while the count
/// stays: reading it doesn't count, any `&mut` to it does.
#[derive(Debug, Default)]
pub struct Watched<T> {
    value: T,
    changes: u64,
}

impl<T> Watched<T> {
    /// How often the value was taken to be changed so far.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.changes
    }
}

impl<T> Deref for Watched<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Watched<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.changes += 1;
        &mut self.value
    }
}
