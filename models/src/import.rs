//! Data shared between the import screen and the backend import commands.

use serde::{Deserialize, Serialize};

/// Which Alpha 5 export a file is, and so which Eusebius table it fills.
///
/// To support another export: add a variant here, fill in the `match`es
/// below, then add its row conversion and insert in `src-tauri/src/cmd/import`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportFormat {
    #[default]
    Members,
    Spouses,
}

impl ImportFormat {
    pub const ALL: [Self; 2] = [Self::Members, Self::Spouses];

    /// Name of the Alpha 5 table.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Members => "Members",
            Self::Spouses => "Spouses",
        }
    }

    /// The Eusebius table the rows go into.
    #[must_use]
    pub const fn table(self) -> &'static str {
        match self {
            Self::Members => "families",
            Self::Spouses => "spouses",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Members => {
                "Each row is a household and becomes a head of household. Import this first."
            }
            Self::Spouses => {
                "Each row is the spouse of a household with the same family ID. \
                 The household must already be in Eusebius, so import Members first."
            }
        }
    }

    /// The columns of the Alpha 5 export, in its order.
    #[must_use]
    pub const fn columns(self) -> &'static [&'static str] {
        match self {
            Self::Members => &[
                "FAMILY_ID",
                "RT",
                "TITLE",
                "LAST_NAME",
                "FIRST_NAME",
                "MBR",
                "ACTIVE",
                "DOB",
                "BIRTH_MONTH",
                "BIRTH_MONTH_NBR",
                "BIRTH_DAY",
                "ANN_MONTH",
                "ANN_MONTH_NBR",
                "ANN_DAY",
                "HOME_PHONE",
                "CELL",
                "WORK_PHONE",
                "ADDRESS",
                "CITY",
                "STATE",
                "ZIP",
                "EMAIL_ADDRESS",
                "EMAIL_BULLETIN",
                "INACTIVE",
            ],
            Self::Spouses => &[
                "FAMILY_ID",
                "LAST_NAME",
                "FIRST_NAME",
                "MBR",
                "ACTIVE",
                "DOB",
                "BIRTH_MONTH",
                "BIRTH_MONTH_NBR",
                "BIRTH_DAY",
                "CELL",
                "WORK_PHONE",
                "EMAIL_ADDRESS",
                "EMAIL_BULLETIN",
            ],
        }
    }

    /// Columns a file must have to be read as this format.
    #[must_use]
    pub const fn required_columns(self) -> &'static [&'static str] {
        match self {
            Self::Members | Self::Spouses => &["FAMILY_ID", "LAST_NAME", "FIRST_NAME"],
        }
    }

    /// Columns only this format has. Used to catch the wrong format being
    /// chosen, e.g. a Members file imported as Spouses (which would turn
    /// every head of household into a spouse).
    #[must_use]
    pub const fn distinctive_columns(self) -> &'static [&'static str] {
        match self {
            Self::Members => &["RT", "ADDRESS", "CITY", "STATE", "ZIP", "HOME_PHONE", "ANN_MONTH"],
            Self::Spouses => &[],
        }
    }

    /// What one row is called, singular and plural.
    #[must_use]
    pub const fn noun(self) -> (&'static str, &'static str) {
        match self {
            Self::Members => ("household", "households"),
            Self::Spouses => ("spouse", "spouses"),
        }
    }

    /// Heading of the extra column in the preview table.
    #[must_use]
    pub const fn detail_label(self) -> &'static str {
        match self {
            Self::Members => "City",
            Self::Spouses => "Household",
        }
    }
}

/// Whether a row in the file will be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportStatus {
    /// Not in Eusebius yet; will be imported.
    New,
    /// Already in Eusebius (same family ID); will be skipped.
    AlreadyExists,
    /// Needs a household that isn't in Eusebius yet; will be skipped.
    NoHousehold,
}

/// One record read from the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportRow {
    /// Line number in the file (1 = header).
    pub line: usize,
    pub family_id: String,
    pub name: String,
    /// Format-specific context: the city for a household, the household's
    /// name for a spouse. See [`ImportFormat::detail_label`].
    pub detail: String,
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
    pub format: ImportFormat,
    pub file_name: String,
    pub rows: Vec<ImportRow>,
    pub problems: Vec<ImportProblem>,
}

impl ImportPreview {
    fn count(&self, status: ImportStatus) -> usize {
        self.rows.iter().filter(|r| r.status == status).count()
    }

    #[must_use]
    pub fn new_count(&self) -> usize {
        self.count(ImportStatus::New)
    }

    #[must_use]
    pub fn existing_count(&self) -> usize {
        self.count(ImportStatus::AlreadyExists)
    }

    #[must_use]
    pub fn no_household_count(&self) -> usize {
        self.count(ImportStatus::NoHousehold)
    }

    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.rows.iter().map(|r| r.warnings.len()).sum()
    }
}

/// What an import did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSummary {
    pub format: ImportFormat,
    pub imported: usize,
    pub skipped_existing: usize,
    pub skipped_no_household: usize,
    pub skipped_problems: usize,
    /// File name of the backup taken just before importing.
    pub backup_file: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_describe_themselves_consistently() {
        for format in ImportFormat::ALL {
            for required in format.required_columns() {
                assert!(format.columns().contains(required), "{format:?} {required}");
            }
            for distinctive in format.distinctive_columns() {
                assert!(format.columns().contains(distinctive), "{format:?} {distinctive}");
                for other in ImportFormat::ALL.iter().filter(|o| **o != format) {
                    assert!(!other.columns().contains(distinctive), "{distinctive} not distinctive");
                }
            }
        }
    }
}
