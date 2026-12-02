//! Error type of the core (docs/kod-kurallari.md "Rust çekirdeği", "Hata").

use std::fmt;

/// A rejected input or plan: the name of the rule it breaks, as written in the documents
/// (e.g. `ek-nokta-butcesi`), and a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshError {
    pub rule: &'static str,
    pub message: String,
}

impl MeshError {
    pub fn new(rule: &'static str, message: impl Into<String>) -> Self {
        Self { rule, message: message.into() }
    }
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.rule, self.message)
    }
}

impl std::error::Error for MeshError {}
