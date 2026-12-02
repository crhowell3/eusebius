//! Data shared between the import screen and the backend import commands.

use serde::{Deserialize, Serialize};

/// Whether a household in the file will be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportStatus {
    /// Not in Eusebius yet; will be imported.
    New,
    /// A family with this ID is already in Eusebius; will be skipped.
    AlreadyExists,
}

/// One household read from the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportRow {
    /// Line number in the file (1 = header).
    pub line: usize,
    pub family_id: String,
    pub name: String,
    pub city: String,
    pub status: ImportStatus,
    /// Things that were adjusted or dropped, e.g. an unreadable date.
    pub warnings: Vec<String>,
}

/// A line that could not be imported at all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportProblem {
    pub line: usize,
    pub message: String,
}

/// What an import would do, shown before anything is written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportPreview {
    pub file_name: String,
    pub rows: Vec<ImportRow>,
    pub problems: Vec<ImportProblem>,
}

impl ImportPreview {
    #[must_use]
    pub fn new_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.status == ImportStatus::New)
            .count()
    }

    #[must_use]
    pub fn existing_count(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.status == ImportStatus::AlreadyExists)
            .count()
    }

    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.rows.iter().map(|r| r.warnings.len()).sum()
    }
}

/// What an import did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSummary {
    pub imported: usize,
    pub skipped_existing: usize,
    pub skipped_problems: usize,
    /// File name of the backup taken just before importing.
    pub backup_file: String,
}
