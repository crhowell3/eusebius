//! Search and filters for the Members tab's household list.
//!
//! Pure functions so they can be unit-tested; the table applies them to
//! the households it has already loaded.

use std::collections::BTreeMap;

use crate::Family;

/// Members, non-members, or both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MembershipFilter {
    #[default]
    All,
    Members,
    NonMembers,
}

impl MembershipFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Members, Self::NonMembers];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Members => "Members",
            Self::NonMembers => "Non-members",
        }
    }

    const fn allows(self, is_member: bool) -> bool {
        match self {
            Self::All => true,
            Self::Members => is_member,
            Self::NonMembers => !is_member,
        }
    }
}

/// Active, inactive, or both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    All,
    Active,
    Inactive,
}

impl StatusFilter {
    pub const ALL: [Self; 3] = [Self::All, Self::Active, Self::Inactive];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Active => "Active",
            Self::Inactive => "Inactive",
        }
    }

    const fn allows(self, is_active: bool) -> bool {
        match self {
            Self::All => true,
            Self::Active => is_active,
            Self::Inactive => !is_active,
        }
    }
}

/// Everything the Members tab can narrow households by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FamilyFilter {
    /// Free text; every word must match somewhere in the household.
    pub query: String,
    pub membership: MembershipFilter,
    pub status: StatusFilter,
    /// Exact mail route, e.g. "003".
    pub mail_route: Option<String>,
    /// City, ignoring case.
    pub city: Option<String>,
}

fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

impl FamilyFilter {
    /// Whether anything narrows the list.
    #[must_use]
    pub fn is_filtering(&self) -> bool {
        !self.query.trim().is_empty()
            || self.membership != MembershipFilter::All
            || self.status != StatusFilter::All
            || self.mail_route.is_some()
            || self.city.is_some()
    }

    /// Whether a household passes. `others` is the names of the rest of the
    /// household (spouse, children), so searching for them finds it too.
    #[must_use]
    pub fn matches(&self, family: &Family, others: &str) -> bool {
        if !self.membership.allows(family.is_member) || !self.status.allows(family.is_active) {
            return false;
        }
        if self
            .mail_route
            .as_deref()
            .is_some_and(|route| family.mail_route.trim() != route)
        {
            return false;
        }
        if self
            .city
            .as_deref()
            .is_some_and(|city| !family.city.trim().eq_ignore_ascii_case(city))
        {
            return false;
        }

        let text = format!(
            "{} {} {} {} {} {} {} {} {} {} {} {}",
            family.family_id,
            family.first_name,
            family.last_name,
            others,
            family.address,
            family.city,
            family.state,
            family.zip,
            family.email_address,
            family.home_phone,
            family.cell_phone,
            family.work_phone,
        )
        .to_lowercase();
        let phones = format!(
            "{} {} {}",
            digits(&family.home_phone),
            digits(&family.cell_phone),
            digits(&family.work_phone)
        );

        self.query.split_whitespace().all(|word| {
            let word = word.to_lowercase();
            if text.contains(&word) {
                return true;
            }
            // "9315550101" or "555.0101" finds "(931) 555-0101".
            let number = digits(&word);
            number.len() >= 3
                && number.len() == word.chars().filter(char::is_ascii_alphanumeric).count()
                && phones.contains(&number)
        })
    }
}

/// Distinct values for a dropdown, sorted, ignoring case and blanks.
/// The first spelling seen is the one shown.
#[must_use]
pub fn distinct_values<'a>(values: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for value in values {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            seen.entry(trimmed.to_lowercase())
                .or_insert_with(|| trimmed.to_string());
        }
    }
    seen.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn family(id: &str, first: &str, last: &str) -> Family {
        Family {
            family_id: id.to_string(),
            mail_route: "001".to_string(),
            first_name: first.to_string(),
            last_name: last.to_string(),
            is_member: true,
            is_active: true,
            city: "Springfield".to_string(),
            cell_phone: "(931) 555-0101".to_string(),
            email_address: "grace@example.com".to_string(),
            ..Family::default()
        }
    }

    fn search(query: &str) -> FamilyFilter {
        FamilyFilter {
            query: query.to_string(),
            ..FamilyFilter::default()
        }
    }

    #[test]
    fn nothing_set_matches_everything() {
        let filter = FamilyFilter::default();
        assert!(!filter.is_filtering());
        assert!(filter.matches(&family("0478", "Grace", "Rivera"), ""));
        assert!(!search("   ").is_filtering());
        assert!(search("x").is_filtering());
    }

    #[test]
    fn every_word_must_match_somewhere() {
        let grace = family("0478", "Grace", "Rivera");
        assert!(search("grace").matches(&grace, ""));
        assert!(search("RIVERA grace").matches(&grace, ""));
        assert!(search("0478").matches(&grace, ""));
        assert!(search("springfield").matches(&grace, ""));
        assert!(search("example.com").matches(&grace, ""));
        assert!(!search("grace turner").matches(&grace, ""));
    }

    #[test]
    fn spouse_and_children_names_find_the_household() {
        let grace = family("0478", "Grace", "Rivera");
        assert!(search("sam").matches(&grace, "Sam Rivera Anna Rivera"));
        assert!(!search("sam").matches(&grace, ""));
    }

    #[test]
    fn phone_numbers_match_with_or_without_punctuation() {
        let grace = family("0478", "Grace", "Rivera");
        for query in ["555-0101", "9315550101", "931.555.0101", "(931)", "5550101"] {
            assert!(search(query).matches(&grace, ""), "{query}");
        }
        assert!(!search("5550199").matches(&grace, ""));
        // A word with letters isn't treated as a phone number.
        assert!(!search("a5550101").matches(&grace, ""));
    }

    #[test]
    fn filters_narrow_by_flags_route_and_city() {
        let mut visitor = family("0209", "Elijah", "Turner");
        visitor.is_member = false;
        visitor.is_active = false;
        visitor.mail_route = "003".to_string();
        visitor.city = "shelbyville ".to_string();
        let grace = family("0478", "Grace", "Rivera");

        let members = FamilyFilter {
            membership: MembershipFilter::Members,
            ..FamilyFilter::default()
        };
        assert!(members.matches(&grace, "") && !members.matches(&visitor, ""));

        let inactive = FamilyFilter {
            status: StatusFilter::Inactive,
            ..FamilyFilter::default()
        };
        assert!(!inactive.matches(&grace, "") && inactive.matches(&visitor, ""));

        let route = FamilyFilter {
            mail_route: Some("003".to_string()),
            ..FamilyFilter::default()
        };
        assert!(!route.matches(&grace, "") && route.matches(&visitor, ""));

        let city = FamilyFilter {
            city: Some("Shelbyville".to_string()),
            ..FamilyFilter::default()
        };
        assert!(!city.matches(&grace, "") && city.matches(&visitor, ""));

        // Filters and search combine.
        let both = FamilyFilter {
            query: "turner".to_string(),
            membership: MembershipFilter::Members,
            ..FamilyFilter::default()
        };
        assert!(!both.matches(&visitor, ""));
    }

    #[test]
    fn dropdown_values_are_distinct_sorted_and_skip_blanks() {
        let cities = distinct_values(
            [
                "Springfield",
                "ardmore",
                " ",
                "Ardmore",
                "springfield ",
                "Pulaski",
            ]
            .into_iter(),
        );
        assert_eq!(cities, ["ardmore", "Pulaski", "Springfield"]);
    }
}
