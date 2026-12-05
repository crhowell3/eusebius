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
    Children,
    Baptisms,
    Deaths,
    Works,
}

impl ImportFormat {
    pub const ALL: [Self; 6] = [
        Self::Members,
        Self::Spouses,
        Self::Children,
        Self::Baptisms,
        Self::Deaths,
        Self::Works,
    ];

    /// Name of the Alpha 5 table.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Members => "Members",
            Self::Spouses => "Spouses",
            Self::Children => "Children",
            Self::Baptisms => "Baptisms",
            Self::Deaths => "Deaths",
            Self::Works => "Works",
        }
    }

    /// Where the rows go, as a phrase: "the families table".
    #[must_use]
    pub const fn destination(self) -> &'static str {
        match self {
            Self::Members => "the families table",
            Self::Spouses => "the spouses table",
            Self::Children => "the children table",
            Self::Baptisms => "the baptisms table",
            Self::Deaths => "the deaths table",
            Self::Works => "the categories and works tables",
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
            Self::Children => {
                "Each row is a child of the household with the same family ID; a household can have several. \
                 The household must already be in Eusebius, so import Members first."
            }
            Self::Baptisms => {
                "Each row is a baptism; a household can have several. FAMILY_ID links a baptism to its \
                 household and can be blank for someone who isn't a member."
            }
            Self::Deaths => "Each row is a death, dated from its year, month and day columns.",
            Self::Works => {
                "Codes ending in 0 (A0, B0, ...) are categories; other codes with the same letter \
                 (A1, A2, ...) are work items in that category."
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
            Self::Children => &[
                "FAMILY_ID",
                "LAST_NAME",
                "FIRST_NAME",
                "GROUP",
                "MBR",
                "ACTIVE",
                "CELL",
                "DOB",
                "BIRTH_MONTH",
                "BIRTH_MONTH_NBR",
                "BIRTH_DAY",
                "EMAIL_ADDRESS",
                "EMAIL_BULLETIN",
                "MONTH_NUMBER",
            ],
            Self::Baptisms => &[
                "FAMILY_ID",
                "LAST_NAME",
                "FIRST_NAME",
                "DATE_BAPTISED",
                "WITNESS",
                "WHERE_BAPTISED",
            ],
            Self::Deaths => &[
                "LAST_NAME",
                "FIRST_NAME",
                "YEAR_OF_DEATH",
                "DAY_OF_DEATH",
                "MON_OF_DEATH",
                "MONTH_NBR",
            ],
            Self::Works => &["WORK_CODE", "DESCRIPTION"],
        }
    }

    /// Columns a file must have to be read as this format.
    #[must_use]
    pub const fn required_columns(self) -> &'static [&'static str] {
        match self {
            Self::Members | Self::Spouses | Self::Children => {
                &["FAMILY_ID", "LAST_NAME", "FIRST_NAME"]
            }
            // A baptism's family ID is optional, so the column is too.
            Self::Baptisms | Self::Deaths => &["LAST_NAME", "FIRST_NAME"],
            Self::Works => &["WORK_CODE", "DESCRIPTION"],
        }
    }

    /// Columns only this format has. Used to catch the wrong format being
    /// chosen, e.g. a Members file imported as Spouses (which would turn
    /// every head of household into a spouse).
    #[must_use]
    pub const fn distinctive_columns(self) -> &'static [&'static str] {
        match self {
            Self::Members => &[
                "RT",
                "ADDRESS",
                "CITY",
                "STATE",
                "ZIP",
                "HOME_PHONE",
                "ANN_MONTH",
            ],
            // Every Spouses column is also a Members column.
            Self::Spouses => &[],
            Self::Children => &["GROUP", "MONTH_NUMBER"],
            Self::Baptisms => &["DATE_BAPTISED", "WITNESS", "WHERE_BAPTISED"],
            Self::Deaths => &["YEAR_OF_DEATH", "DAY_OF_DEATH", "MON_OF_DEATH", "MONTH_NBR"],
            Self::Works => &["WORK_CODE", "DESCRIPTION"],
        }
    }

    /// What one row is called, singular and plural.
    #[must_use]
    pub const fn noun(self) -> (&'static str, &'static str) {
        match self {
            Self::Members => ("household", "households"),
            Self::Spouses => ("spouse", "spouses"),
            Self::Children => ("child", "children"),
            Self::Baptisms => ("baptism", "baptisms"),
            Self::Deaths => ("death", "deaths"),
            Self::Works => ("item", "items"),
        }
    }

    /// Why a repeated record is skipped, finishing "…appears more than
    /// once in the file; ___, so only the first is imported."
    #[must_use]
    pub const fn duplicate_rule(self) -> &'static str {
        match self {
            Self::Members => "a family ID belongs to one household",
            Self::Spouses => "a family has one spouse",
            Self::Children => "it's the same child",
            Self::Baptisms => "it's the same baptism",
            Self::Deaths => "it's the same record",
            Self::Works => "each work code is used once",
        }
    }

    /// Heading of the code column in the preview table, or `None` when the
    /// format has no code (deaths).
    #[must_use]
    pub const fn code_label(self) -> Option<&'static str> {
        match self {
            Self::Members | Self::Spouses | Self::Children | Self::Baptisms => Some("Family #"),
            Self::Deaths => None,
            Self::Works => Some("Code"),
        }
    }

    /// Heading of the extra column in the preview table.
    #[must_use]
    pub const fn detail_label(self) -> &'static str {
        match self {
            Self::Members => "City",
            Self::Spouses | Self::Children | Self::Baptisms => "Household",
            Self::Deaths => "Died",
            Self::Works => "Category",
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
    /// Family ID, or work code for Works; empty for Deaths.
    /// See [`ImportFormat::code_label`].
    pub code: String,
    pub name: String,
    /// Format-specific context, e.g. the city for a household or the
    /// household's name for a spouse. See [`ImportFormat::detail_label`].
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
                assert!(
                    format.columns().contains(distinctive),
                    "{format:?} {distinctive}"
                );
                for other in ImportFormat::ALL.iter().filter(|o| **o != format) {
                    assert!(
                        !other.columns().contains(distinctive),
                        "{distinctive} not distinctive"
                    );
                }
            }
        }
    }
}
