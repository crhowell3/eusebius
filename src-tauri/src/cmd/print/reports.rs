//! One function per report: query the database, then shape the rows into a
//! [`Report`]. Dates are parsed here rather than in SQL so that a badly
//! entered date skips one row instead of failing the whole report.

use std::collections::{BTreeMap, HashMap};

use models::{MONTH_NAMES, PeopleFilter, ReportKind, ReportRequest, month_name};
use sqlx::SqlitePool;

use super::document::{Report, Section, col, col_w};

/// Most blank write-in lines a sign-up sheet can ask for.
const MAX_BLANK_LINES: u32 = 50;

/// Builds the report a request asks for.
///
/// # Errors
///
/// Returns an error if a database query fails.
pub async fn build(pool: &SqlitePool, request: &ReportRequest) -> Result<Report, String> {
    match *request {
        ReportRequest::Birthdays {
            month,
            filter,
            include_children,
        } => birthdays(pool, month, filter, include_children).await,
        ReportRequest::Anniversaries { month, filter } => anniversaries(pool, month, filter).await,
        ReportRequest::WorkSignups {
            category_id,
            work_id,
            include_empty,
            blank_lines,
        } => work_signups(pool, category_id, work_id, include_empty, blank_lines).await,
        ReportRequest::Directory {
            filter,
            include_children,
        } => directory(pool, filter, include_children).await,
        ReportRequest::BulletinEmails { filter } => bulletin_emails(pool, filter).await,
        ReportRequest::Deaths { year } => deaths(pool, year).await,
        ReportRequest::Baptisms { year } => baptisms(pool, year).await,
    }
    .map_err(|e| format!("Could not build report: {e}"))
}

// ─────────────────────────────────────────────────────────────
// Helpers
// ─────────────────────────────────────────────────────────────

/// Parses `YYYY-MM-DD` into (year, month, day), rejecting impossible dates.
fn parse_ymd(raw: &str) -> Option<(i32, u32, u32)> {
    let mut parts = raw.trim().splitn(3, '-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    chrono::NaiveDate::from_ymd_opt(year, month, day)?;
    Some((year, month, day))
}

/// Accepts "Jun", "June", "jun" or "06" and returns 1–12.
fn parse_month(raw: &str) -> Option<u32> {
    let raw = raw.trim();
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

fn parse_day(raw: &str) -> Option<u32> {
    raw.trim()
        .parse::<u32>()
        .ok()
        .filter(|d| (1..=31).contains(d))
}

/// "March 4, 2026"
fn long_date(year: i32, month: u32, day: u32) -> String {
    format!("{} {day}, {year}", month_name(month).unwrap_or_default())
}

fn full_name(first: &str, last: &str) -> String {
    format!("{} {}", first.trim(), last.trim()).trim().to_string()
}

fn sort_key(first: &str, last: &str) -> String {
    format!("{} {}", last.trim(), first.trim()).to_lowercase()
}

/// "John & Mary Smith", or "John Smith & Mary Jones" when last names differ.
fn couple_name(first: &str, last: &str, spouse: Option<(&str, &str)>) -> String {
    match spouse {
        Some((s_first, s_last)) if !s_first.trim().is_empty() => {
            if s_last.trim().is_empty() || s_last.trim().eq_ignore_ascii_case(last.trim()) {
                format!("{} & {} {}", first.trim(), s_first.trim(), last.trim())
            } else {
                format!("{} & {}", full_name(first, last), full_name(s_first, s_last))
            }
        }
        _ => full_name(first, last),
    }
}

fn first_non_empty<'a>(options: &[&'a str]) -> &'a str {
    options
        .iter()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn join_lines(lines: &[String]) -> String {
    lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n")
}

fn people_subtitle(filter: PeopleFilter, include_children: Option<bool>) -> String {
    let mut parts = vec![filter.label().to_string()];
    match include_children {
        Some(true) => parts.push("Including children".to_string()),
        Some(false) => parts.push("Adults only".to_string()),
        None => {}
    }
    parts.join(" · ")
}

/// A row that belongs to a day of a month (birthdays, anniversaries).
struct DayEntry {
    month: u32,
    day: u32,
    sort: String,
    cells: Vec<String>,
}

/// One section for the chosen month, or one per month for the whole year.
fn month_sections(
    mut entries: Vec<DayEntry>,
    month: Option<u32>,
    columns: fn() -> Vec<super::document::Column>,
) -> Vec<Section> {
    entries.sort_by(|a, b| {
        (a.month, a.day)
            .cmp(&(b.month, b.day))
            .then_with(|| a.sort.cmp(&b.sort))
    });

    let months: Vec<u32> = month.map_or_else(|| (1..=12).collect(), |m| vec![m]);
    months
        .into_iter()
        .filter_map(|m| {
            let rows: Vec<Vec<String>> = entries
                .iter()
                .filter(|e| e.month == m)
                .map(|e| e.cells.clone())
                .collect();
            if rows.is_empty() {
                return None;
            }
            let section = Section::new(columns(), rows);
            Some(if month.is_some() {
                section
            } else {
                section.heading(month_name(m).unwrap_or_default())
            })
        })
        .collect()
}

fn month_title(kind: ReportKind, month: Option<u32>) -> String {
    month.and_then(month_name).map_or_else(
        || format!("{} — Full Year", kind.title()),
        |name| format!("{name} {}", kind.title()),
    )
}

/// A dated record: (year, month, day), sort key, cells.
type DatedRow = ((i32, u32, u32), String, Vec<String>);

/// Groups dated rows by year (newest first); undated rows go last.
fn year_sections(
    mut dated: Vec<DatedRow>,
    undated: Vec<Vec<String>>,
    year: Option<i32>,
    columns: fn() -> Vec<super::document::Column>,
) -> Vec<Section> {
    dated.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut sections = Vec::new();
    if let Some(y) = year {
        let rows: Vec<Vec<String>> = dated
            .into_iter()
            .filter(|(d, _, _)| d.0 == y)
            .map(|(_, _, cells)| cells)
            .collect();
        if !rows.is_empty() {
            sections.push(Section::new(columns(), rows));
        }
        return sections;
    }

    let mut by_year: BTreeMap<i32, Vec<Vec<String>>> = BTreeMap::new();
    for (date, _, cells) in dated {
        by_year.entry(date.0).or_default().push(cells);
    }
    for (y, rows) in by_year.into_iter().rev() {
        sections.push(Section::new(columns(), rows).heading(y.to_string()));
    }
    if !undated.is_empty() {
        sections.push(Section::new(columns(), undated).heading("Date not recorded"));
    }
    sections
}

fn year_title(kind: ReportKind, year: Option<i32>) -> String {
    year.map_or_else(
        || format!("{} — All Years", kind.title()),
        |y| format!("{} — {y}", kind.title()),
    )
}

// ─────────────────────────────────────────────────────────────
// Birthdays
// ─────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct PersonRow {
    first_name: String,
    last_name: String,
    date_of_birth: String,
    family_id: String,
    is_member: i64,
    is_active: i64,
    role: String,
}

async fn birthdays(
    pool: &SqlitePool,
    month: Option<u32>,
    filter: PeopleFilter,
    include_children: bool,
) -> Result<Report, sqlx::Error> {
    let people = sqlx::query_as::<_, PersonRow>(
        "SELECT first_name, last_name, COALESCE(date_of_birth, '') AS date_of_birth,
                family_id, is_member, is_active, 'head' AS role
         FROM families
         UNION ALL
         SELECT first_name, last_name, COALESCE(date_of_birth, ''),
                family_id, is_member, is_active, 'spouse'
         FROM spouses
         UNION ALL
         SELECT first_name, last_name, COALESCE(date_of_birth, ''),
                family_id, is_member, is_active, 'child'
         FROM children",
    )
    .fetch_all(pool)
    .await?;

    let entries = people
        .into_iter()
        .filter(|p| include_children || p.role != "child")
        .filter(|p| filter.includes(p.is_member != 0, p.is_active != 0))
        .filter_map(|p| {
            let (_, m, d) = parse_ymd(&p.date_of_birth)?;
            Some(DayEntry {
                month: m,
                day: d,
                sort: sort_key(&p.first_name, &p.last_name),
                cells: vec![
                    d.to_string(),
                    full_name(&p.first_name, &p.last_name),
                    p.family_id,
                ],
            })
        })
        .collect();

    Ok(Report {
        title: month_title(ReportKind::Birthdays, month),
        subtitle: people_subtitle(filter, Some(include_children)),
        sections: month_sections(entries, month, || {
            vec![col_w("Day", "60px"), col("Name"), col_w("Family #", "90px")]
        }),
    })
}

// ─────────────────────────────────────────────────────────────
// Anniversaries
// ─────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct AnniversaryRow {
    first_name: String,
    last_name: String,
    spouse_first: Option<String>,
    spouse_last: Option<String>,
    anniversary_month: String,
    anniversary_day: String,
    family_id: String,
    is_member: i64,
    is_active: i64,
}

async fn anniversaries(
    pool: &SqlitePool,
    month: Option<u32>,
    filter: PeopleFilter,
) -> Result<Report, sqlx::Error> {
    let families = sqlx::query_as::<_, AnniversaryRow>(
        "SELECT f.first_name, f.last_name,
                s.first_name AS spouse_first, s.last_name AS spouse_last,
                f.anniversary_month, f.anniversary_day,
                f.family_id, f.is_member, f.is_active
         FROM families f
         LEFT JOIN spouses s ON s.family_id = f.family_id",
    )
    .fetch_all(pool)
    .await?;

    let entries = families
        .into_iter()
        .filter(|f| filter.includes(f.is_member != 0, f.is_active != 0))
        .filter_map(|f| {
            let m = parse_month(&f.anniversary_month)?;
            let d = parse_day(&f.anniversary_day)?;
            let spouse = f.spouse_first.as_deref().map(|first| {
                (first, f.spouse_last.as_deref().unwrap_or_default())
            });
            Some(DayEntry {
                month: m,
                day: d,
                sort: sort_key(&f.first_name, &f.last_name),
                cells: vec![
                    d.to_string(),
                    couple_name(&f.first_name, &f.last_name, spouse),
                    f.family_id,
                ],
            })
        })
        .collect();

    Ok(Report {
        title: month_title(ReportKind::Anniversaries, month),
        subtitle: people_subtitle(filter, None),
        sections: month_sections(entries, month, || {
            vec![col_w("Day", "60px"), col("Couple"), col_w("Family #", "90px")]
        }),
    })
}

// ─────────────────────────────────────────────────────────────
// Work sign-ups
// ─────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct WorkRow {
    id: i64,
    description: String,
    category_name: String,
}

#[derive(sqlx::FromRow)]
struct SignupRow {
    work_id: i64,
    first_name: String,
    last_name: String,
    role: String,
    home_phone: String,
    family_cell: String,
    family_email: String,
    spouse_cell: String,
    spouse_email: String,
    child_cell: String,
    child_email: String,
}

impl SignupRow {
    /// The person's own cell phone, falling back to the household phone.
    fn phone(&self) -> &str {
        let own = match self.role.as_str() {
            "spouse" => self.spouse_cell.as_str(),
            "child" => self.child_cell.as_str(),
            _ => self.family_cell.as_str(),
        };
        first_non_empty(&[own, &self.home_phone, &self.family_cell])
    }

    /// The person's own email, falling back to the household email.
    fn email(&self) -> &str {
        let own = match self.role.as_str() {
            "spouse" => self.spouse_email.as_str(),
            "child" => self.child_email.as_str(),
            _ => self.family_email.as_str(),
        };
        first_non_empty(&[own, &self.family_email])
    }
}

async fn work_signups(
    pool: &SqlitePool,
    category_id: Option<i64>,
    work_id: Option<i64>,
    include_empty: bool,
    blank_lines: u32,
) -> Result<Report, sqlx::Error> {
    let works = sqlx::query_as::<_, WorkRow>(
        "SELECT w.id, w.description, c.name AS category_name
         FROM works w
         JOIN categories c ON c.id = w.category_id
         WHERE (? IS NULL OR w.id = ?)
           AND (? IS NULL OR w.category_id = ?)
         ORDER BY c.name COLLATE NOCASE, w.description COLLATE NOCASE",
    )
    .bind(work_id)
    .bind(work_id)
    .bind(category_id)
    .bind(category_id)
    .fetch_all(pool)
    .await?;

    let signups = sqlx::query_as::<_, SignupRow>(
        "SELECT mw.work_id, p.first_name, p.last_name, p.role,
                COALESCE(f.home_phone, '')     AS home_phone,
                COALESCE(f.cell_phone, '')     AS family_cell,
                COALESCE(f.email_address, '')  AS family_email,
                COALESCE(s.cell_phone, '')     AS spouse_cell,
                COALESCE(s.email_address, '')  AS spouse_email,
                COALESCE(ch.cell_phone, '')    AS child_cell,
                COALESCE(ch.email_address, '') AS child_email
         FROM member_works mw
         JOIN persons p ON p.id = mw.person_id
         JOIN works w ON w.id = mw.work_id
         LEFT JOIN families f ON f.family_id = p.family_id
         LEFT JOIN spouses s ON s.family_id = p.family_id AND p.role = 'spouse'
         LEFT JOIN children ch ON ch.person_id = p.id
         WHERE (? IS NULL OR w.id = ?)
           AND (? IS NULL OR w.category_id = ?)
         ORDER BY p.last_name COLLATE NOCASE, p.first_name COLLATE NOCASE",
    )
    .bind(work_id)
    .bind(work_id)
    .bind(category_id)
    .bind(category_id)
    .fetch_all(pool)
    .await?;

    let mut by_work: HashMap<i64, Vec<Vec<String>>> = HashMap::new();
    for s in &signups {
        by_work.entry(s.work_id).or_default().push(vec![
            full_name(&s.first_name, &s.last_name),
            s.phone().to_string(),
            s.email().to_string(),
        ]);
    }

    let blank_rows = blank_lines.min(MAX_BLANK_LINES);
    let sections = works
        .into_iter()
        .filter_map(|w| {
            let rows = by_work.remove(&w.id).unwrap_or_default();
            if rows.is_empty() && !include_empty {
                return None;
            }
            let mut section = Section::new(
                vec![col("Name"), col_w("Phone", "140px"), col("Email")],
                rows,
            )
            .heading(w.description);
            section.note = Some(w.category_name);
            section.blank_rows = blank_rows;
            section.empty_text = "No one has signed up yet.";
            Some(section)
        })
        .collect();

    let mut subtitle = vec![if work_id.is_some() {
        "One work item".to_string()
    } else if category_id.is_some() {
        "One category".to_string()
    } else {
        "All work items".to_string()
    }];
    if blank_rows > 0 {
        subtitle.push(format!("{blank_rows} blank lines each"));
    }

    Ok(Report {
        title: ReportKind::WorkSignups.title().to_string(),
        subtitle: subtitle.join(" · "),
        sections,
    })
}

// ─────────────────────────────────────────────────────────────
// Directory
// ─────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct DirectoryRow {
    family_id: String,
    first_name: String,
    last_name: String,
    spouse_first: Option<String>,
    spouse_last: Option<String>,
    spouse_cell: Option<String>,
    spouse_email: Option<String>,
    address: String,
    city: String,
    state: String,
    zip: String,
    home_phone: String,
    cell_phone: String,
    email_address: String,
    is_member: i64,
    is_active: i64,
}

impl DirectoryRow {
    fn household(&self, children: &[String]) -> String {
        let spouse = self
            .spouse_first
            .as_deref()
            .map(|first| (first, self.spouse_last.as_deref().unwrap_or_default()));
        let mut lines = vec![couple_name(&self.first_name, &self.last_name, spouse)];
        if !children.is_empty() {
            lines.push(format!("Children: {}", children.join(", ")));
        }
        join_lines(&lines)
    }

    fn address(&self) -> String {
        let city_line = format!(
            "{}{} {}",
            self.city.trim(),
            if self.city.trim().is_empty() || self.state.trim().is_empty() {
                ""
            } else {
                ","
            },
            format!("{} {}", self.state.trim(), self.zip.trim()).trim()
        );
        join_lines(&[self.address.trim().to_string(), city_line.trim().to_string()])
    }

    fn phones(&self) -> String {
        let spouse_cell = self.spouse_cell.as_deref().unwrap_or_default().trim();
        let spouse_label = self.spouse_first.as_deref().unwrap_or("Spouse").trim();
        join_lines(&[
            labelled("Home", &self.home_phone),
            labelled("Cell", &self.cell_phone),
            labelled(spouse_label, spouse_cell),
        ])
    }

    fn emails(&self) -> String {
        let own = self.email_address.trim();
        let spouse = self.spouse_email.as_deref().unwrap_or_default().trim();
        if spouse.is_empty() || spouse.eq_ignore_ascii_case(own) {
            own.to_string()
        } else {
            join_lines(&[own.to_string(), spouse.to_string()])
        }
    }
}

fn labelled(label: &str, value: &str) -> String {
    if value.trim().is_empty() {
        String::new()
    } else {
        format!("{label}: {}", value.trim())
    }
}

#[derive(sqlx::FromRow)]
struct ChildNameRow {
    family_id: String,
    first_name: String,
}

async fn directory(
    pool: &SqlitePool,
    filter: PeopleFilter,
    include_children: bool,
) -> Result<Report, sqlx::Error> {
    let families = sqlx::query_as::<_, DirectoryRow>(
        "SELECT f.family_id, f.first_name, f.last_name,
                s.first_name AS spouse_first, s.last_name AS spouse_last,
                s.cell_phone AS spouse_cell, s.email_address AS spouse_email,
                f.address, f.city, f.state, f.zip,
                f.home_phone, f.cell_phone, f.email_address,
                f.is_member, f.is_active
         FROM families f
         LEFT JOIN spouses s ON s.family_id = f.family_id
         ORDER BY f.last_name COLLATE NOCASE, f.first_name COLLATE NOCASE",
    )
    .fetch_all(pool)
    .await?;

    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    if include_children {
        let rows = sqlx::query_as::<_, ChildNameRow>(
            "SELECT family_id, first_name FROM children
             ORDER BY COALESCE(date_of_birth, ''), first_name COLLATE NOCASE",
        )
        .fetch_all(pool)
        .await?;
        for row in rows {
            children
                .entry(row.family_id)
                .or_default()
                .push(row.first_name.trim().to_string());
        }
    }

    let rows: Vec<Vec<String>> = families
        .iter()
        .filter(|f| filter.includes(f.is_member != 0, f.is_active != 0))
        .map(|f| {
            let kids = children.get(&f.family_id).map_or(&[][..], Vec::as_slice);
            vec![
                f.household(kids),
                f.address(),
                f.phones(),
                f.emails(),
                f.family_id.clone(),
            ]
        })
        .collect();

    let sections = if rows.is_empty() {
        vec![]
    } else {
        vec![Section::new(
            vec![
                col_w("Household", "24%"),
                col_w("Address", "22%"),
                col_w("Phone", "18%"),
                col("Email"),
                col_w("Family #", "64px"),
            ],
            rows,
        )]
    };

    Ok(Report {
        title: ReportKind::Directory.title().to_string(),
        subtitle: people_subtitle(filter, Some(include_children)),
        sections,
    })
}

// ─────────────────────────────────────────────────────────────
// Bulletin email list
// ─────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct EmailRow {
    first_name: String,
    last_name: String,
    email: String,
    is_member: i64,
    is_active: i64,
}

async fn bulletin_emails(pool: &SqlitePool, filter: PeopleFilter) -> Result<Report, sqlx::Error> {
    let people = sqlx::query_as::<_, EmailRow>(
        "SELECT first_name, last_name, email_address AS email, is_member, is_active
         FROM families WHERE on_bulletin_email_list != 0
         UNION ALL
         SELECT first_name, last_name, COALESCE(email_address, ''), is_member, is_active
         FROM spouses WHERE on_bulletin_email_list != 0
         UNION ALL
         SELECT first_name, last_name, COALESCE(email_address, ''), is_member, is_active
         FROM children WHERE on_bulletin_email_list != 0",
    )
    .fetch_all(pool)
    .await?;

    let mut rows: Vec<(String, Vec<String>)> = people
        .into_iter()
        .filter(|p| filter.includes(p.is_member != 0, p.is_active != 0))
        .filter(|p| !p.email.trim().is_empty())
        .map(|p| {
            (
                sort_key(&p.first_name, &p.last_name),
                vec![full_name(&p.first_name, &p.last_name), p.email.trim().to_string()],
            )
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let rows: Vec<Vec<String>> = rows.into_iter().map(|(_, cells)| cells).collect();

    let sections = if rows.is_empty() {
        vec![]
    } else {
        vec![Section::new(vec![col_w("Name", "40%"), col("Email")], rows)]
    };

    Ok(Report {
        title: ReportKind::BulletinEmails.title().to_string(),
        subtitle: people_subtitle(filter, None),
        sections,
    })
}

// ─────────────────────────────────────────────────────────────
// Deaths & baptisms
// ─────────────────────────────────────────────────────────────

#[derive(sqlx::FromRow)]
struct DeathRow {
    first_name: String,
    last_name: String,
    date_of_death: String,
}

async fn deaths(pool: &SqlitePool, year: Option<i32>) -> Result<Report, sqlx::Error> {
    let records = sqlx::query_as::<_, DeathRow>(
        "SELECT first_name, last_name, date_of_death FROM deaths",
    )
    .fetch_all(pool)
    .await?;

    let mut dated = Vec::new();
    let mut undated = Vec::new();
    for r in records {
        let name = full_name(&r.first_name, &r.last_name);
        match parse_ymd(&r.date_of_death) {
            Some(date @ (y, m, d)) => dated.push((
                date,
                sort_key(&r.first_name, &r.last_name),
                vec![long_date(y, m, d), name],
            )),
            None => undated.push(vec![r.date_of_death.trim().to_string(), name]),
        }
    }

    Ok(Report {
        title: year_title(ReportKind::Deaths, year),
        subtitle: "In memoriam".to_string(),
        sections: year_sections(dated, undated, year, || {
            vec![col_w("Date of death", "180px"), col("Name")]
        }),
    })
}

#[derive(sqlx::FromRow)]
struct BaptismRow {
    first_name: String,
    last_name: String,
    date_baptized: String,
    location: String,
    witness: String,
}

async fn baptisms(pool: &SqlitePool, year: Option<i32>) -> Result<Report, sqlx::Error> {
    let records = sqlx::query_as::<_, BaptismRow>(
        "SELECT first_name, last_name, date_baptized, location, witness FROM baptisms",
    )
    .fetch_all(pool)
    .await?;

    let mut dated = Vec::new();
    let mut undated = Vec::new();
    for r in records {
        let cells = |date: String| {
            vec![
                date,
                full_name(&r.first_name, &r.last_name),
                r.location.trim().to_string(),
                r.witness.trim().to_string(),
            ]
        };
        match parse_ymd(&r.date_baptized) {
            Some(date @ (y, m, d)) => dated.push((
                date,
                sort_key(&r.first_name, &r.last_name),
                cells(long_date(y, m, d)),
            )),
            None => undated.push(cells(r.date_baptized.trim().to_string())),
        }
    }

    Ok(Report {
        title: year_title(ReportKind::Baptisms, year),
        subtitle: "Baptism register".to_string(),
        sections: year_sections(dated, undated, year, || {
            vec![
                col_w("Date", "150px"),
                col("Name"),
                col("Location"),
                col("Witness"),
            ]
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iso_dates_and_rejects_bad_ones() {
        assert_eq!(parse_ymd("1980-03-04"), Some((1980, 3, 4)));
        assert_eq!(parse_ymd(" 2000-02-29 "), Some((2000, 2, 29)));
        assert_eq!(parse_ymd("2001-02-29"), None);
        assert_eq!(parse_ymd("03/04/1980"), None);
        assert_eq!(parse_ymd(""), None);
    }

    #[test]
    fn parses_anniversary_months_in_any_stored_form() {
        assert_eq!(parse_month("Jun"), Some(6));
        assert_eq!(parse_month("june"), Some(6));
        assert_eq!(parse_month("06"), Some(6));
        assert_eq!(parse_month("Ju"), None);
        assert_eq!(parse_month("13"), None);
        assert_eq!(parse_month(""), None);
    }

    #[test]
    fn names_couples() {
        assert_eq!(couple_name("John", "Smith", None), "John Smith");
        assert_eq!(
            couple_name("John", "Smith", Some(("Mary", "Smith"))),
            "John & Mary Smith"
        );
        assert_eq!(
            couple_name("John", "Smith", Some(("Mary", ""))),
            "John & Mary Smith"
        );
        assert_eq!(
            couple_name("John", "Smith", Some(("Mary", "Jones"))),
            "John Smith & Mary Jones"
        );
        assert_eq!(couple_name("John", "Smith", Some(("", ""))), "John Smith");
    }

    #[test]
    fn whole_year_groups_by_month_and_skips_empty_months() {
        let entry = |month, day, name: &str| DayEntry {
            month,
            day,
            sort: name.to_lowercase(),
            cells: vec![day.to_string(), name.to_string()],
        };
        let entries = vec![
            entry(3, 9, "Bea"),
            entry(1, 20, "Al"),
            entry(3, 2, "Cy"),
        ];
        let sections = month_sections(entries, None, || vec![col("Day"), col("Name")]);
        let headings: Vec<_> = sections.iter().filter_map(|s| s.heading.clone()).collect();
        assert_eq!(headings, ["January", "March"]);
        let march: Vec<_> = sections
            .get(1)
            .map(|s| s.rows.iter().filter_map(|r| r.get(1).cloned()).collect())
            .unwrap_or_default();
        assert_eq!(march, ["Cy", "Bea"]);
    }
}

/// Runs every report against a real database built from the migrations,
/// so SQL mistakes show up in `cargo test` rather than in front of a user.
#[cfg(test)]
mod query_tests {
    use super::*;
    use crate::cmd::print::document::render;

    const SEED: &str = "
        INSERT INTO categories (id, tag, name) VALUES (2, 'MUS', 'Music');
        INSERT INTO works (id, description, category_id) VALUES
            (1, 'Choir', 2), (2, 'Ushers', 1), (3, 'Organ', 2);

        INSERT INTO families (family_id, mail_route, first_name, last_name, is_member, is_active,
            date_of_birth, anniversary_month, anniversary_day, home_phone, cell_phone, work_phone,
            address, city, state, zip, email_address, on_bulletin_email_list) VALUES
            ('F01', '', 'John', 'Smith', 1, 1, '1970-03-14', 'Jun', '12', '555-0100', '555-0101', '',
             '1 Main St', 'Springfield', 'IL', '62701', 'smiths@example.com', 1),
            ('F02', '', 'Ruth', 'Ortiz', 1, 0, '1955-03-02', 'Mar', '05', '555-0200', '', '',
             '2 Oak Ave', 'Springfield', 'IL', '62702', '', 0),
            ('F03', '', 'Ned', 'Visitor', 0, 0, 'not a date', '', '', '', '', '',
             '', '', '', '', 'ned@example.com', 1);

        INSERT INTO spouses (family_id, first_name, last_name, is_member, is_active, date_of_birth,
            cell_phone, email_address, on_bulletin_email_list) VALUES
            ('F01', 'Mary', 'Smith', 1, 1, '1972-03-20', '555-0102', 'mary@example.com', 1);

        INSERT INTO persons (id, family_id, role, first_name, last_name) VALUES
            (1, 'F01', 'head', 'John', 'Smith'),
            (2, 'F01', 'spouse', 'Mary', 'Smith'),
            (3, 'F01', 'child', 'Anna', 'Smith'),
            (4, 'F02', 'head', 'Ruth', 'Ortiz');

        INSERT INTO children (family_id, person_id, first_name, last_name, is_member, is_active,
            date_of_birth, cell_phone, email_address, on_bulletin_email_list) VALUES
            ('F01', 3, 'Anna', 'Smith', 1, 1, '2010-03-01', NULL, NULL, 0);

        INSERT INTO member_works (person_id, work_id) VALUES (1, 1), (2, 1), (3, 2), (4, 1);

        INSERT INTO deaths (first_name, last_name, date_of_death) VALUES
            ('Ada', 'Lane', '2025-11-03'), ('Bo', 'Reed', '2026-01-15');
        INSERT INTO baptisms (family_id, last_name, first_name, date_baptized, witness, location) VALUES
            ('F01', 'Smith', 'Anna', '2010-05-02', 'Ruth Ortiz', 'Main sanctuary');
    ";

    fn with_db(check: impl AsyncFnOnce(SqlitePool)) {
        tauri::async_runtime::block_on(async {
            // One connection, so every query sees the same in-memory database.
            let pool = sqlx::sqlite::SqlitePoolOptions::new()
                .max_connections(1)
                .connect("sqlite::memory:")
                .await
                .expect("open in-memory database");
            sqlx::migrate!("./migrations")
                .run(&pool)
                .await
                .expect("run migrations");
            sqlx::raw_sql(SEED).execute(&pool).await.expect("seed data");
            check(pool).await;
        });
    }

    fn names(report: &Report, column: usize) -> Vec<String> {
        report
            .sections
            .iter()
            .flat_map(|s| s.rows.iter().filter_map(|r| r.get(column).cloned()))
            .collect()
    }

    async fn run(pool: &SqlitePool, request: ReportRequest) -> Report {
        build(pool, &request).await.expect("report builds")
    }

    #[test]
    fn birthdays_filter_and_sort() {
        with_db(async |pool| {
            let all = run(&pool, ReportRequest::Birthdays {
                month: Some(3),
                filter: PeopleFilter::Everyone,
                include_children: true,
            })
            .await;
            assert_eq!(all.title, "March Birthdays");
            assert_eq!(
                names(&all, 1),
                ["Anna Smith", "Ruth Ortiz", "John Smith", "Mary Smith"]
            );

            let active_adults = run(&pool, ReportRequest::Birthdays {
                month: Some(3),
                filter: PeopleFilter::ActiveMembers,
                include_children: false,
            })
            .await;
            assert_eq!(names(&active_adults, 1), ["John Smith", "Mary Smith"]);

            let none = run(&pool, ReportRequest::Birthdays {
                month: Some(8),
                filter: PeopleFilter::Everyone,
                include_children: true,
            })
            .await;
            assert!(none.sections.is_empty());
        });
    }

    #[test]
    fn anniversaries_name_couples() {
        with_db(async |pool| {
            let year = run(&pool, ReportRequest::Anniversaries {
                month: None,
                filter: PeopleFilter::Everyone,
            })
            .await;
            let headings: Vec<_> = year.sections.iter().filter_map(|s| s.heading.clone()).collect();
            assert_eq!(headings, ["March", "June"]);
            assert_eq!(names(&year, 1), ["Ruth Ortiz", "John & Mary Smith"]);
        });
    }

    #[test]
    fn work_signups_group_by_work_with_contacts() {
        with_db(async |pool| {
            let all = run(&pool, ReportRequest::WorkSignups {
                category_id: None,
                work_id: None,
                include_empty: true,
                blank_lines: 3,
            })
            .await;
            let headings: Vec<_> = all.sections.iter().filter_map(|s| s.heading.clone()).collect();
            // Ordered by category name, then work.
            assert_eq!(headings, ["Ushers", "Choir", "Organ"]);

            let choir = all.sections.get(1).expect("choir section");
            assert_eq!(choir.note.as_deref(), Some("Music"));
            assert_eq!(choir.blank_rows, 3);
            assert_eq!(
                choir.rows,
                [
                    ["Ruth Ortiz", "555-0200", ""],
                    ["John Smith", "555-0101", "smiths@example.com"],
                    ["Mary Smith", "555-0102", "mary@example.com"],
                ]
            );
            // A child without their own phone falls back to the household phone.
            assert_eq!(
                all.sections.first().map(|s| s.rows.clone()),
                Some(vec![vec![
                    "Anna Smith".to_string(),
                    "555-0100".to_string(),
                    "smiths@example.com".to_string()
                ]])
            );

            let music_only = run(&pool, ReportRequest::WorkSignups {
                category_id: Some(2),
                work_id: None,
                include_empty: false,
                blank_lines: 0,
            })
            .await;
            let headings: Vec<_> =
                music_only.sections.iter().filter_map(|s| s.heading.clone()).collect();
            assert_eq!(headings, ["Choir"]);
        });
    }

    #[test]
    fn directory_and_bulletin_list() {
        with_db(async |pool| {
            let dir = run(&pool, ReportRequest::Directory {
                filter: PeopleFilter::Members,
                include_children: true,
            })
            .await;
            assert_eq!(
                names(&dir, 0),
                ["Ruth Ortiz", "John & Mary Smith\nChildren: Anna"]
            );
            assert_eq!(
                names(&dir, 1),
                ["2 Oak Ave\nSpringfield, IL 62702", "1 Main St\nSpringfield, IL 62701"]
            );

            let emails = run(&pool, ReportRequest::BulletinEmails {
                filter: PeopleFilter::Everyone,
            })
            .await;
            assert_eq!(names(&emails, 0), ["John Smith", "Mary Smith", "Ned Visitor"]);
        });
    }

    #[test]
    fn deaths_and_baptisms_by_year() {
        with_db(async |pool| {
            let all_years = run(&pool, ReportRequest::Deaths { year: None }).await;
            let headings: Vec<_> =
                all_years.sections.iter().filter_map(|s| s.heading.clone()).collect();
            assert_eq!(headings, ["2026", "2025"]);

            let one = run(&pool, ReportRequest::Deaths { year: Some(2025) }).await;
            assert_eq!(names(&one, 0), ["November 3, 2025"]);

            let baptisms = run(&pool, ReportRequest::Baptisms { year: Some(2010) }).await;
            assert_eq!(names(&baptisms, 2), ["Main sanctuary"]);
        });
    }

    #[test]
    fn every_report_renders() {
        with_db(async |pool| {
            for kind in ReportKind::ALL {
                let report = run(&pool, kind.default_request(3, 2026)).await;
                let html = render(&report, "March 1, 2026");
                assert!(html.starts_with("<!DOCTYPE html>"), "{kind:?}");
            }
        });
    }
}
