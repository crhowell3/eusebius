//! Reads Alpha 5 exports (`.asc`): comma-separated, a header row, `T`/`F`
//! booleans, `MM/DD/YYYY` dates. Alpha 5 doesn't quote fields: quotes are
//! part of the text, and commas inside text were written as two spaces.
//! Which table a file came from is chosen by the user as an
//! [`ImportFormat`]:
//!
//! - Members: each row is a household, a Eusebius family (head of household).
//! - Spouses: each row is the spouse of the household with that family ID.
//! - Children: each row is a child of the household with that family ID.
//! - Baptisms, Deaths: one record per row.
//! - Works: `A0` rows are categories, `A1`, `A2`... are work items in them.
//!
//! Nothing here touches the database. A row that can't be imported becomes
//! a [`Problem`]; a value that had to be adjusted or dropped becomes a
//! warning on the record, so the user sees both before importing.

use std::collections::{HashMap, HashSet};

use models::{Baptism, Child, Death, Family, ImportFormat, MONTH_NAMES, Spouse, month_name};

/// One row, converted for the table its format fills.
pub enum Record {
    Household(Family),
    Spouse(Spouse),
    Child(Child),
    Baptism(Baptism),
    Death(Death),
    /// A Works row whose code ends in 0, e.g. `A0,ADULT EDUCATION`.
    Category { code: String, letter: String, name: String },
    /// Any other Works row, e.g. `A1,TEACH BIBLE CLASS`.
    Work { code: String, letter: String, description: String },
}

impl Record {
    /// Family ID, or work code; empty for a death.
    pub fn code(&self) -> &str {
        match self {
            Self::Household(f) => &f.family_id,
            Self::Spouse(s) => &s.family_id,
            Self::Child(c) => &c.family_id,
            Self::Baptism(b) => &b.family_id,
            Self::Death(_) => "",
            Self::Category { code, .. } | Self::Work { code, .. } => code,
        }
    }

    pub fn name(&self) -> String {
        let (first, last) = match self {
            Self::Household(f) => (&f.first_name, &f.last_name),
            Self::Spouse(s) => (&s.first_name, &s.last_name),
            Self::Child(c) => (&c.first_name, &c.last_name),
            Self::Baptism(b) => (&b.first_name, &b.last_name),
            Self::Death(d) => (&d.first_name, &d.last_name),
            Self::Category { name, .. } => return name.clone(),
            Self::Work { description, .. } => return description.clone(),
        };
        format!("{first} {last}")
    }

    /// Two rows with the same key are the same record.
    pub fn key(&self) -> String {
        match self {
            Self::Child(c) => child_key(&c.family_id, &c.first_name, &c.last_name),
            Self::Baptism(b) => baptism_key(&b.first_name, &b.last_name, &b.date_baptized),
            Self::Death(d) => death_key(&d.first_name, &d.last_name, &d.date_of_death),
            _ => self.code().to_lowercase(),
        }
    }

    /// How the record is named in messages.
    fn describe(&self) -> String {
        match self {
            Self::Household(_) | Self::Spouse(_) => format!("Family ID {}", self.code()),
            Self::Baptism(b) if b.date_baptized.is_empty() => self.name(),
            Self::Baptism(b) => format!("{} ({})", self.name(), b.date_baptized),
            Self::Child(c) => format!("{} in family {}", self.name(), c.family_id),
            Self::Death(d) if d.date_of_death.is_empty() => self.name(),
            Self::Death(d) => format!("{} ({})", self.name(), d.date_of_death),
            Self::Category { code, .. } | Self::Work { code, .. } => format!("Work code {code}"),
        }
    }
}

/// Identifies a child: same family and name (ignoring case).
pub fn child_key(family_id: &str, first: &str, last: &str) -> String {
    format!("{family_id}|{}|{}", first.trim(), last.trim()).to_lowercase()
}

/// Identifies a baptism: same name and date (ignoring case). Family ID
/// isn't part of it, since one family can have several baptisms.
pub fn baptism_key(first: &str, last: &str, date: &str) -> String {
    format!("baptism|{}|{}|{date}", first.trim(), last.trim()).to_lowercase()
}

/// Identifies a death: same name and date (ignoring case).
pub fn death_key(first: &str, last: &str, date: &str) -> String {
    format!("{}|{}|{date}", first.trim(), last.trim()).to_lowercase()
}

/// A record ready to insert, with notes about anything adjusted.
pub struct Entry {
    pub line: usize,
    pub record: Record,
    pub warnings: Vec<String>,
}

/// A line that can't be imported.
#[derive(Debug, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub message: String,
}

#[derive(Default)]
pub struct Parsed {
    pub entries: Vec<Entry>,
    pub problems: Vec<Problem>,
}

/// Parses an Alpha 5 export of the given format.
///
/// # Errors
///
/// Returns an error if the file can't be read as CSV, lacks a column the
/// format requires, or looks like a different format.
pub fn parse(bytes: &[u8], format: ImportFormat) -> Result<Parsed, String> {
    let text = decode(bytes);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        // Alpha 5 never quotes; `"TINY TOES" MINISTRY` keeps its quotes.
        .quoting(false)
        .from_reader(text.as_bytes());

    let columns = Columns::from_headers(
        reader
            .headers()
            .map_err(|e| format!("Couldn't read the header row: {e}"))?,
    );
    columns.check_format(format)?;

    let mut parsed = Parsed::default();
    let mut seen: HashSet<String> = HashSet::new();

    for result in reader.records() {
        let record = match result {
            Ok(record) => record,
            Err(e) => {
                let line = e.position().map_or(0, |p| line_at(&text, p.byte()));
                parsed.problems.push(Problem {
                    line,
                    message: format!("Couldn't read this line: {e}"),
                });
                continue;
            }
        };
        let line = record.position().map_or(0, |p| line_at(&text, p.byte()));

        // Alpha 5 leaves blank lines at the end of the file.
        if record.iter().all(|field| field.trim().is_empty()) {
            continue;
        }

        let row = Row {
            record: &record,
            columns: &columns,
        };
        let converted = match format {
            ImportFormat::Members => convert_member(&row),
            ImportFormat::Spouses => convert_spouse(&row),
            ImportFormat::Children => convert_child(&row),
            ImportFormat::Baptisms => convert_baptism(&row),
            ImportFormat::Deaths => convert_death(&row),
            ImportFormat::Works => convert_work(&row),
        };
        match converted {
            Ok((record, warnings)) => {
                if seen.insert(record.key()) {
                    parsed.entries.push(Entry {
                        line,
                        record,
                        warnings,
                    });
                } else {
                    parsed.problems.push(Problem {
                        line,
                        message: format!(
                            "{} appears more than once in the file; {}, so only the first is imported.",
                            record.describe(),
                            format.duplicate_rule()
                        ),
                    });
                }
            }
            Err(message) => parsed.problems.push(Problem { line, message }),
        }
    }

    Ok(parsed)
}

// ─────────────────────────────────────────────────────────────
// Reading the file
// ─────────────────────────────────────────────────────────────

/// Windows-1252 characters for bytes 0x80–0x9F (the rest match Latin-1).
const CP1252_HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž',
    '\u{8F}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}',
    'ž', 'Ÿ',
];

/// UTF-8 if the file is valid UTF-8, otherwise Windows-1252 (what older
/// Windows programs like Alpha 5 usually write), so accented names survive.
fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    std::str::from_utf8(bytes).map_or_else(
        |_| {
            bytes
                .iter()
                .map(|&b| {
                    b.checked_sub(0x80)
                        .and_then(|i| CP1252_HIGH.get(usize::from(i)).copied())
                        .unwrap_or_else(|| char::from(b))
                })
                .collect()
        },
        str::to_string,
    )
}

/// 1-based line number of the record starting at `byte`. With `\r\n`
/// endings the csv crate reports a record as starting on the previous
/// line's `\n`, so line-ending bytes at the start are skipped first.
fn line_at(text: &str, byte: u64) -> usize {
    let bytes = text.as_bytes();
    let start = usize::try_from(byte).unwrap_or(usize::MAX).min(bytes.len());
    let newlines_before = text
        .get(..start)
        .map_or(0, |before| before.matches('\n').count());
    let newlines_at_start = bytes.get(start..).map_or(0, |rest| {
        rest.iter()
            .take_while(|&&b| b == b'\r' || b == b'\n')
            .filter(|&&b| b == b'\n')
            .count()
    });
    newlines_before
        .saturating_add(newlines_at_start)
        .saturating_add(1)
}

/// Where each column is in this file, by upper-cased header name.
struct Columns(HashMap<String, usize>);

impl Columns {
    fn from_headers(headers: &csv::StringRecord) -> Self {
        let mut map = HashMap::new();
        for (index, header) in headers.iter().enumerate() {
            let header = header.trim().to_ascii_uppercase();
            if !header.is_empty() {
                map.entry(header).or_insert(index);
            }
        }
        Self(map)
    }

    fn has(&self, column: &str) -> bool {
        self.0.contains_key(column)
    }

    /// Rejects a file that lacks the format's required columns, or that
    /// looks like a different format.
    fn check_format(&self, format: ImportFormat) -> Result<(), String> {
        let missing: Vec<&str> = format
            .required_columns()
            .iter()
            .copied()
            .filter(|c| !self.has(c))
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "This doesn't look like an Alpha 5 {} export: the header row has no {} column. \
                 Export the table with field names in the first row.",
                format.label(),
                missing.join(", ")
            ));
        }

        for other in ImportFormat::ALL.iter().filter(|o| **o != format) {
            let found: Vec<&str> = other
                .distinctive_columns()
                .iter()
                .copied()
                .filter(|c| self.has(c))
                .collect();
            if found.len() >= 2 {
                return Err(format!(
                    "This looks like a {other} export, not {chosen}: it has {} columns. \
                     Choose {other} as the format, or pick the {chosen} file.",
                    found.join(", "),
                    other = other.label(),
                    chosen = format.label(),
                ));
            }
        }

        let own = format.distinctive_columns();
        if !own.is_empty() && !own.iter().any(|c| self.has(c)) {
            return Err(format!(
                "This doesn't look like a {} export: it has none of the {} columns. \
                 Check which Alpha 5 table it came from and choose that format.",
                format.label(),
                own.join(", ")
            ));
        }
        Ok(())
    }
}

struct Row<'a> {
    record: &'a csv::StringRecord,
    columns: &'a Columns,
}

impl Row<'_> {
    /// The trimmed value of a column, or "" if the column or value is missing.
    fn get(&self, column: &str) -> &str {
        self.columns
            .0
            .get(column)
            .and_then(|&i| self.record.get(i))
            .map_or("", str::trim)
    }
}

// ─────────────────────────────────────────────────────────────
// Converting one row
// ─────────────────────────────────────────────────────────────

/// Family ID and names, which every format about people in a household needs.
fn identity(row: &Row) -> Result<(String, String, String), String> {
    let family_id = family_id(row.get("FAMILY_ID"))?;
    let (first_name, last_name) = names(row, &format!("Family {family_id}"))?;
    Ok((family_id, first_name, last_name))
}

/// First and last name, both required. `who` starts the error message.
fn names(row: &Row, who: &str) -> Result<(String, String), String> {
    let first_name = row.get("FIRST_NAME").to_string();
    let last_name = row.get("LAST_NAME").to_string();
    if first_name.is_empty() || last_name.is_empty() {
        return Err(format!(
            "{who} has no {}; Eusebius needs a first and last name.",
            if first_name.is_empty() { "first name" } else { "last name" }
        ));
    }
    Ok((first_name, last_name))
}

fn convert_child(row: &Row) -> Result<(Record, Vec<String>), String> {
    let mut warnings = Vec::new();
    let (family_id, first_name, last_name) = identity(row)?;
    let is_member = flag(row, "MBR", &mut warnings);
    let is_active = active(row, &mut warnings);
    let (email_address, on_bulletin_email_list) = email_and_bulletin(row, &mut warnings);

    let child = Child {
        id: 0,
        person_id: None,
        family_id,
        first_name,
        last_name,
        date_of_birth: date_of_birth(row, &mut warnings),
        is_member,
        is_active,
        cell_phone: phone("Cell phone", row.get("CELL"), &mut warnings),
        work_phone: phone("Work phone", row.get("WORK_PHONE"), &mut warnings),
        email_address,
        on_bulletin_email_list,
    };
    Ok((Record::Child(child), warnings))
}

/// The family ID is optional: someone baptized here may not be a member.
fn convert_baptism(row: &Row) -> Result<(Record, Vec<String>), String> {
    let mut warnings = Vec::new();
    let raw_id = row.get("FAMILY_ID");
    let family_id = if raw_id.is_empty() {
        String::new()
    } else {
        family_id(raw_id).unwrap_or_else(|_| {
            warnings.push(format!(
                "Family ID \u{201c}{raw_id}\u{201d} isn't a number up to 4 digits; \
                 imported without a household link."
            ));
            String::new()
        })
    };
    let who = if family_id.is_empty() {
        "A baptism".to_string()
    } else {
        format!("The baptism in family {family_id}")
    };
    let (first_name, last_name) = names(row, &who)?;

    let raw = row.get("DATE_BAPTISED");
    let date_baptized = parse_date(raw).map_or_else(
        || {
            warnings.push(if raw.is_empty() {
                "No baptism date; left blank.".to_string()
            } else {
                format!("Baptism date \u{201c}{raw}\u{201d} couldn't be read; left blank.")
            });
            String::new()
        },
        |(y, m, d)| format!("{y:04}-{m:02}-{d:02}"),
    );

    let baptism = Baptism {
        id: 0,
        // Linked to the person afterwards, by family ID and name.
        person_id: None,
        family_id,
        last_name,
        first_name,
        date_baptized,
        witness: row.get("WITNESS").to_string(),
        location: row.get("WHERE_BAPTISED").to_string(),
        household_name: String::new(),
    };
    Ok((Record::Baptism(baptism), warnings))
}

fn convert_death(row: &Row) -> Result<(Record, Vec<String>), String> {
    let mut warnings = Vec::new();
    let (first_name, last_name) = names(row, "This death record")?;

    let year_raw = row.get("YEAR_OF_DEATH");
    let month_raw = row.get("MON_OF_DEATH");
    let day_raw = row.get("DAY_OF_DEATH");
    let year = year_raw
        .parse::<i32>()
        .ok()
        .filter(|_| year_raw.len() == 4);
    let month = month_number(month_raw).or_else(|| month_number(row.get("MONTH_NBR")));
    let day = day_number(day_raw);

    let date = match (year, month, day) {
        (Some(y), Some(m), Some(d)) if chrono::NaiveDate::from_ymd_opt(y, m, d).is_some() => {
            format!("{y:04}-{m:02}-{d:02}")
        }
        _ if year_raw.is_empty() && month_raw.is_empty() && day_raw.is_empty() => {
            warnings.push("No date of death; left blank.".to_string());
            String::new()
        }
        _ => {
            warnings.push(format!(
                "Date of death (year \u{201c}{year_raw}\u{201d}, month \u{201c}{month_raw}\u{201d}, \
                 day \u{201c}{day_raw}\u{201d}) couldn't be read; left blank."
            ));
            String::new()
        }
    };

    let death = Death {
        id: 0,
        first_name,
        last_name,
        date_of_death: date,
    };
    Ok((Record::Death(death), warnings))
}

/// `A0` is a category; `A1`, `A12` are work items in category A.
fn convert_work(row: &Row) -> Result<(Record, Vec<String>), String> {
    let raw = row.get("WORK_CODE").to_ascii_uppercase();
    let letter: String = raw.chars().take_while(char::is_ascii_alphabetic).collect();
    let number = raw.get(letter.len()..).unwrap_or_default();
    if letter.is_empty() || number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return Err(if raw.is_empty() {
            "No WORK_CODE; every work item needs one.".to_string()
        } else {
            format!(
                "Work code \u{201c}{raw}\u{201d} isn't letters followed by a number (like A1)."
            )
        });
    }

    let text = restore_commas(row.get("DESCRIPTION"));
    if text.is_empty() {
        return Err(format!("Work code {raw} has no description."));
    }

    let is_category = number.trim_start_matches('0').is_empty();
    let record = if is_category {
        Record::Category {
            code: raw,
            letter,
            name: text,
        }
    } else {
        Record::Work {
            code: raw,
            letter,
            description: text,
        }
    };
    Ok((record, Vec::new()))
}

/// Alpha 5 writes a comma inside text as two spaces
/// ("DOCTORS  ETC."); this puts the commas back ("DOCTORS, ETC.").
fn restore_commas(text: &str) -> String {
    text.split("  ")
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Email and bulletin flag, warning if on the list with no address.
fn email_and_bulletin(row: &Row, warnings: &mut Vec<String>) -> (String, bool) {
    let email_address = email(row.get("EMAIL_ADDRESS"), warnings);
    let on_list = flag(row, "EMAIL_BULLETIN", warnings);
    if on_list && email_address.is_empty() {
        warnings.push("On the bulletin email list but has no email address.".to_string());
    }
    (email_address, on_list)
}

/// Active unless `ACTIVE` is false or an `INACTIVE` column says otherwise.
fn active(row: &Row, warnings: &mut Vec<String>) -> bool {
    let active = flag(row, "ACTIVE", warnings);
    let inactive = flag(row, "INACTIVE", warnings);
    if active && inactive {
        warnings.push("Marked both Active and Inactive; imported as not active.".to_string());
    }
    active && !inactive
}

fn convert_spouse(row: &Row) -> Result<(Record, Vec<String>), String> {
    let mut warnings = Vec::new();
    let (family_id, first_name, last_name) = identity(row)?;
    let is_member = flag(row, "MBR", &mut warnings);
    let is_active = active(row, &mut warnings);
    let (email_address, on_bulletin_email_list) = email_and_bulletin(row, &mut warnings);

    let spouse = Spouse {
        family_id,
        first_name,
        last_name,
        date_of_birth: date_of_birth(row, &mut warnings),
        is_member,
        is_active,
        cell_phone: phone("Cell phone", row.get("CELL"), &mut warnings),
        work_phone: phone("Work phone", row.get("WORK_PHONE"), &mut warnings),
        email_address,
        on_bulletin_email_list,
    };
    Ok((Record::Spouse(spouse), warnings))
}

fn convert_member(row: &Row) -> Result<(Record, Vec<String>), String> {
    let mut warnings = Vec::new();
    let (family_id, first_name, last_name) = identity(row)?;

    let is_member = flag(row, "MBR", &mut warnings);
    let is_active = active(row, &mut warnings);
    let (anniversary_month, anniversary_day) = anniversary(row, &mut warnings);
    let (email_address, on_bulletin_email_list) = email_and_bulletin(row, &mut warnings);

    let family = Family {
        family_id,
        mail_route: mail_route(row.get("RT"), &mut warnings),
        first_name,
        last_name,
        is_member,
        is_active,
        date_of_birth: date_of_birth(row, &mut warnings),
        anniversary_month,
        anniversary_day,
        home_phone: phone("Home phone", row.get("HOME_PHONE"), &mut warnings),
        cell_phone: phone("Cell phone", row.get("CELL"), &mut warnings),
        work_phone: phone("Work phone", row.get("WORK_PHONE"), &mut warnings),
        address: row.get("ADDRESS").to_string(),
        city: row.get("CITY").to_string(),
        state: state(row.get("STATE"), &mut warnings),
        zip: zip(row.get("ZIP"), &mut warnings),
        email_address,
        on_bulletin_email_list,
    };
    Ok((Record::Household(family), warnings))
}

/// Eusebius family IDs are four digits, zero-padded ("0478").
fn family_id(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("No FAMILY_ID; every household needs one.".to_string());
    }
    match raw.parse::<u32>() {
        Ok(n) if raw.chars().all(|c| c.is_ascii_digit()) && n <= 9999 => Ok(format!("{n:04}")),
        _ => Err(format!(
            "Family ID \u{201c}{raw}\u{201d} isn't a number up to 4 digits, which Eusebius requires."
        )),
    }
}

/// `T`/`F` (also Y/N, true/false, 1/0). Blank means false.
fn flag(row: &Row, column: &str, warnings: &mut Vec<String>) -> bool {
    match row.get(column).to_ascii_uppercase().as_str() {
        "T" | "Y" | "YES" | "TRUE" | "1" => true,
        "F" | "N" | "NO" | "FALSE" | "0" | "" => false,
        other => {
            warnings.push(format!(
                "{column} is \u{201c}{other}\u{201d}, not T or F; treated as F."
            ));
            false
        }
    }
}

/// Eusebius mail routes are exactly three digits.
fn mail_route(raw: &str, warnings: &mut Vec<String>) -> String {
    if raw.is_empty() {
        warnings.push("No mail route (RT); set to 000.".to_string());
        return "000".to_string();
    }
    match raw.parse::<u32>() {
        Ok(n) if raw.chars().all(|c| c.is_ascii_digit()) && n <= 999 => format!("{n:03}"),
        _ => {
            warnings.push(format!(
                "Mail route \u{201c}{raw}\u{201d} isn't 3 digits; set to 000."
            ));
            "000".to_string()
        }
    }
}

/// Reads `MM/DD/YYYY` (also `M/D/YYYY` and `YYYY-MM-DD`) as (y, m, d).
fn parse_date(raw: &str) -> Option<(i32, u32, u32)> {
    let (y, m, d) = if raw.contains('/') {
        let mut parts = raw.split('/');
        let m = parts.next()?;
        let d = parts.next()?;
        let y = parts.next()?;
        (y, m, d)
    } else {
        let mut parts = raw.split('-');
        let y = parts.next()?;
        let m = parts.next()?;
        let d = parts.next()?;
        (y, m, d)
    };
    // Two-digit years are ambiguous (1924 or 2024?), so they're rejected.
    if y.trim().len() != 4 {
        return None;
    }
    let (y, m, d) = (
        y.trim().parse().ok()?,
        m.trim().parse().ok()?,
        d.trim().parse().ok()?,
    );
    chrono::NaiveDate::from_ymd_opt(y, m, d)?;
    Some((y, m, d))
}

fn date_of_birth(row: &Row, warnings: &mut Vec<String>) -> String {
    let raw = row.get("DOB");
    if let Some((y, m, d)) = parse_date(raw) {
        return format!("{y:04}-{m:02}-{d:02}");
    }
    if !raw.is_empty() {
        warnings.push(format!(
            "Date of birth \u{201c}{raw}\u{201d} couldn't be read; left blank."
        ));
        return String::new();
    }

    // No DOB, but Alpha 5 may still have the month and day on their own.
    let month = month_number(row.get("BIRTH_MONTH_NBR"))
        .or_else(|| month_number(row.get("BIRTH_MONTH")))
        .or_else(|| month_number(row.get("MONTH_NUMBER")));
    let day = day_number(row.get("BIRTH_DAY"));
    if let (Some(m), Some(d)) = (month, day) {
        warnings.push(format!(
            "Birthday {} {d} has no year, and Eusebius needs a full date of birth; \
             add the year after importing.",
            month_name(m).unwrap_or_default()
        ));
    }
    String::new()
}

/// 1–12 from "Oct", "October", "10" or "010".
fn month_number(raw: &str) -> Option<u32> {
    if raw.is_empty() {
        return None;
    }
    if let Ok(n) = raw.parse::<u32>() {
        return (1..=12).contains(&n).then_some(n);
    }
    let lower = raw.to_lowercase();
    if lower.len() < 3 {
        return None;
    }
    MONTH_NAMES
        .iter()
        .zip(1_u32..)
        .find(|(name, _)| name.to_lowercase().starts_with(&lower))
        .map(|(_, n)| n)
}

fn day_number(raw: &str) -> Option<u32> {
    raw.parse::<u32>().ok().filter(|d| (1..=31).contains(d))
}

/// Eusebius stores anniversaries as "Oct" and "09".
fn anniversary(row: &Row, warnings: &mut Vec<String>) -> (String, String) {
    let month_raw = row.get("ANN_MONTH");
    let month = month_number(month_raw).or_else(|| month_number(row.get("ANN_MONTH_NBR")));
    let day_raw = row.get("ANN_DAY");
    let day = day_number(day_raw);

    let month_text = month
        .and_then(month_name)
        .map(|name| name.chars().take(3).collect::<String>())
        .unwrap_or_default();
    let day_text = day.map(|d| format!("{d:02}")).unwrap_or_default();

    if month.is_none() && !month_raw.is_empty() {
        warnings.push(format!(
            "Anniversary month \u{201c}{month_raw}\u{201d} couldn't be read; left blank."
        ));
    }
    if day.is_none() && !day_raw.is_empty() {
        warnings.push(format!(
            "Anniversary day \u{201c}{day_raw}\u{201d} couldn't be read; left blank."
        ));
    }
    if month.is_some() != day.is_some() && (month.is_some() || day.is_some()) {
        warnings.push("Anniversary has only a month or only a day.".to_string());
    }
    (month_text, day_text)
}

/// "(931) 555-0101", as the Eusebius form writes it. Anything that isn't a
/// 10-digit US number is kept as typed, with a warning.
fn phone(label: &str, raw: &str, warnings: &mut Vec<String>) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let digits = match digits.strip_prefix('1') {
        Some(rest) if digits.len() == 11 => rest.to_string(),
        _ => digits,
    };
    if digits.len() == 10 && let (Some(area), Some(prefix), Some(line)) =
        (digits.get(0..3), digits.get(3..6), digits.get(6..10))
    {
        return format!("({area}) {prefix}-{line}");
    }
    warnings.push(format!(
        "{label} \u{201c}{raw}\u{201d} isn't a 10-digit number; kept as is."
    ));
    raw.to_string()
}

/// Two-letter state code, upper-cased.
fn state(raw: &str, warnings: &mut Vec<String>) -> String {
    let upper = raw.to_ascii_uppercase();
    let is_code = upper.len() == 2 && upper.chars().all(|c| c.is_ascii_uppercase());
    if !upper.is_empty() && !is_code {
        warnings.push(format!(
            "State \u{201c}{raw}\u{201d} isn't a two-letter code; kept as is."
        ));
    }
    upper
}

/// Five-digit ZIP. ZIP+4 keeps the first five digits; a 4-digit ZIP
/// (a leading zero lost by a spreadsheet) gets its zero back.
fn zip(raw: &str, warnings: &mut Vec<String>) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    match digits.len() {
        5 => digits,
        9 => digits.chars().take(5).collect(),
        4 => {
            warnings.push(format!("ZIP \u{201c}{raw}\u{201d} had 4 digits; added a leading 0."));
            format!("0{digits}")
        }
        _ => {
            warnings.push(format!("ZIP \u{201c}{raw}\u{201d} isn't 5 digits; kept as is."));
            raw.to_string()
        }
    }
}

fn email(raw: &str, warnings: &mut Vec<String>) -> String {
    let looks_valid = raw
        .split_once('@')
        .is_some_and(|(user, domain)| !user.is_empty() && domain.contains('.') && !raw.contains(' '));
    if !raw.is_empty() && !looks_valid {
        warnings.push(format!(
            "Email \u{201c}{raw}\u{201d} doesn't look like an email address; kept as is."
        ));
    }
    raw.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn household(entry: &Entry) -> &Family {
        match &entry.record {
            Record::Household(f) => f,
            _ => panic!("expected a household"),
        }
    }

    fn spouse(entry: &Entry) -> &Spouse {
        match &entry.record {
            Record::Spouse(s) => s,
            _ => panic!("expected a spouse"),
        }
    }

    /// The example export, exactly as Alpha 5 wrote it.
    const EXAMPLE: &str = "FAMILY_ID,RT,TITLE,LAST_NAME,FIRST_NAME,MBR,ACTIVE,DOB,BIRTH_MONTH,BIRTH_MONTH_NBR,BIRTH_DAY,ANN_MONTH,ANN_MONTH_NBR,ANN_DAY,HOME_PHONE,CELL,WORK_PHONE,ADDRESS,CITY,STATE,ZIP,EMAIL_ADDRESS,EMAIL_BULLETIN,INACTIVE,\r\n\
0478,000,M/M,Rivera,Grace,T,T,03/01/2000,Mar,3,1,Oct,10,9,,9315550101,,100 Example Road,Springfield,TN,37000,grace@example.com,T,F,\r\n\
0209,000,M/M,Turner,Elijah,T,T, ,Jul,7,7,Aug,8,14,,9315550202,9315550303,200 Sample Ln.,Shelbyville,TN,37100,, ,F,\r\n\
\r\n";

    const HEADER: &str = "FAMILY_ID,RT,TITLE,LAST_NAME,FIRST_NAME,MBR,ACTIVE,DOB,BIRTH_MONTH,BIRTH_MONTH_NBR,BIRTH_DAY,ANN_MONTH,ANN_MONTH_NBR,ANN_DAY,HOME_PHONE,CELL,WORK_PHONE,ADDRESS,CITY,STATE,ZIP,EMAIL_ADDRESS,EMAIL_BULLETIN,INACTIVE,";

    fn parse_rows(rows: &[&str]) -> Parsed {
        let text = std::iter::once(HEADER)
            .chain(rows.iter().copied())
            .collect::<Vec<_>>()
            .join("\n");
        parse(text.as_bytes(), ImportFormat::Members).expect("parses")
    }

    #[test]
    fn imports_the_example_file() {
        let parsed = parse(EXAMPLE.as_bytes(), ImportFormat::Members).expect("parses");
        assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
        assert_eq!(parsed.entries.len(), 2);

        let cameron = parsed.entries.first().expect("first row");
        assert_eq!(cameron.line, 2);
        assert!(cameron.warnings.is_empty(), "{:?}", cameron.warnings);
        let f = household(cameron);
        assert_eq!(f.family_id, "0478");
        assert_eq!(f.mail_route, "000");
        assert_eq!((f.first_name.as_str(), f.last_name.as_str()), ("Grace", "Rivera"));
        assert!(f.is_member && f.is_active);
        assert_eq!(f.date_of_birth, "2000-03-01");
        assert_eq!((f.anniversary_month.as_str(), f.anniversary_day.as_str()), ("Oct", "09"));
        assert_eq!(f.home_phone, "");
        assert_eq!(f.cell_phone, "(931) 555-0101");
        assert_eq!(f.address, "100 Example Road");
        assert_eq!((f.city.as_str(), f.state.as_str(), f.zip.as_str()), ("Springfield", "TN", "37000"));
        assert_eq!(f.email_address, "grace@example.com");
        assert!(f.on_bulletin_email_list);

        let adam = parsed.entries.get(1).expect("second row");
        let f = household(adam);
        assert_eq!(f.family_id, "0209");
        assert_eq!(f.date_of_birth, "");
        assert_eq!((f.anniversary_month.as_str(), f.anniversary_day.as_str()), ("Aug", "14"));
        assert_eq!(f.cell_phone, "(931) 555-0202");
        assert_eq!(f.work_phone, "(931) 555-0303");
        assert_eq!(f.email_address, "");
        assert!(!f.on_bulletin_email_list);
        assert_eq!(
            adam.warnings,
            ["Birthday July 7 has no year, and Eusebius needs a full date of birth; add the year after importing."]
        );
    }

    #[test]
    fn rejects_files_that_are_not_member_exports() {
        let Err(err) = parse(b"ID,NAME\n1,Bob\n", ImportFormat::Members) else {
            panic!("a file without member columns should be rejected");
        };
        assert!(err.contains("FAMILY_ID, LAST_NAME, FIRST_NAME"), "{err}");
    }

    #[test]
    fn columns_can_be_in_any_order_and_any_case() {
        let parsed = parse(b"first_name, Last_Name ,family_id,rt\nAnn,Lee,12,5\n", ImportFormat::Members).expect("parses");
        let f = household(parsed.entries.first().expect("row"));
        assert_eq!((f.family_id.as_str(), f.first_name.as_str(), f.last_name.as_str()), ("0012", "Ann", "Lee"));
        assert_eq!(f.mail_route, "005");
    }

    #[test]
    fn bad_rows_become_problems_and_duplicates_keep_the_first() {
        let parsed = parse_rows(&[
            "0001,000,,Ross,Ann,T,T,,,,,,,,,,,,,,,,,,",
            ",000,,NoId,Bob,T,T,,,,,,,,,,,,,,,,,,",
            "0002,000,,,Carl,T,T,,,,,,,,,,,,,,,,,,",
            "12345,000,,Big,Dan,T,T,,,,,,,,,,,,,,,,,,",
            "0001,000,,Twice,Ann,T,T,,,,,,,,,,,,,,,,,,",
        ]);
        assert_eq!(parsed.entries.len(), 1);
        let lines: Vec<usize> = parsed.problems.iter().map(|p| p.line).collect();
        assert_eq!(lines, [3, 4, 5, 6]);
        assert!(parsed.problems.iter().any(|p| p.message.contains("more than once")));
    }

    #[test]
    fn quotes_are_text_because_alpha_5_never_quotes() {
        let parsed = parse_rows(&[
            "0003,001,,O'Neil Jr.,\"Pat\",F,F,1/5/1961,,,,6,,3,931-555-0100,,,12 Elm St  Apt 2,Pulaski,tn,38478-1234,pat@example.org,T,T,",
        ]);
        let entry = parsed.entries.first().expect("row");
        let f = household(entry);
        assert_eq!(f.first_name, "\"Pat\"");
        assert_eq!(f.last_name, "O'Neil Jr.");
        assert_eq!(f.mail_route, "001");
        // Addresses are kept as written; only work descriptions get commas back.
        assert_eq!(f.address, "12 Elm St  Apt 2");
        assert_eq!(f.date_of_birth, "1961-01-05");
        assert_eq!((f.anniversary_month.as_str(), f.anniversary_day.as_str()), ("Jun", "03"));
        assert_eq!(f.home_phone, "(931) 555-0100");
        assert_eq!((f.state.as_str(), f.zip.as_str()), ("TN", "38478"));
        assert!(!f.is_member && !f.is_active);
        assert!(entry.warnings.is_empty(), "{:?}", entry.warnings);
    }

    #[test]
    fn questionable_values_are_kept_or_dropped_with_a_warning() {
        let parsed = parse_rows(&[
            "0004,,,Kay,Lou,X,T,13/45/1990,,,,Smarch,,40,555-0100,,,,,Tenn,2134,not-an-email,T,T,",
        ]);
        let entry = parsed.entries.first().expect("row");
        let f = household(entry);
        assert_eq!(f.mail_route, "000");
        assert!(!f.is_member);
        assert!(!f.is_active, "Active + Inactive imports as not active");
        assert_eq!(f.date_of_birth, "");
        assert_eq!((f.anniversary_month.as_str(), f.anniversary_day.as_str()), ("", ""));
        assert_eq!(f.home_phone, "555-0100");
        assert_eq!(f.zip, "02134");
        assert_eq!(f.email_address, "not-an-email");

        let w = entry.warnings.join("\n");
        for expected in [
            "No mail route",
            "MBR is \u{201c}X\u{201d}",
            "both Active and Inactive",
            "Date of birth \u{201c}13/45/1990\u{201d}",
            "Anniversary month \u{201c}Smarch\u{201d}",
            "Anniversary day \u{201c}40\u{201d}",
            "Home phone \u{201c}555-0100\u{201d}",
            "State \u{201c}Tenn\u{201d}",
            "added a leading 0",
            "doesn't look like an email",
        ] {
            assert!(w.contains(expected), "missing {expected:?} in:\n{w}");
        }
    }

    #[test]
    fn line_numbers_match_the_file_for_both_line_endings() {
        for ending in ["\n", "\r\n"] {
            let text = ["H,FAMILY_ID,LAST_NAME,FIRST_NAME,RT", "x,1,A,B,1", "", "x,,C,D,1"].join(ending);
            let parsed = parse(text.as_bytes(), ImportFormat::Members).expect("parses");
            assert_eq!(parsed.entries.first().map(|h| h.line), Some(2), "{ending:?}");
            assert_eq!(parsed.problems.first().map(|p| p.line), Some(4), "{ending:?}");
        }
    }

    #[test]
    fn two_digit_years_are_not_guessed() {
        assert_eq!(parse_date("03/01/00"), None);
        assert_eq!(parse_date("2000-03-01"), Some((2000, 3, 1)));
        assert_eq!(parse_date("02/30/2000"), None);
    }

    #[test]
    fn windows_1252_names_are_decoded() {
        let mut bytes = HEADER.as_bytes().to_vec();
        bytes.extend_from_slice(b"\n0005,000,,Mu\xF1oz,Jos\xE9,T,T,,,,,,,,,,,,,,,,,,\n");
        let parsed = parse(&bytes, ImportFormat::Members).expect("parses");
        let f = household(parsed.entries.first().expect("row"));
        assert_eq!((f.first_name.as_str(), f.last_name.as_str()), ("José", "Muñoz"));
    }

    const SPOUSE_HEADER: &str = "FAMILY_ID,LAST_NAME,FIRST_NAME,MBR,ACTIVE,DOB,BIRTH_MONTH,BIRTH_MONTH_NBR,BIRTH_DAY,CELL,WORK_PHONE,EMAIL_ADDRESS,EMAIL_BULLETIN,";

    fn parse_spouses(rows: &[&str]) -> Result<Parsed, String> {
        let text = std::iter::once(SPOUSE_HEADER)
            .chain(rows.iter().copied())
            .collect::<Vec<_>>()
            .join("\r\n");
        parse(text.as_bytes(), ImportFormat::Spouses)
    }

    #[test]
    fn imports_spouses() {
        let parsed = parse_spouses(&[
            "0478,Rivera,Ruth,T,T,05/12/2001,May,5,12,9315550404,,ruth@example.com,T,",
            "209,Turner,Ada,T,F, ,Sep,9,3,,9315550505,,F,",
            "",
        ])
        .expect("parses");
        assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);

        let ruth = parsed.entries.first().expect("first spouse");
        assert_eq!(ruth.line, 2);
        assert!(ruth.warnings.is_empty(), "{:?}", ruth.warnings);
        let s = spouse(ruth);
        assert_eq!(s.family_id, "0478");
        assert_eq!((s.first_name.as_str(), s.last_name.as_str()), ("Ruth", "Rivera"));
        assert!(s.is_member && s.is_active);
        assert_eq!(s.date_of_birth, "2001-05-12");
        assert_eq!(s.cell_phone, "(931) 555-0404");
        assert_eq!(s.email_address, "ruth@example.com");
        assert!(s.on_bulletin_email_list);

        let ada = parsed.entries.get(1).expect("second spouse");
        let s = spouse(ada);
        assert_eq!(s.family_id, "0209");
        assert!(!s.is_active);
        assert_eq!(s.work_phone, "(931) 555-0505");
        assert_eq!(
            ada.warnings,
            ["Birthday September 3 has no year, and Eusebius needs a full date of birth; add the year after importing."]
        );
    }

    #[test]
    fn a_family_has_one_spouse() {
        let parsed = parse_spouses(&[
            "0001,Lane,Amy,T,T,,,,,,,,,",
            "0001,Lane,Bea,T,T,,,,,,,,,",
        ])
        .expect("parses");
        assert_eq!(parsed.entries.len(), 1);
        let problem = parsed.problems.first().expect("duplicate reported");
        assert_eq!(problem.line, 3);
        assert!(problem.message.contains("one spouse"), "{}", problem.message);
    }

    #[test]
    fn the_wrong_format_is_caught_before_anything_is_imported() {
        // A Members file chosen as Spouses would turn every head of
        // household into a spouse.
        let Err(err) = parse(EXAMPLE.as_bytes(), ImportFormat::Spouses) else {
            panic!("a Members file must not be read as Spouses");
        };
        assert!(err.contains("looks like a Members export"), "{err}");
        assert!(err.contains("RT, ADDRESS"), "{err}");

        // And a Spouses file chosen as Members.
        let Err(err) = parse(SPOUSE_HEADER.as_bytes(), ImportFormat::Members) else {
            panic!("a Spouses file must not be read as Members");
        };
        assert!(err.contains("doesn't look like a Members export"), "{err}");
    }

    fn parse_as(format: ImportFormat, lines: &[&str]) -> Result<Parsed, String> {
        parse(lines.join("\r\n").as_bytes(), format)
    }

    #[test]
    fn imports_children_several_per_family() {
        let parsed = parse_as(ImportFormat::Children, &[
            "FAMILY_ID,LAST_NAME,FIRST_NAME,GROUP,MBR,ACTIVE,CELL,DOB,BIRTH_MONTH,BIRTH_MONTH_NBR,BIRTH_DAY,EMAIL_ADDRESS,EMAIL_BULLETIN,MONTH_NUMBER,",
            "0478,Rivera,Anna,K,T,T,,04/02/2015,Apr,4,2,,F,4,",
            "0478,Rivera,Ben,3,F,T,9315550606, ,Nov,,9,ben@example.com,T,,",
            "0478,rivera,ANNA,K,T,T,,04/02/2015,Apr,4,2,,F,4,",
            "",
        ])
        .expect("parses");

        assert_eq!(parsed.entries.len(), 2);
        let Record::Child(anna) = &parsed.entries.first().expect("anna").record else {
            panic!("expected a child");
        };
        assert_eq!((anna.family_id.as_str(), anna.first_name.as_str()), ("0478", "Anna"));
        assert_eq!(anna.date_of_birth, "2015-04-02");
        assert!(anna.is_member && anna.is_active);
        assert_eq!(anna.work_phone, "");

        let ben = parsed.entries.get(1).expect("ben");
        let Record::Child(child) = &ben.record else { panic!("expected a child") };
        assert_eq!(child.cell_phone, "(931) 555-0606");
        assert!(child.on_bulletin_email_list);
        assert_eq!(
            ben.warnings,
            ["Birthday November 9 has no year, and Eusebius needs a full date of birth; add the year after importing."]
        );

        // Same child twice (names compared without case).
        let problem = parsed.problems.first().expect("duplicate");
        assert_eq!(problem.line, 4);
        assert!(problem.message.contains("same child"), "{}", problem.message);
    }

    #[test]
    fn imports_baptisms_several_per_family_and_without_one() {
        let parsed = parse_as(ImportFormat::Baptisms, &[
            "FAMILY_ID,LAST_NAME,FIRST_NAME,DATE_BAPTISED,WITNESS,WHERE_BAPTISED,",
            "0478,Rivera,Grace,06/15/2014,Elijah Turner,Main sanctuary,",
            "0209,Turner,Ada,,,,",
            "0478,Rivera,Sam,07/01/2016,,,",
            ",Visitor,Lee,08/20/2019,,Creek,",
            "ABC,Odd,Id,01/01/2020,,,",
            "0478,rivera,GRACE,06/15/2014,,,",
        ])
        .expect("parses");

        let first = parsed.entries.first().expect("grace");
        let Record::Baptism(b) = &first.record else { panic!("expected a baptism") };
        assert_eq!(b.family_id, "0478");
        assert_eq!(b.date_baptized, "2014-06-15");
        assert_eq!((b.witness.as_str(), b.location.as_str()), ("Elijah Turner", "Main sanctuary"));
        assert!(first.warnings.is_empty());

        let ada = parsed.entries.get(1).expect("ada");
        assert_eq!(ada.warnings, ["No baptism date; left blank."]);

        // A second baptism in family 0478 and one with no family ID are both kept.
        let ids: Vec<&str> = parsed.entries.iter().map(|e| e.record.code()).collect();
        assert_eq!(ids, ["0478", "0209", "0478", "", ""]);

        // An unusable family ID is dropped with a note, not the whole row.
        let odd = parsed.entries.get(4).expect("odd id");
        assert!(odd.warnings.iter().any(|w| w.contains("without a household link")), "{:?}", odd.warnings);

        // The same person and date twice is the same baptism.
        let problem = parsed.problems.first().expect("duplicate");
        assert_eq!(problem.line, 7);
        assert!(problem.message.contains("same baptism"), "{}", problem.message);
    }

    #[test]
    fn imports_deaths_from_separate_date_columns() {
        let parsed = parse_as(ImportFormat::Deaths, &[
            "LAST_NAME,FIRST_NAME,YEAR_OF_DEATH,DAY_OF_DEATH,MON_OF_DEATH,MONTH_NBR,",
            "Lane,Ada,2025,3,Nov,11,",
            "Reed,Bo,2026,15,,1,",
            "Gray,Cy,,,,,",
            "Hill,Di,2026,31,Feb,2,",
            "Lane,Ada,2025,3,Nov,11,",
        ])
        .expect("parses");

        let dates: Vec<String> = parsed
            .entries
            .iter()
            .map(|e| match &e.record {
                Record::Death(d) => d.date_of_death.clone(),
                _ => panic!("expected a death"),
            })
            .collect();
        assert_eq!(dates, ["2025-11-03", "2026-01-15", "", ""]);
        assert_eq!(
            parsed.entries.get(2).map(|e| e.warnings.clone()),
            Some(vec!["No date of death; left blank.".to_string()])
        );
        assert!(parsed.entries.get(3).is_some_and(|e| e.warnings.iter().any(|w| w.contains("couldn't be read"))));
        assert_eq!(parsed.problems.first().map(|p| p.line), Some(6));
    }

    #[test]
    fn imports_the_works_file_with_categories() {
        let parsed = parse(include_bytes!("testdata/alpha5_works.asc"), ImportFormat::Works)
            .expect("parses");
        assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);

        let categories: Vec<(String, String)> = parsed
            .entries
            .iter()
            .filter_map(|e| match &e.record {
                Record::Category { letter, name, .. } => Some((letter.clone(), name.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(categories.len(), 16);
        assert_eq!(categories.first(), Some(&("A".to_string(), "ADULT EDUCATION".to_string())));
        assert!(categories.contains(&("D".to_string(), "CHILDRENS MINISTRY (NURSERY & K-5TH)".to_string())));

        let works: HashMap<String, (String, String)> = parsed
            .entries
            .iter()
            .filter_map(|e| match &e.record {
                Record::Work { code, letter, description } => {
                    Some((code.clone(), (letter.clone(), description.clone())))
                }
                _ => None,
            })
            .collect();
        assert_eq!(works.len(), 72);
        let get = |code: &str| works.get(code).map(|(l, d)| (l.as_str(), d.as_str()));
        // Quotes are kept, double spaces become commas, two-digit numbers work.
        assert_eq!(get("C3"), Some(("C", "\"TINY TOES\" MINISTRY TO NEW MOTHERS")));
        assert_eq!(get("I5"), Some(("I", "TRANSPORT INDIVIDUALS TO DOCTORS, ETC.")));
        assert_eq!(
            get("I10"),
            Some(("I", "WORK WITH ELDERS, DEACONS & MINISTERS TO ENCOURAGE GREATER INVOLVEMENT"))
        );
        assert_eq!(get("J3"), Some(("J", "ASSIST IN MISSION TEAM PREPARATION, PACKING, ETC.")));
        assert_eq!(get("P4"), Some(("P", "READ SCRIPTURE PUBLICLY")));
    }

    #[test]
    fn bad_work_codes_are_problems() {
        let parsed = parse_as(ImportFormat::Works, &[
            "WORK_CODE,DESCRIPTION,",
            "12,NO LETTER,",
            "Q,NO NUMBER,",
            "R1,,",
            "s2,lower case is fine,",
            "S2,DUPLICATE,",
        ])
        .expect("parses");
        let lines: Vec<usize> = parsed.problems.iter().map(|p| p.line).collect();
        assert_eq!(lines, [2, 3, 4, 6]);
        assert_eq!(parsed.entries.first().map(|e| e.record.code().to_string()), Some("S2".to_string()));
    }

    #[test]
    fn every_format_rejects_every_other_format() {
        let headers: Vec<(ImportFormat, String)> = ImportFormat::ALL
            .iter()
            .map(|f| (*f, f.columns().join(",")))
            .collect();
        for (chosen, _) in &headers {
            for (actual, header) in &headers {
                let result = parse(header.as_bytes(), *chosen);
                assert_eq!(result.is_ok(), chosen == actual, "{actual:?} file read as {chosen:?}");
            }
        }
    }
}
