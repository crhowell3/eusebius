//! Importing data from Alpha 5 exports (`.asc`). The user chooses which
//! Alpha 5 table the file came from ([`ImportFormat`]); that decides how
//! rows are read and which Eusebius table they go into.
//!
//! The flow is pick, preview, import. Preview reads the file and reports
//! what would happen without writing anything. Import reads the file again,
//! takes a backup, then adds every new record in one transaction, so a
//! failure part-way leaves the database as it was. Records already in
//! Eusebius are skipped, never overwritten, so running the same import
//! twice is harmless.

#![allow(clippy::needless_pass_by_value)]

mod alpha5;

use std::collections::{HashMap, HashSet};

use sqlx::SqlitePool;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

use models::{
    Family, ImportFormat, ImportPreview, ImportProblem, ImportRow, ImportStatus, ImportSummary,
    Spouse,
};

use super::DbState;
use alpha5::{Entry, Record};

/// Larger than any real Alpha 5 export; guards against picking the wrong
/// file (a database or a video) and reading it all into memory.
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

/// Opens a file picker for an Alpha 5 export. `None` if the user cancels.
#[tauri::command]
pub async fn pick_import_file(app: tauri::AppHandle) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .set_title("Choose an Alpha 5 export")
        .add_filter("Alpha 5 export", &["asc", "csv", "txt"])
        .add_filter("All files", &["*"])
        .pick_file(move |file| {
            let _ = tx.send(file.and_then(|f| f.into_path().ok()));
        });
    rx.recv()
        .ok()
        .flatten()
        .map(|p| p.to_string_lossy().into_owned())
}

/// Reads the file as `format` and reports what an import would do.
/// Writes nothing.
///
/// # Errors
///
/// Returns an error if the file can't be read or isn't that kind of export.
#[tauri::command]
pub async fn preview_alpha5_import(
    app: tauri::AppHandle,
    path: String,
    format: ImportFormat,
) -> Result<ImportPreview, String> {
    let pool = pool(&app)?;
    let parsed = read_file(&path, format)?;
    let existing = Existing::load(&pool).await.map_err(|e| e.to_string())?;
    Ok(preview(&path, format, parsed, &existing))
}

/// Backs up the database, then adds every record from the file that isn't
/// already in Eusebius.
///
/// # Errors
///
/// Returns an error if the file can't be read, the backup fails, or the
/// database rejects the import (in which case nothing is imported).
#[tauri::command]
pub async fn run_alpha5_import(
    app: tauri::AppHandle,
    path: String,
    format: ImportFormat,
) -> Result<ImportSummary, String> {
    let pool = pool(&app)?;
    let parsed = read_file(&path, format)?;

    let max_backups = super::settings::load_settings(app.clone()).map_or(10, |s| s.max_backups);
    let backup_file = super::backup::create_backup(app.clone(), max_backups)
        .await
        .map_err(|e| format!("Import cancelled: the backup beforehand failed ({e})."))?;

    let counts = insert_entries(&pool, &parsed.entries)
        .await
        .map_err(|e| format!("Import failed and nothing was changed: {e}"))?;

    Ok(ImportSummary {
        format,
        imported: counts.imported,
        skipped_existing: counts.existing,
        skipped_no_household: counts.no_household,
        skipped_problems: parsed.problems.len(),
        backup_file,
    })
}

fn pool(app: &tauri::AppHandle) -> Result<SqlitePool, String> {
    Ok(app
        .try_state::<DbState>()
        .ok_or("database is not initialized")?
        .0
        .clone())
}

fn read_file(path: &str, format: ImportFormat) -> Result<alpha5::Parsed, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("Couldn't open the file: {e}"))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err("That file is too large to be an Alpha 5 export.".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    alpha5::parse(&bytes, format)
}

/// What's already in Eusebius, to tell new records from existing ones.
struct Existing {
    /// Family ID to head-of-household name.
    households: HashMap<String, String>,
    /// Family IDs that already have a spouse.
    spouses: HashSet<String>,
}

impl Existing {
    async fn load(pool: &SqlitePool) -> Result<Self, sqlx::Error> {
        let households: Vec<(String, String, String)> =
            sqlx::query_as("SELECT family_id, first_name, last_name FROM families")
                .fetch_all(pool)
                .await?;
        let spouses: Vec<String> = sqlx::query_scalar("SELECT family_id FROM spouses")
            .fetch_all(pool)
            .await?;
        Ok(Self {
            households: households
                .into_iter()
                .map(|(id, first, last)| (id, format!("{first} {last}")))
                .collect(),
            spouses: spouses.into_iter().collect(),
        })
    }

    fn status(&self, record: &Record) -> ImportStatus {
        let id = record.family_id();
        match record {
            Record::Household(_) if self.households.contains_key(id) => ImportStatus::AlreadyExists,
            Record::Spouse(_) if !self.households.contains_key(id) => ImportStatus::NoHousehold,
            Record::Spouse(_) if self.spouses.contains(id) => ImportStatus::AlreadyExists,
            Record::Household(_) | Record::Spouse(_) => ImportStatus::New,
        }
    }

    /// City for a household; the household's name for a spouse.
    fn detail(&self, record: &Record) -> String {
        match record {
            Record::Household(f) => f.city.clone(),
            Record::Spouse(s) => self
                .households
                .get(&s.family_id)
                .cloned()
                .unwrap_or_default(),
        }
    }
}

fn preview(
    path: &str,
    format: ImportFormat,
    parsed: alpha5::Parsed,
    existing: &Existing,
) -> ImportPreview {
    // Split on both separators so Windows paths work on every platform.
    let file_name = path
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
        .to_string();

    let rows = parsed
        .entries
        .into_iter()
        .map(|e| ImportRow {
            line: e.line,
            family_id: e.record.family_id().to_string(),
            name: e.record.name(),
            detail: existing.detail(&e.record),
            status: existing.status(&e.record),
            warnings: e.warnings,
        })
        .collect();

    let problems = parsed
        .problems
        .into_iter()
        .map(|p| ImportProblem {
            line: p.line,
            message: p.message,
        })
        .collect();

    ImportPreview {
        format,
        file_name,
        rows,
        problems,
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Counts {
    imported: usize,
    existing: usize,
    no_household: usize,
}

enum Outcome {
    Inserted,
    Exists,
    NoHousehold,
}

/// Inserts every entry in one transaction.
async fn insert_entries(pool: &SqlitePool, entries: &[Entry]) -> Result<Counts, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let mut counts = Counts::default();

    for entry in entries {
        let outcome = match &entry.record {
            Record::Household(family) => insert_family(&mut tx, family).await?,
            Record::Spouse(spouse) => insert_spouse(&mut tx, spouse).await?,
        };
        let counter = match outcome {
            Outcome::Inserted => &mut counts.imported,
            Outcome::Exists => &mut counts.existing,
            Outcome::NoHousehold => &mut counts.no_household,
        };
        *counter = counter.saturating_add(1);
    }

    tx.commit().await?;
    Ok(counts)
}

/// Same columns and `persons` row as adding a family in the app, but keeps
/// the family ID from the file.
async fn insert_family(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    family: &Family,
) -> Result<Outcome, sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO families (family_id, mail_route, last_name, first_name, is_member, is_active,
            date_of_birth, anniversary_month, anniversary_day, home_phone, cell_phone, work_phone,
            address, city, state, zip, email_address, on_bulletin_email_list)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(family_id) DO NOTHING",
    )
    .bind(&family.family_id)
    .bind(&family.mail_route)
    .bind(&family.last_name)
    .bind(&family.first_name)
    .bind(family.is_member)
    .bind(family.is_active)
    .bind(&family.date_of_birth)
    .bind(&family.anniversary_month)
    .bind(&family.anniversary_day)
    .bind(&family.home_phone)
    .bind(&family.cell_phone)
    .bind(&family.work_phone)
    .bind(&family.address)
    .bind(&family.city)
    .bind(&family.state)
    .bind(&family.zip)
    .bind(&family.email_address)
    .bind(family.on_bulletin_email_list)
    .execute(&mut **tx)
    .await?
    .rows_affected()
        == 1;

    if !inserted {
        return Ok(Outcome::Exists);
    }
    sqlx::query(
        "INSERT INTO persons (family_id, role, first_name, last_name)
         VALUES (?, 'head', ?, ?)",
    )
    .bind(&family.family_id)
    .bind(&family.first_name)
    .bind(&family.last_name)
    .execute(&mut **tx)
    .await?;
    Ok(Outcome::Inserted)
}

/// Same columns and `persons` row as saving a spouse in the app. The
/// household must already exist, and an existing spouse is left alone.
async fn insert_spouse(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    spouse: &Spouse,
) -> Result<Outcome, sqlx::Error> {
    let has_household: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM families WHERE family_id = ?)")
            .bind(&spouse.family_id)
            .fetch_one(&mut **tx)
            .await?;
    if !has_household {
        return Ok(Outcome::NoHousehold);
    }

    let inserted = sqlx::query(
        "INSERT INTO spouses
            (family_id, first_name, last_name, date_of_birth,
             is_member, is_active, cell_phone, work_phone,
             email_address, on_bulletin_email_list)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(family_id) DO NOTHING",
    )
    .bind(&spouse.family_id)
    .bind(&spouse.first_name)
    .bind(&spouse.last_name)
    .bind(&spouse.date_of_birth)
    .bind(spouse.is_member)
    .bind(spouse.is_active)
    .bind(&spouse.cell_phone)
    .bind(&spouse.work_phone)
    .bind(&spouse.email_address)
    .bind(spouse.on_bulletin_email_list)
    .execute(&mut **tx)
    .await?
    .rows_affected()
        == 1;

    if !inserted {
        return Ok(Outcome::Exists);
    }
    sqlx::query(
        "INSERT INTO persons (family_id, role, first_name, last_name)
         VALUES (?, 'spouse', ?, ?)
         ON CONFLICT(family_id, role) WHERE role IN ('head', 'spouse') DO NOTHING",
    )
    .bind(&spouse.family_id)
    .bind(&spouse.first_name)
    .bind(&spouse.last_name)
    .execute(&mut **tx)
    .await?;
    Ok(Outcome::Inserted)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMBERS: &[u8] = b"FAMILY_ID,RT,TITLE,LAST_NAME,FIRST_NAME,MBR,ACTIVE,DOB,BIRTH_MONTH,BIRTH_MONTH_NBR,BIRTH_DAY,ANN_MONTH,ANN_MONTH_NBR,ANN_DAY,HOME_PHONE,CELL,WORK_PHONE,ADDRESS,CITY,STATE,ZIP,EMAIL_ADDRESS,EMAIL_BULLETIN,INACTIVE,\r\n\
0478,000,M/M,Rivera,Grace,T,T,03/01/2000,Mar,3,1,Oct,10,9,,9315550101,,100 Example Road,Springfield,TN,37000,grace@example.com,T,F,\r\n\
0209,000,M/M,Turner,Elijah,T,T, ,Jul,7,7,Aug,8,14,,9315550202,9315550303,200 Sample Ln.,Shelbyville,TN,37100,, ,F,\r\n\
\r\n";

    const SPOUSES: &[u8] = b"FAMILY_ID,LAST_NAME,FIRST_NAME,MBR,ACTIVE,DOB,BIRTH_MONTH,BIRTH_MONTH_NBR,BIRTH_DAY,CELL,WORK_PHONE,EMAIL_ADDRESS,EMAIL_BULLETIN,\r\n\
0478,Rivera,Sam,T,T,05/12/1999,May,5,12,9315550404,,sam@example.com,T,\r\n\
0209,Turner,Ada,T,T,,,,,,,,F,\r\n\
0999,Nobody,Pat,T,T,,,,,,,,F,\r\n\
\r\n";

    fn with_db(check: impl AsyncFnOnce(SqlitePool)) {
        tauri::async_runtime::block_on(async {
            let pool = sqlx::sqlite::SqlitePoolOptions::new()
                .max_connections(1)
                .connect("sqlite::memory:")
                .await
                .expect("open in-memory database");
            sqlx::migrate!("./migrations")
                .run(&pool)
                .await
                .expect("run migrations");
            check(pool).await;
        });
    }

    async fn shown(pool: &SqlitePool, bytes: &[u8], format: ImportFormat) -> ImportPreview {
        let existing = Existing::load(pool).await.expect("existing");
        preview(
            "C:\\exports\\file.asc",
            format,
            alpha5::parse(bytes, format).expect("parses"),
            &existing,
        )
    }

    async fn import(pool: &SqlitePool, bytes: &[u8], format: ImportFormat) -> Counts {
        let parsed = alpha5::parse(bytes, format).expect("parses");
        insert_entries(pool, &parsed.entries).await.expect("imports")
    }

    #[test]
    fn imports_new_households_and_skips_existing_ones() {
        with_db(async |pool| {
            // Family 0209 is already in Eusebius with different details.
            sqlx::query(
                "INSERT INTO families (family_id, mail_route, first_name, last_name, date_of_birth,
                    anniversary_month, anniversary_day, home_phone, cell_phone, work_phone,
                    address, city, state, zip, email_address)
                 VALUES ('0209', '000', 'Already', 'Here', '', '', '', '', '', '', '', '', '', '', '')",
            )
            .execute(&pool)
            .await
            .expect("seed");

            let p = shown(&pool, MEMBERS, ImportFormat::Members).await;
            assert_eq!(p.file_name, "file.asc");
            assert_eq!((p.new_count(), p.existing_count(), p.warning_count()), (1, 1, 1));
            assert_eq!(p.rows.first().map(|r| r.detail.as_str()), Some("Springfield"));

            let counts = import(&pool, MEMBERS, ImportFormat::Members).await;
            assert_eq!(counts, Counts { imported: 1, existing: 1, no_household: 0 });

            let row: (String, String, bool, String, String, String) = sqlx::query_as(
                "SELECT first_name, last_name, is_active, date_of_birth, anniversary_month, cell_phone
                 FROM families WHERE family_id = '0478'",
            )
            .fetch_one(&pool)
            .await
            .expect("imported row");
            assert_eq!(
                row,
                (
                    "Grace".into(),
                    "Rivera".into(),
                    true,
                    "2000-03-01".into(),
                    "Oct".into(),
                    "(931) 555-0101".into()
                )
            );

            // The existing family was left alone.
            let kept: String =
                sqlx::query_scalar("SELECT first_name FROM families WHERE family_id = '0209'")
                    .fetch_one(&pool)
                    .await
                    .expect("existing row");
            assert_eq!(kept, "Already");

            // A head-of-household person row exists, as when adding in the app.
            let heads: Vec<(String, String)> = sqlx::query_as(
                "SELECT family_id, first_name FROM persons WHERE role = 'head' ORDER BY family_id",
            )
            .fetch_all(&pool)
            .await
            .expect("persons");
            assert_eq!(heads, [("0478".to_string(), "Grace".to_string())]);

            // Running the same import again changes nothing.
            let again = import(&pool, MEMBERS, ImportFormat::Members).await;
            assert_eq!(again, Counts { imported: 0, existing: 2, no_household: 0 });
        });
    }

    #[test]
    fn spouses_need_their_household_and_are_never_overwritten() {
        with_db(async |pool| {
            // Before Members: every spouse is waiting on a household.
            let p = shown(&pool, SPOUSES, ImportFormat::Spouses).await;
            assert_eq!((p.new_count(), p.no_household_count()), (0, 3));

            import(&pool, MEMBERS, ImportFormat::Members).await;

            let p = shown(&pool, SPOUSES, ImportFormat::Spouses).await;
            let statuses: Vec<_> = p.rows.iter().map(|r| (r.family_id.as_str(), r.status, r.detail.as_str())).collect();
            assert_eq!(
                statuses,
                [
                    ("0478", ImportStatus::New, "Grace Rivera"),
                    ("0209", ImportStatus::New, "Elijah Turner"),
                    ("0999", ImportStatus::NoHousehold, ""),
                ]
            );

            let counts = import(&pool, SPOUSES, ImportFormat::Spouses).await;
            assert_eq!(counts, Counts { imported: 2, existing: 0, no_household: 1 });

            let sam: (String, String, String, bool) = sqlx::query_as(
                "SELECT first_name, date_of_birth, cell_phone, on_bulletin_email_list
                 FROM spouses WHERE family_id = '0478'",
            )
            .fetch_one(&pool)
            .await
            .expect("spouse row");
            assert_eq!(sam, ("Sam".into(), "1999-05-12".into(), "(931) 555-0404".into(), true));

            let roles: Vec<(String, String)> = sqlx::query_as(
                "SELECT family_id, role FROM persons ORDER BY family_id, role",
            )
            .fetch_all(&pool)
            .await
            .expect("persons");
            assert_eq!(
                roles,
                [
                    ("0209".to_string(), "head".to_string()),
                    ("0209".to_string(), "spouse".to_string()),
                    ("0478".to_string(), "head".to_string()),
                    ("0478".to_string(), "spouse".to_string()),
                ]
            );

            // A spouse edited in Eusebius isn't overwritten by a re-import.
            sqlx::query("UPDATE spouses SET first_name = 'Samuel' WHERE family_id = '0478'")
                .execute(&pool)
                .await
                .expect("edit");
            let again = import(&pool, SPOUSES, ImportFormat::Spouses).await;
            assert_eq!(again, Counts { imported: 0, existing: 2, no_household: 1 });
            let name: String =
                sqlx::query_scalar("SELECT first_name FROM spouses WHERE family_id = '0478'")
                    .fetch_one(&pool)
                    .await
                    .expect("spouse");
            assert_eq!(name, "Samuel");
        });
    }
}
