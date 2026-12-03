//! What's already in Eusebius, so the preview can say for each record
//! whether it's new, already there, or waiting on its household.

use std::collections::{HashMap, HashSet};

use models::ImportStatus;
use sqlx::SqlitePool;

use super::alpha5::{Entry, Record, baptism_key, child_key, death_key};

/// Tag of the category that works without a category go into. Created by
/// the first migration.
pub const MISC_TAG: &str = "MISC";

/// Category letter to category name, from the `A0`-style rows of a Works file.
pub fn file_categories(entries: &[Entry]) -> HashMap<String, String> {
    entries
        .iter()
        .filter_map(|e| match &e.record {
            Record::Category { letter, name, .. } => Some((letter.clone(), name.clone())),
            _ => None,
        })
        .collect()
}

/// Where a work item's category comes from.
#[derive(Debug, PartialEq, Eq)]
pub enum CategoryMatch {
    /// Already in Eusebius, by tag (the letter) or by name.
    Existing { id: i64, name: String },
    /// Will be created from the file's `A0` row.
    New { name: String },
    /// No category for this letter anywhere: Miscellaneous.
    Misc { id: Option<i64> },
}

pub struct Existing {
    /// Family ID to head-of-household name.
    households: HashMap<String, String>,
    spouses: HashSet<String>,
    children: HashSet<String>,
    baptisms: HashSet<String>,
    deaths: HashSet<String>,
    /// (id, tag, name)
    categories: Vec<(i64, String, String)>,
    /// (category id, lower-cased description)
    works: HashSet<(i64, String)>,
}

impl Existing {
    pub async fn load(pool: &SqlitePool) -> Result<Self, sqlx::Error> {
        let households: Vec<(String, String, String)> =
            sqlx::query_as("SELECT family_id, first_name, last_name FROM families")
                .fetch_all(pool)
                .await?;
        let spouses: Vec<String> = sqlx::query_scalar("SELECT family_id FROM spouses")
            .fetch_all(pool)
            .await?;
        let children: Vec<(String, String, String)> =
            sqlx::query_as("SELECT family_id, first_name, last_name FROM children")
                .fetch_all(pool)
                .await?;
        let baptisms: Vec<(String, String, String)> =
            sqlx::query_as("SELECT first_name, last_name, date_baptized FROM baptisms")
                .fetch_all(pool)
                .await?;
        let deaths: Vec<(String, String, String)> =
            sqlx::query_as("SELECT first_name, last_name, date_of_death FROM deaths")
                .fetch_all(pool)
                .await?;
        let categories: Vec<(i64, String, String)> =
            sqlx::query_as("SELECT id, tag, name FROM categories")
                .fetch_all(pool)
                .await?;
        let works: Vec<(i64, String)> = sqlx::query_as("SELECT category_id, description FROM works")
            .fetch_all(pool)
            .await?;

        Ok(Self {
            households: households
                .into_iter()
                .map(|(id, first, last)| (id, format!("{first} {last}")))
                .collect(),
            spouses: spouses.into_iter().collect(),
            children: children
                .iter()
                .map(|(id, first, last)| child_key(id, first, last))
                .collect(),
            baptisms: baptisms
                .iter()
                .map(|(first, last, date)| baptism_key(first, last, date))
                .collect(),
            deaths: deaths
                .iter()
                .map(|(first, last, date)| death_key(first, last, date))
                .collect(),
            categories,
            works: works
                .into_iter()
                .map(|(id, description)| (id, description.trim().to_lowercase()))
                .collect(),
        })
    }

    /// Which category work items with this letter go into. Mirrors
    /// `write::category_id`, which makes the same choice when importing.
    pub fn category_for(&self, letter: &str, file: &HashMap<String, String>) -> CategoryMatch {
        let found = |pred: &dyn Fn(&(i64, String, String)) -> bool| {
            self.categories
                .iter()
                .find(|c| pred(c))
                .map(|(id, _, name)| CategoryMatch::Existing {
                    id: *id,
                    name: name.clone(),
                })
        };

        if let Some(m) = found(&|(_, tag, _)| tag.eq_ignore_ascii_case(letter)) {
            return m;
        }
        if let Some(name) = file.get(letter) {
            return found(&|(_, _, existing)| existing.trim().eq_ignore_ascii_case(name.trim()))
                .unwrap_or_else(|| CategoryMatch::New { name: name.clone() });
        }
        CategoryMatch::Misc {
            id: self
                .categories
                .iter()
                .find(|(_, tag, _)| tag == MISC_TAG)
                .map(|(id, _, _)| *id),
        }
    }

    pub fn status(&self, record: &Record, file: &HashMap<String, String>) -> ImportStatus {
        let has_household = |id: &str| self.households.contains_key(id);
        let exists = match record {
            Record::Household(f) => has_household(&f.family_id),
            Record::Spouse(s) if !has_household(&s.family_id) => return ImportStatus::NoHousehold,
            Record::Spouse(s) => self.spouses.contains(&s.family_id),
            Record::Child(c) if !has_household(&c.family_id) => return ImportStatus::NoHousehold,
            Record::Child(_) => self.children.contains(&record.key()),
            Record::Death(_) => self.deaths.contains(&record.key()),
            Record::Baptism(_) => self.baptisms.contains(&record.key()),
            Record::Category { letter, .. } => {
                matches!(self.category_for(letter, file), CategoryMatch::Existing { .. })
            }
            Record::Work {
                letter,
                description,
                ..
            } => {
                let id = match self.category_for(letter, file) {
                    CategoryMatch::Existing { id, .. } | CategoryMatch::Misc { id: Some(id) } => id,
                    CategoryMatch::New { .. } | CategoryMatch::Misc { id: None } => {
                        return ImportStatus::New;
                    }
                };
                self.works
                    .contains(&(id, description.trim().to_lowercase()))
            }
        };
        if exists {
            ImportStatus::AlreadyExists
        } else {
            ImportStatus::New
        }
    }

    /// The preview's format-specific column, and any note that depends on
    /// what's in Eusebius.
    pub fn detail(&self, record: &Record, file: &HashMap<String, String>) -> (String, Option<String>) {
        let household = |id: &str| self.households.get(id).cloned().unwrap_or_default();
        match record {
            Record::Household(f) => (f.city.clone(), None),
            Record::Spouse(s) => (household(&s.family_id), None),
            Record::Child(c) => (household(&c.family_id), None),
            Record::Baptism(b) if b.family_id.is_empty() => (String::new(), None),
            Record::Baptism(b) => self.households.get(&b.family_id).map_or_else(
                || {
                    let note = format!(
                        "Family {} isn't in Eusebius yet; the baptism is imported and links to \
                         that household once it's added.",
                        b.family_id
                    );
                    (String::new(), Some(note))
                },
                |name| (name.clone(), None),
            ),
            Record::Death(d) => (d.date_of_death.clone(), None),
            Record::Category { .. } => ("(category)".to_string(), None),
            Record::Work { letter, .. } => match self.category_for(letter, file) {
                CategoryMatch::Existing { name, .. } | CategoryMatch::New { name } => (name, None),
                CategoryMatch::Misc { .. } => (
                    "Miscellaneous".to_string(),
                    Some(format!(
                        "There's no {letter}0 category in this file or in Eusebius, so this goes into Miscellaneous."
                    )),
                ),
            },
        }
    }
}
