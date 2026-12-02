//! Printable reports shared between the UI and the backend.
//!
//! The UI builds a [`ReportRequest`] (which report plus its options) and
//! sends it to the `print_report` command. The backend runs the matching
//! query, renders a printable page and opens it.
//!
//! To add a report: add a variant here, a `ReportKind` entry, and a query
//! function in `src-tauri/src/cmd/print/reports.rs`.

use serde::{Deserialize, Serialize};

pub const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Full month name for a 1-based month number.
#[must_use]
pub fn month_name(month: u32) -> Option<&'static str> {
    usize::try_from(month.checked_sub(1)?)
        .ok()
        .and_then(|i| MONTH_NAMES.get(i).copied())
}

/// Which people a report includes, based on the member / active flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeopleFilter {
    #[default]
    Everyone,
    Members,
    ActiveMembers,
}

impl PeopleFilter {
    pub const ALL: [Self; 3] = [Self::Everyone, Self::Members, Self::ActiveMembers];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Everyone => "Everyone",
            Self::Members => "Members",
            Self::ActiveMembers => "Active members",
        }
    }

    /// Whether someone with these flags is included.
    #[must_use]
    pub const fn includes(self, is_member: bool, is_active: bool) -> bool {
        match self {
            Self::Everyone => true,
            Self::Members => is_member,
            Self::ActiveMembers => is_member && is_active,
        }
    }
}

/// A report to print, with its options.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReportRequest {
    /// Birthdays of heads of household, spouses and (optionally) children.
    /// `month` is 1–12; `None` prints the whole year, grouped by month.
    Birthdays {
        month: Option<u32>,
        filter: PeopleFilter,
        include_children: bool,
    },
    /// Wedding anniversaries of each household.
    Anniversaries {
        month: Option<u32>,
        filter: PeopleFilter,
    },
    /// Who has signed up for each work item, with contact details.
    /// Narrow to one category or one work item, or leave both empty for all.
    WorkSignups {
        category_id: Option<i64>,
        work_id: Option<i64>,
        /// Include work items nobody has signed up for yet.
        include_empty: bool,
        /// Blank rows added under each work item for people to write in.
        blank_lines: u32,
    },
    /// Household directory: names, address, phone, email.
    Directory {
        filter: PeopleFilter,
        include_children: bool,
    },
    /// Everyone on the bulletin email list.
    BulletinEmails { filter: PeopleFilter },
    /// Deaths recorded, optionally for one year.
    Deaths { year: Option<i32> },
    /// Baptisms recorded, optionally for one year.
    Baptisms { year: Option<i32> },
}

/// The report types, in the order the UI lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportKind {
    Birthdays,
    Anniversaries,
    WorkSignups,
    Directory,
    BulletinEmails,
    Deaths,
    Baptisms,
}

impl ReportKind {
    pub const ALL: [Self; 7] = [
        Self::Birthdays,
        Self::Anniversaries,
        Self::WorkSignups,
        Self::Directory,
        Self::BulletinEmails,
        Self::Deaths,
        Self::Baptisms,
    ];

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Birthdays => "Birthdays",
            Self::Anniversaries => "Anniversaries",
            Self::WorkSignups => "Work sign-ups",
            Self::Directory => "Member directory",
            Self::BulletinEmails => "Bulletin email list",
            Self::Deaths => "Deaths",
            Self::Baptisms => "Baptisms",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Birthdays => "Birthdays for a month or the whole year, sorted by day.",
            Self::Anniversaries => "Household wedding anniversaries for a month or the year.",
            Self::WorkSignups => {
                "Who signed up for each work item, with phone and email. Can add blank lines for a sign-up sheet."
            }
            Self::Directory => "Every household with address, phone and email.",
            Self::BulletinEmails => "Names and email addresses of everyone on the bulletin list.",
            Self::Deaths => "Recorded deaths, for one year or all years.",
            Self::Baptisms => "Recorded baptisms with location and witness.",
        }
    }

    /// The request with this report's default options.
    #[must_use]
    pub const fn default_request(self, current_month: u32, current_year: i32) -> ReportRequest {
        match self {
            Self::Birthdays => ReportRequest::Birthdays {
                month: Some(current_month),
                filter: PeopleFilter::Everyone,
                include_children: true,
            },
            Self::Anniversaries => ReportRequest::Anniversaries {
                month: Some(current_month),
                filter: PeopleFilter::Everyone,
            },
            Self::WorkSignups => ReportRequest::WorkSignups {
                category_id: None,
                work_id: None,
                include_empty: true,
                blank_lines: 0,
            },
            Self::Directory => ReportRequest::Directory {
                filter: PeopleFilter::Everyone,
                include_children: true,
            },
            Self::BulletinEmails => ReportRequest::BulletinEmails {
                filter: PeopleFilter::Everyone,
            },
            Self::Deaths => ReportRequest::Deaths {
                year: Some(current_year),
            },
            Self::Baptisms => ReportRequest::Baptisms {
                year: Some(current_year),
            },
        }
    }
}

impl ReportRequest {
    #[must_use]
    pub const fn kind(&self) -> ReportKind {
        match self {
            Self::Birthdays { .. } => ReportKind::Birthdays,
            Self::Anniversaries { .. } => ReportKind::Anniversaries,
            Self::WorkSignups { .. } => ReportKind::WorkSignups,
            Self::Directory { .. } => ReportKind::Directory,
            Self::BulletinEmails { .. } => ReportKind::BulletinEmails,
            Self::Deaths { .. } => ReportKind::Deaths,
            Self::Baptisms { .. } => ReportKind::Baptisms,
        }
    }
}

/// What `print_report` did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PrintOutcome {
    /// The preview was opened; `rows` records were included.
    Opened { rows: usize },
    /// Nothing matched the options, so no preview was opened.
    Empty,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_names_are_one_based() {
        assert_eq!(month_name(1), Some("January"));
        assert_eq!(month_name(12), Some("December"));
        assert_eq!(month_name(0), None);
        assert_eq!(month_name(13), None);
    }

    #[test]
    fn people_filter_rules() {
        assert!(PeopleFilter::Everyone.includes(false, false));
        assert!(PeopleFilter::Members.includes(true, false));
        assert!(!PeopleFilter::Members.includes(false, true));
        assert!(PeopleFilter::ActiveMembers.includes(true, true));
        assert!(!PeopleFilter::ActiveMembers.includes(true, false));
    }

    #[test]
    fn every_kind_round_trips_through_its_default_request() {
        for kind in ReportKind::ALL {
            assert_eq!(kind.default_request(3, 2026).kind(), kind);
        }
    }
}
