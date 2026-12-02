//! Importing data from other church software. Currently: Alpha 5 Members
//! exports (`.asc`).
//!
//! The flow is pick → preview → import. Preview reads the file and reports
//! what would happen without writing anything. Import reads the file again,
//! takes a backup, then adds every new household in one transaction, so a
//! failure part-way leaves the database as it was. Households whose family
//! ID is already in Eusebius are skipped, never overwritten, so running the
//! same import twice is harmless.

#![allow(clippy::needless_pass_by_value)]

mod alpha5;

use std::collections::HashSet;
use std::path::Path;

use sqlx::SqlitePool;
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

use models::{Family, ImportPreview, ImportProblem, ImportRow, ImportStatus, ImportSummary};

use super::DbState;
use alpha5::Household;

/// Larger than any real membership export; guards against picking the
/// wrong file (a database or a video) and reading it all into memory.
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

/// Opens a file picker for an Alpha 5 export. `None` if the user cancels.
#[tauri::command]
pub async fn pick_import_file(app: tauri::AppHandle) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .set_title("Choose an Alpha 5 Members export")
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

/// Reads the file and reports what an import would do. Writes nothing.
///
/// # Errors
///
/// Returns an error if the file can't be read or isn't an Alpha 5 Members
/// export.
#[tauri::command]
pub async fn preview_alpha5_import(
    app: tauri::AppHandle,
    path: String,
) -> Result<ImportPreview, String> {
    let pool = pool(&app)?;
    let parsed = read_file(&path)?;
    let existing = existing_ids(&pool).await.map_err(|e| e.to_string())?;
    Ok(preview(&path, parsed, &existing))
}

/// Backs up the database, then adds every household from the file that
/// isn't already in Eusebius.
///
/// # Errors
///
/// Returns an error if the file can't be read, the backup fails, or the
/// database rejects the import (in which case nothing is imported).
#[tauri::command]
pub async fn run_alpha5_import(
    app: tauri::AppHandle,
    path: String,
) -> Result<ImportSummary, String> {
    let pool = pool(&app)?;
    let parsed = read_file(&path)?;

    let max_backups = super::settings::load_settings(app.clone())
        .map_or(10, |s| s.max_backups);
    let backup_file = super::backup::create_backup(app.clone(), max_backups)
        .await
        .map_err(|e| format!("Import cancelled: the backup beforehand failed ({e})."))?;

    let (imported, skipped_existing) = insert_households(&pool, &parsed.households)
        .await
        .map_err(|e| format!("Import failed and nothing was changed: {e}"))?;

    Ok(ImportSummary {
        imported,
        skipped_existing,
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

fn read_file(path: &str) -> Result<alpha5::Parsed, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("Couldn't open the file: {e}"))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err("That file is too large to be an Alpha 5 Members export.".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Couldn't read the file: {e}"))?;
    alpha5::parse(&bytes)
}

async fn existing_ids(pool: &SqlitePool) -> Result<HashSet<String>, sqlx::Error> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT family_id FROM families")
        .fetch_all(pool)
        .await?;
    Ok(ids.into_iter().collect())
}

fn preview(path: &str, parsed: alpha5::Parsed, existing: &HashSet<String>) -> ImportPreview {
    let file_name = Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());

    let rows = parsed
        .households
        .into_iter()
        .map(|h| ImportRow {
            line: h.line,
            status: if existing.contains(&h.family.family_id) {
                ImportStatus::AlreadyExists
            } else {
                ImportStatus::New
            },
            name: format!("{} {}", h.family.first_name, h.family.last_name),
            city: h.family.city,
            family_id: h.family.family_id,
            warnings: h.warnings,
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
        file_name,
        rows,
        problems,
    }
}

/// Inserts each household and its head-of-household `persons` row, all in
/// one transaction. Returns (imported, skipped because the ID exists).
async fn insert_households(
    pool: &SqlitePool,
    households: &[Household],
) -> Result<(usize, usize), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let mut imported: usize = 0;
    let mut skipped: usize = 0;

    for Household { family, .. } in households {
        if insert_family(&mut tx, family).await? {
            imported = imported.saturating_add(1);
        } else {
            skipped = skipped.saturating_add(1);
        }
    }

    tx.commit().await?;
    Ok((imported, skipped))
}

/// Same columns and `persons` row as adding a family in the app, but keeps
/// the family ID from the file. Returns false if that ID already exists.
async fn insert_family(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    family: &Family,
) -> Result<bool, sqlx::Error> {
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

    if inserted {
        sqlx::query(
            "INSERT INTO persons (family_id, role, first_name, last_name)
             VALUES (?, 'head', ?, ?)",
        )
        .bind(&family.family_id)
        .bind(&family.first_name)
        .bind(&family.last_name)
        .execute(&mut **tx)
        .await?;
    }
    Ok(inserted)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &[u8] = b"FAMILY_ID,RT,TITLE,LAST_NAME,FIRST_NAME,MBR,ACTIVE,DOB,BIRTH_MONTH,BIRTH_MONTH_NBR,BIRTH_DAY,ANN_MONTH,ANN_MONTH_NBR,ANN_DAY,HOME_PHONE,CELL,WORK_PHONE,ADDRESS,CITY,STATE,ZIP,EMAIL_ADDRESS,EMAIL_BULLETIN,INACTIVE,\r\n\
0478,000,M/M,Rivera,Grace,T,T,03/01/2000,Mar,3,1,Oct,10,9,,9315550101,,100 Example Road,Springfield,TN,37000,grace@example.com,T,F,\r\n\
0209,000,M/M,Turner,Elijah,T,T, ,Jul,7,7,Aug,8,14,,9315550202,9315550303,200 Sample Ln.,Shelbyville,TN,37100,, ,F,\r\n\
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

            let parsed = alpha5::parse(EXAMPLE).expect("parses");
            let existing = existing_ids(&pool).await.expect("ids");
            let shown = preview("C:\\exports\\members.asc", alpha5::parse(EXAMPLE).expect("parses"), &existing);
            assert_eq!(shown.new_count(), 1);
            assert_eq!(shown.existing_count(), 1);
            assert_eq!(shown.warning_count(), 1);

            let (imported, skipped) = insert_households(&pool, &parsed.households)
                .await
                .expect("imports");
            assert_eq!((imported, skipped), (1, 1));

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
            let again = insert_households(&pool, &parsed.households)
                .await
                .expect("re-import");
            assert_eq!(again, (0, 2));
        });
    }

    #[test]
    fn preview_shows_the_file_name_only() {
        let shown = preview(
            "/home/me/members.asc",
            alpha5::parse(EXAMPLE).expect("parses"),
            &HashSet::new(),
        );
        assert_eq!(shown.file_name, "members.asc");
        assert_eq!(shown.new_count(), 2);
        let names: Vec<_> = shown.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Grace Rivera", "Elijah Turner"]);
    }
}
