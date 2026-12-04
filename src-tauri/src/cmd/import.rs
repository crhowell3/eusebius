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
mod existing;
mod write;

use sqlx::SqlitePool;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

use models::{ImportFormat, ImportPreview, ImportProblem, ImportRow, ImportSummary};

use super::DbState;
use existing::{Existing, file_categories};
use write::insert_entries;

/// Larger than any real Alpha 5 export; guards against picking the wrong
/// file (a database or a video) and reading it all into memory.
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

/// Opens a file picker for an Alpha 5 export. `None` if the user cancels.
#[tauri::command]
#[tracing::instrument(skip_all)]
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
#[tracing::instrument(skip_all, err)]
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
#[tracing::instrument(skip_all, err)]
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

    tracing::info!(
        format = format.label(),
        imported = counts.imported,
        already_there = counts.existing,
        no_household = counts.no_household,
        problem_lines = parsed.problems.len(),
        %backup_file,
        "Alpha 5 import finished"
    );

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

    let file = file_categories(&parsed.entries);
    let rows = parsed
        .entries
        .into_iter()
        .map(|e| {
            let (detail, note) = existing.detail(&e.record, &file);
            let mut warnings = e.warnings;
            warnings.extend(note);
            ImportRow {
                line: e.line,
                code: e.record.code().to_string(),
                name: e.record.name(),
                detail,
                status: existing.status(&e.record, &file),
                warnings,
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use models::ImportStatus;
    use write::Counts;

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
            let statuses: Vec<_> = p.rows.iter().map(|r| (r.code.as_str(), r.status, r.detail.as_str())).collect();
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

    const CHILDREN: &[u8] = b"FAMILY_ID,LAST_NAME,FIRST_NAME,GROUP,MBR,ACTIVE,CELL,DOB,BIRTH_MONTH,BIRTH_MONTH_NBR,BIRTH_DAY,EMAIL_ADDRESS,EMAIL_BULLETIN,MONTH_NUMBER,\r\n\
0478,Rivera,Anna,K,T,T,,04/02/2015,Apr,4,2,,F,4,\r\n\
0478,Rivera,Ben,3,F,T,9315550606,08/09/2012,Aug,8,9,ben@example.com,T,8,\r\n\
0999,Nobody,Kim,1,T,T,,,,,,,F,,\r\n\
\r\n";

    const BAPTISMS: &[u8] = b"FAMILY_ID,LAST_NAME,FIRST_NAME,DATE_BAPTISED,WITNESS,WHERE_BAPTISED,\r\n\
0478,Rivera,Grace,06/15/2014,Elijah Turner,Main sanctuary,\r\n\
0478,Rivera,Sam,07/01/2016,Grace Rivera,Main sanctuary,\r\n\
0555,Stone,Lee,01/02/1990,,Creek,\r\n\
,Visitor,Kay,08/20/2019,,Creek,\r\n\
\r\n";

    const DEATHS: &[u8] = b"LAST_NAME,FIRST_NAME,YEAR_OF_DEATH,DAY_OF_DEATH,MON_OF_DEATH,MONTH_NBR,\r\n\
Lane,Ada,2025,3,Nov,11,\r\n\
Reed,Bo,2026,15,Jan,1,\r\n\
\r\n";

    async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(pool).await.expect("count")
    }

    #[test]
    fn children_join_their_household_with_a_person_row() {
        with_db(async |pool| {
            import(&pool, MEMBERS, ImportFormat::Members).await;

            let p = shown(&pool, CHILDREN, ImportFormat::Children).await;
            let rows: Vec<_> = p.rows.iter().map(|r| (r.name.as_str(), r.status, r.detail.as_str())).collect();
            assert_eq!(
                rows,
                [
                    ("Anna Rivera", ImportStatus::New, "Grace Rivera"),
                    ("Ben Rivera", ImportStatus::New, "Grace Rivera"),
                    ("Kim Nobody", ImportStatus::NoHousehold, ""),
                ]
            );

            let counts = import(&pool, CHILDREN, ImportFormat::Children).await;
            assert_eq!(counts, Counts { imported: 2, existing: 0, no_household: 1 });

            // Each child is linked to a 'child' person row, as in the app.
            let linked = count(
                &pool,
                "SELECT COUNT(*) FROM children c JOIN persons p ON p.id = c.person_id
                 WHERE p.role = 'child' AND p.first_name = c.first_name",
            )
            .await;
            assert_eq!(linked, 2);

            let again = import(&pool, CHILDREN, ImportFormat::Children).await;
            assert_eq!(again, Counts { imported: 0, existing: 2, no_household: 1 });
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM children").await, 2);
        });
    }

    #[test]
    fn baptisms_and_deaths_import_once() {
        with_db(async |pool| {
            import(&pool, MEMBERS, ImportFormat::Members).await;

            // Two baptisms in household 0478, one for a household not in
            // Eusebius yet (kept, with a note), one for a non-member.
            let p = shown(&pool, BAPTISMS, ImportFormat::Baptisms).await;
            assert_eq!(p.new_count(), 4);
            let rows: Vec<_> = p.rows.iter().map(|r| (r.code.as_str(), r.detail.as_str(), r.warnings.len())).collect();
            assert_eq!(
                rows,
                [("0478", "Grace Rivera", 0), ("0478", "Grace Rivera", 0), ("0555", "", 1), ("", "", 0)]
            );

            let counts = import(&pool, BAPTISMS, ImportFormat::Baptisms).await;
            assert_eq!(counts, Counts { imported: 4, existing: 0, no_household: 0 });
            let stored: Vec<(Option<String>, String)> =
                sqlx::query_as("SELECT family_id, first_name FROM baptisms ORDER BY id")
                    .fetch_all(&pool)
                    .await
                    .expect("baptisms");
            assert_eq!(
                stored,
                [
                    (Some("0478".to_string()), "Grace".to_string()),
                    (Some("0478".to_string()), "Sam".to_string()),
                    (Some("0555".to_string()), "Lee".to_string()),
                    (None, "Kay".to_string()),
                ]
            );
            let again = import(&pool, BAPTISMS, ImportFormat::Baptisms).await;
            assert_eq!(again, Counts { imported: 0, existing: 4, no_household: 0 });

            // Grace is a household head, so her baptism links to her.
            let linked = |pool: SqlitePool| async move {
                sqlx::query_as::<_, (String, bool)>(
                    "SELECT first_name, person_id IS NOT NULL FROM baptisms ORDER BY id",
                )
                .fetch_all(&pool)
                .await
                .expect("links")
            };
            assert_eq!(
                linked(pool.clone()).await,
                [
                    ("Grace".to_string(), true),
                    ("Sam".to_string(), false),
                    ("Lee".to_string(), false),
                    ("Kay".to_string(), false),
                ]
            );

            // Sam's baptism links once Sam is imported as a child.
            let sam: &[u8] = b"FAMILY_ID,LAST_NAME,FIRST_NAME,GROUP,MBR,ACTIVE,CELL,DOB,BIRTH_MONTH,BIRTH_MONTH_NBR,BIRTH_DAY,EMAIL_ADDRESS,EMAIL_BULLETIN,MONTH_NUMBER,\r\n\
0478,Rivera,Sam,,T,T,,,,,,,F,,\r\n";
            import(&pool, sam, ImportFormat::Children).await;
            assert_eq!(
                linked(pool.clone()).await.iter().filter(|(_, l)| *l).count(),
                2
            );

            let p = shown(&pool, DEATHS, ImportFormat::Deaths).await;
            assert_eq!(p.rows.iter().map(|r| r.code.as_str()).collect::<Vec<_>>(), ["", ""]);
            let counts = import(&pool, DEATHS, ImportFormat::Deaths).await;
            assert_eq!(counts.imported, 2);
            let date: String =
                sqlx::query_scalar("SELECT date_of_death FROM deaths WHERE first_name = 'Ada'")
                    .fetch_one(&pool)
                    .await
                    .expect("death");
            assert_eq!(date, "2025-11-03");
            let again = import(&pool, DEATHS, ImportFormat::Deaths).await;
            assert_eq!(again, Counts { imported: 0, existing: 2, no_household: 0 });
        });
    }

    const WORKS: &[u8] = include_bytes!("import/testdata/alpha5_works.asc");

    #[test]
    fn works_file_creates_categories_and_files_works_under_them() {
        with_db(async |pool| {
            let p = shown(&pool, WORKS, ImportFormat::Works).await;
            assert!(p.problems.is_empty(), "{:?}", p.problems);
            assert_eq!(p.new_count(), 88, "16 categories and 72 works");
            let i5 = p.rows.iter().find(|r| r.code == "I5").expect("I5");
            assert_eq!(i5.detail, "MEMBER CARE & INVOLVEMENT");
            assert_eq!(p.warning_count(), 0);

            let counts = import(&pool, WORKS, ImportFormat::Works).await;
            assert_eq!(counts, Counts { imported: 88, existing: 0, no_household: 0 });

            // Categories are tagged with their letter, alongside Miscellaneous.
            let categories: Vec<(String, String)> =
                sqlx::query_as("SELECT tag, name FROM categories ORDER BY tag")
                    .fetch_all(&pool)
                    .await
                    .expect("categories");
            assert_eq!(categories.len(), 17);
            assert_eq!(categories.first(), Some(&("A".to_string(), "ADULT EDUCATION".to_string())));

            // Works listed before their category (E4, D6, P4) still land in it,
            // and the same description in two categories is kept twice.
            let placed: Vec<(String, String)> = sqlx::query_as(
                "SELECT c.tag, w.description FROM works w JOIN categories c ON c.id = w.category_id
                 WHERE w.description IN ('DRIVE CHURCH VAN', 'READ SCRIPTURE PUBLICLY', 'HOST AN EVENT IN YOUR HOME')
                 ORDER BY c.tag",
            )
            .fetch_all(&pool)
            .await
            .expect("works");
            assert_eq!(
                placed,
                [
                    ("E".to_string(), "DRIVE CHURCH VAN".to_string()),
                    ("K".to_string(), "HOST AN EVENT IN YOUR HOME".to_string()),
                    ("M".to_string(), "HOST AN EVENT IN YOUR HOME".to_string()),
                    ("P".to_string(), "READ SCRIPTURE PUBLICLY".to_string()),
                ]
            );
            assert_eq!(count(&pool, "SELECT COUNT(*) FROM works").await, 72);

            // Running it again adds nothing.
            let p = shown(&pool, WORKS, ImportFormat::Works).await;
            assert_eq!((p.new_count(), p.existing_count()), (0, 88));
            let again = import(&pool, WORKS, ImportFormat::Works).await;
            assert_eq!(again, Counts { imported: 0, existing: 88, no_household: 0 });
        });
    }

    #[test]
    fn works_reuse_existing_categories_and_fall_back_to_miscellaneous() {
        with_db(async |pool| {
            // A category made by hand with the same name but a different tag.
            sqlx::query("INSERT INTO categories (tag, name) VALUES ('WOR', 'Worship')")
                .execute(&pool)
                .await
                .expect("seed");
            let file = b"WORK_CODE,DESCRIPTION,\r\nP0,WORSHIP,\r\nP1,LEAD SINGING,\r\nZ1,ORPHAN WORK,\r\n";

            let p = shown(&pool, file, ImportFormat::Works).await;
            let rows: Vec<_> = p.rows.iter().map(|r| (r.code.as_str(), r.status, r.detail.as_str())).collect();
            assert_eq!(
                rows,
                [
                    ("P0", ImportStatus::AlreadyExists, "(category)"),
                    ("P1", ImportStatus::New, "Worship"),
                    ("Z1", ImportStatus::New, "Miscellaneous"),
                ]
            );
            assert!(p.rows.get(2).is_some_and(|r| r.warnings.iter().any(|w| w.contains("Z0"))));

            let counts = import(&pool, file, ImportFormat::Works).await;
            assert_eq!(counts, Counts { imported: 2, existing: 1, no_household: 0 });
            let placed: Vec<(String, String)> = sqlx::query_as(
                "SELECT c.tag, w.description FROM works w JOIN categories c ON c.id = w.category_id ORDER BY c.tag",
            )
            .fetch_all(&pool)
            .await
            .expect("works");
            assert_eq!(
                placed,
                [
                    ("MISC".to_string(), "ORPHAN WORK".to_string()),
                    ("WOR".to_string(), "LEAD SINGING".to_string()),
                ]
            );
        });
    }
}
