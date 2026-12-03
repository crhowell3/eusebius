//! Baptisms. Each has its own ID; `family_id` is an optional link to a
//! household (see migration 0002), stored as NULL when blank.

use sqlx::QueryBuilder;
use tauri::Manager;

use models::Baptism;

use super::DbState;

fn pool(app: &tauri::AppHandle) -> Result<sqlx::SqlitePool, String> {
    Ok(app
        .try_state::<DbState>()
        .ok_or("database is not initialized")?
        .0
        .clone())
}

/// A blank family ID is stored as no link; anything else must be 4 digits.
fn check(baptism: &Baptism) -> Result<(), String> {
    if baptism.family_id_is_valid() {
        Ok(())
    } else {
        Err(format!(
            "Family ID \u{201c}{}\u{201d} must be 4 digits, or left blank for someone who isn't a member.",
            baptism.family_id.trim()
        ))
    }
}

/// All baptisms, each with the name of its linked household (if any).
///
/// # Errors
///
/// Returns an error if the baptisms cannot be retrieved.
#[tauri::command]
pub async fn get_baptisms(app: tauri::AppHandle) -> Result<Vec<Baptism>, String> {
    let pool = pool(&app)?;

    sqlx::query_as::<_, Baptism>(
        "SELECT b.id,
                COALESCE(b.family_id, '') AS family_id,
                b.last_name, b.first_name, b.date_baptized, b.witness, b.location,
                COALESCE(f.first_name || ' ' || f.last_name, '') AS household_name
         FROM baptisms b
         LEFT JOIN families f ON f.family_id = b.family_id
         ORDER BY b.id",
    )
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())
}

/// # Errors
///
/// Returns an error if the family ID is invalid or the baptism cannot be saved.
#[tauri::command]
pub async fn add_baptism(app: tauri::AppHandle, baptism: Baptism) -> Result<(), String> {
    check(&baptism)?;
    let pool = pool(&app)?;

    sqlx::query(
        "INSERT INTO baptisms (family_id, last_name, first_name, date_baptized, witness, location)
         VALUES (NULLIF(TRIM(?), ''), ?, ?, ?, ?, ?)",
    )
    .bind(&baptism.family_id)
    .bind(&baptism.last_name)
    .bind(&baptism.first_name)
    .bind(&baptism.date_baptized)
    .bind(&baptism.witness)
    .bind(&baptism.location)
    .execute(&pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok(())
}

/// Updates a baptism by its ID; the family ID can be changed or cleared.
///
/// # Errors
///
/// Returns an error if the family ID is invalid or the baptism cannot be updated.
#[tauri::command]
pub async fn update_baptism(app: tauri::AppHandle, baptism: Baptism) -> Result<(), String> {
    check(&baptism)?;
    let pool = pool(&app)?;

    sqlx::query(
        "UPDATE baptisms
         SET family_id = NULLIF(TRIM(?), ''), last_name = ?, first_name = ?,
             date_baptized = ?, witness = ?, location = ?
         WHERE id = ?",
    )
    .bind(&baptism.family_id)
    .bind(&baptism.last_name)
    .bind(&baptism.first_name)
    .bind(&baptism.date_baptized)
    .bind(&baptism.witness)
    .bind(&baptism.location)
    .bind(baptism.id)
    .execute(&pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok(())
}

/// # Errors
///
/// Returns an error if the baptisms cannot be deleted.
#[tauri::command]
pub async fn delete_baptisms(app: tauri::AppHandle, ids: Vec<i64>) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let pool = pool(&app)?;

    let mut builder = QueryBuilder::new("DELETE FROM baptisms WHERE id IN (");
    let mut separated = builder.separated(", ");
    for id in &ids {
        separated.push_bind(id);
    }
    separated.push_unseparated(")");

    builder
        .build()
        .execute(&pool)
        .await
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use sqlx::SqlitePool;
    use sqlx::migrate::Migrator;

    /// Opens an in-memory database with only the first migration, as an
    /// existing Eusebius install has before upgrading.
    async fn old_database() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("open in-memory database");
        let mut first_only = sqlx::migrate!("./migrations");
        first_only.migrations = std::borrow::Cow::Owned(
            first_only.migrations.iter().take(1).cloned().collect(),
        );
        first_only.run(&pool).await.expect("run migration 0001");
        pool
    }

    #[test]
    fn upgrading_keeps_every_baptism_and_allows_more_per_family() {
        tauri::async_runtime::block_on(async {
            let pool = old_database().await;
            sqlx::raw_sql(
                "INSERT INTO families (family_id, mail_route, first_name, last_name, date_of_birth,
                    anniversary_month, anniversary_day, home_phone, cell_phone, work_phone,
                    address, city, state, zip, email_address)
                 VALUES ('0478', '000', 'Grace', 'Rivera', '', '', '', '', '', '', '', '', '', '', '');
                 INSERT INTO baptisms (family_id, last_name, first_name, date_baptized, witness, location) VALUES
                    ('0478', 'Rivera', 'Grace', '2014-06-15', 'Elijah Turner', 'Main sanctuary'),
                    ('0209', 'Turner', 'Ada', '2010-01-02', 'Ruth', 'Creek');",
            )
            .execute(&pool)
            .await
            .expect("seed old schema");

            let migrator: Migrator = sqlx::migrate!("./migrations");
            migrator.run(&pool).await.expect("upgrade");

            let kept: Vec<(i64, Option<String>, String, String, String)> = sqlx::query_as(
                "SELECT id, family_id, first_name, witness, location FROM baptisms ORDER BY id",
            )
            .fetch_all(&pool)
            .await
            .expect("baptisms");
            assert_eq!(
                kept,
                [
                    (1, Some("0478".into()), "Grace".into(), "Elijah Turner".into(), "Main sanctuary".into()),
                    (2, Some("0209".into()), "Ada".into(), "Ruth".into(), "Creek".into()),
                ]
            );

            // A second baptism in the same family, and one with no family.
            sqlx::raw_sql(
                "INSERT INTO baptisms (family_id, last_name, first_name, date_baptized)
                 VALUES ('0478', 'Rivera', 'Sam', '2016-07-01'), (NULL, 'Visitor', 'Kay', '2019-08-20');",
            )
            .execute(&pool)
            .await
            .expect("several per family, and none");

            let linked: Vec<(String, String)> = sqlx::query_as(
                "SELECT b.first_name, COALESCE(f.first_name || ' ' || f.last_name, '')
                 FROM baptisms b LEFT JOIN families f ON f.family_id = b.family_id ORDER BY b.id",
            )
            .fetch_all(&pool)
            .await
            .expect("linked");
            assert_eq!(
                linked,
                [
                    ("Grace".to_string(), "Grace Rivera".to_string()),
                    ("Ada".to_string(), String::new()),
                    ("Sam".to_string(), "Grace Rivera".to_string()),
                    ("Kay".to_string(), String::new()),
                ]
            );
        });
    }
}
