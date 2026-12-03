//! Baptisms, each with its own ID.
//!
//! A member's baptism is linked to the
//! person (`person_id`, migration 0003) and takes their family ID and name;
//! someone who isn't a member has no link and their name is typed in.
//! Each person has at most one baptism.

use sqlx::{QueryBuilder, SqliteExecutor, SqlitePool};
use tauri::Manager;

use models::{Baptism, BaptismCandidate};

use super::DbState;

fn pool(app: &tauri::AppHandle) -> Result<SqlitePool, String> {
    Ok(app
        .try_state::<DbState>()
        .ok_or("database is not initialized")?
        .0
        .clone())
}

/// Links unlinked baptisms to the person with the same family ID and name.
///
/// Never gives a person two baptisms. Same statement as migration 0003;
/// run again after imports, since an Alpha 5 Baptisms file may be imported
/// before the Members or Children it refers to.
pub const LINK_BAPTISMS: &str = "
UPDATE baptisms
SET person_id = (
    SELECT p.id FROM persons p
    WHERE p.family_id = baptisms.family_id
      AND lower(trim(p.first_name)) = lower(trim(baptisms.first_name))
      AND lower(trim(p.last_name)) = lower(trim(baptisms.last_name))
      AND NOT EXISTS (SELECT 1 FROM baptisms linked WHERE linked.person_id = p.id)
    ORDER BY p.id
    LIMIT 1
)
WHERE person_id IS NULL
  AND family_id IS NOT NULL
  AND id = (
    SELECT MIN(same.id) FROM baptisms same
    WHERE same.person_id IS NULL
      AND same.family_id = baptisms.family_id
      AND lower(trim(same.first_name)) = lower(trim(baptisms.first_name))
      AND lower(trim(same.last_name)) = lower(trim(baptisms.last_name))
  )";

/// # Errors
///
/// Returns an error if the update fails.
pub async fn link_baptisms<'e>(executor: impl SqliteExecutor<'e>) -> Result<(), sqlx::Error> {
    sqlx::query(LINK_BAPTISMS).execute(executor).await?;
    Ok(())
}

async fn list(pool: &SqlitePool) -> Result<Vec<Baptism>, sqlx::Error> {
    sqlx::query_as::<_, Baptism>(
        "SELECT b.id, b.person_id,
                COALESCE(p.family_id, b.family_id, '') AS family_id,
                COALESCE(p.last_name, b.last_name) AS last_name,
                COALESCE(p.first_name, b.first_name) AS first_name,
                b.date_baptized, b.witness, b.location,
                COALESCE(f.first_name || ' ' || f.last_name, '') AS household_name
         FROM baptisms b
         LEFT JOIN persons p ON p.id = b.person_id
         LEFT JOIN families f ON f.family_id = COALESCE(p.family_id, b.family_id)
         ORDER BY b.id",
    )
    .fetch_all(pool)
    .await
}

async fn add(pool: &SqlitePool, baptism: &Baptism) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;

    // A member: family ID and name come from the person.
    let (person_id, family_id, first_name, last_name) = if let Some(id) = baptism.person_id {
        let person: Option<(String, String, String)> =
            sqlx::query_as("SELECT family_id, first_name, last_name FROM persons WHERE id = ?")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
        let (family_id, first, last) =
            person.ok_or("That person is no longer in Eusebius. Choose them again.")?;

        let already: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM baptisms WHERE person_id = ?)")
                .bind(id)
                .fetch_one(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
        if already {
            return Err(format!("{first} {last} already has a baptism record."));
        }
        (Some(id), Some(family_id), first, last)
    } else {
        // Someone who isn't a member: just their name.
        let first = baptism.first_name.trim().to_string();
        let last = baptism.last_name.trim().to_string();
        if first.is_empty() || last.is_empty() {
            return Err("Enter a first and last name.".to_string());
        }
        (None, None, first, last)
    };

    sqlx::query(
        "INSERT INTO baptisms
            (person_id, family_id, last_name, first_name, date_baptized, witness, location)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(person_id)
    .bind(family_id)
    .bind(&last_name)
    .bind(&first_name)
    .bind(&baptism.date_baptized)
    .bind(&baptism.witness)
    .bind(&baptism.location)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;

    tx.commit().await.map_err(|e| e.to_string())
}

/// Updates date, witness and location; names only for someone who isn't
/// linked to a person (a member's name is edited on their household).
async fn update(pool: &SqlitePool, baptism: &Baptism) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE baptisms
         SET first_name = CASE WHEN person_id IS NULL THEN ? ELSE first_name END,
             last_name  = CASE WHEN person_id IS NULL THEN ? ELSE last_name END,
             date_baptized = ?, witness = ?, location = ?
         WHERE id = ?",
    )
    .bind(&baptism.first_name)
    .bind(&baptism.last_name)
    .bind(&baptism.date_baptized)
    .bind(&baptism.witness)
    .bind(&baptism.location)
    .bind(baptism.id)
    .execute(pool)
    .await?;
    Ok(())
}

async fn candidates(pool: &SqlitePool) -> Result<Vec<BaptismCandidate>, sqlx::Error> {
    sqlx::query_as::<_, BaptismCandidate>(
        "SELECT p.id AS person_id, p.family_id, p.first_name, p.last_name, p.role,
                f.first_name || ' ' || f.last_name AS household_name
         FROM persons p
         JOIN families f ON f.family_id = p.family_id
         WHERE NOT EXISTS (SELECT 1 FROM baptisms b WHERE b.person_id = p.id)
         ORDER BY p.last_name COLLATE NOCASE, p.first_name COLLATE NOCASE, p.family_id",
    )
    .fetch_all(pool)
    .await
}

/// All baptisms. A member's shows their current name and household.
///
/// # Errors
///
/// Returns an error if the baptisms cannot be retrieved.
#[tauri::command]
pub async fn get_baptisms(app: tauri::AppHandle) -> Result<Vec<Baptism>, String> {
    list(&pool(&app)?).await.map_err(|e| e.to_string())
}

/// Everyone in a household who doesn't have a baptism record yet.
///
/// # Errors
///
/// Returns an error if the list cannot be retrieved.
#[tauri::command]
pub async fn get_baptism_candidates(app: tauri::AppHandle) -> Result<Vec<BaptismCandidate>, String> {
    candidates(&pool(&app)?).await.map_err(|e| e.to_string())
}

/// Records a baptism: for a member, `person_id` (their name and family ID
/// are filled in); for anyone else, a first and last name.
///
/// # Errors
///
/// Returns an error if the person already has a baptism, no longer exists,
/// a non-member's name is missing, or the baptism cannot be saved.
#[tauri::command]
pub async fn add_baptism(app: tauri::AppHandle, baptism: Baptism) -> Result<(), String> {
    add(&pool(&app)?, &baptism).await
}

/// # Errors
///
/// Returns an error if the baptism cannot be updated.
#[tauri::command]
pub async fn update_baptism(app: tauri::AppHandle, baptism: Baptism) -> Result<(), String> {
    update(&pool(&app)?, &baptism)
        .await
        .map_err(|e| e.to_string())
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
    use super::*;
    use sqlx::migrate::Migrator;

    const HOUSEHOLDS: &str = "
        INSERT INTO families (family_id, mail_route, first_name, last_name, date_of_birth,
            anniversary_month, anniversary_day, home_phone, cell_phone, work_phone,
            address, city, state, zip, email_address)
        VALUES ('0478', '000', 'Grace', 'Rivera', '', '', '', '', '', '', '', '', '', '', ''),
               ('0209', '000', 'Elijah', 'Turner', '', '', '', '', '', '', '', '', '', '', '');
        INSERT INTO persons (id, family_id, role, first_name, last_name) VALUES
            (1, '0478', 'head', 'Grace', 'Rivera'),
            (2, '0478', 'child', 'Sam', 'Rivera'),
            (3, '0209', 'head', 'Elijah', 'Turner');";

    /// An in-memory database with the first `count` migrations, or all.
    async fn database(count: Option<usize>) -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("open in-memory database");
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&pool)
            .await
            .expect("foreign keys");
        let mut migrator: Migrator = sqlx::migrate!("./migrations");
        if let Some(count) = count {
            migrator.migrations =
                std::borrow::Cow::Owned(migrator.migrations.iter().take(count).cloned().collect());
        }
        migrator.run(&pool).await.expect("migrate");
        pool
    }

    fn member(person_id: i64) -> Baptism {
        Baptism {
            person_id: Some(person_id),
            date_baptized: "2020-05-03".to_string(),
            ..Baptism::default()
        }
    }

    fn visitor(first: &str, last: &str) -> Baptism {
        Baptism {
            first_name: first.to_string(),
            last_name: last.to_string(),
            date_baptized: "2021-06-04".to_string(),
            location: "Creek".to_string(),
            ..Baptism::default()
        }
    }

    #[test]
    fn upgrading_keeps_every_baptism_and_allows_more_per_family() {
        tauri::async_runtime::block_on(async {
            let pool = database(Some(1)).await;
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

            sqlx::raw_sql(
                "INSERT INTO baptisms (family_id, last_name, first_name, date_baptized)
                 VALUES ('0478', 'Rivera', 'Sam', '2016-07-01'), (NULL, 'Visitor', 'Kay', '2019-08-20');",
            )
            .execute(&pool)
            .await
            .expect("several per family, and none");
            assert_eq!(list(&pool).await.expect("list").len(), 4);
        });
    }

    #[test]
    fn upgrading_links_existing_baptisms_to_people_once_each() {
        tauri::async_runtime::block_on(async {
            let pool = database(Some(2)).await;
            sqlx::raw_sql(HOUSEHOLDS).execute(&pool).await.expect("households");
            sqlx::raw_sql(
                "INSERT INTO baptisms (family_id, last_name, first_name, date_baptized) VALUES
                    ('0478', 'RIVERA', ' sam ', '2016-07-01'),
                    ('0478', 'Rivera', 'Sam', '2017-01-01'),
                    ('0478', 'Rivera', 'Zed', '2018-01-01'),
                    (NULL, 'Visitor', 'Kay', '2019-08-20');",
            )
            .execute(&pool)
            .await
            .expect("baptisms before 0003");

            let migrator: Migrator = sqlx::migrate!("./migrations");
            migrator.run(&pool).await.expect("upgrade to 0003");

            let links: Vec<(String, Option<i64>)> =
                sqlx::query_as("SELECT first_name, person_id FROM baptisms ORDER BY id")
                    .fetch_all(&pool)
                    .await
                    .expect("links");
            assert_eq!(
                links,
                [
                    // Matched ignoring case and spaces; the repeat stays unlinked.
                    (" sam ".to_string(), Some(2)),
                    ("Sam".to_string(), None),
                    ("Zed".to_string(), None),
                    ("Kay".to_string(), None),
                ]
            );

            // Sam no longer appears among people to choose from.
            let names: Vec<String> =
                candidates(&pool).await.expect("candidates").iter().map(BaptismCandidate::name).collect();
            assert_eq!(names, ["Grace Rivera", "Elijah Turner"]);
        });
    }

    #[test]
    fn a_member_is_baptized_once_and_a_visitor_by_name() {
        tauri::async_runtime::block_on(async {
            let pool = database(None).await;
            sqlx::raw_sql(HOUSEHOLDS).execute(&pool).await.expect("households");

            assert_eq!(candidates(&pool).await.expect("candidates").len(), 3);

            // The form sends only the person; name and family come from them.
            add(&pool, &member(2)).await.expect("Sam");
            let err = add(&pool, &member(2)).await.expect_err("Sam twice");
            assert_eq!(err, "Sam Rivera already has a baptism record.");

            add(&pool, &visitor("Kay", "Visitor")).await.expect("visitor");
            assert_eq!(
                add(&pool, &visitor(" ", "Nobody")).await.expect_err("no first name"),
                "Enter a first and last name."
            );
            assert!(add(&pool, &member(99)).await.is_err(), "unknown person");

            let all = list(&pool).await.expect("list");
            let shown: Vec<(Option<i64>, &str, &str, &str)> = all
                .iter()
                .map(|b| (b.person_id, b.family_id.as_str(), b.first_name.as_str(), b.household_name.as_str()))
                .collect();
            assert_eq!(
                shown,
                [(Some(2), "0478", "Sam", "Grace Rivera"), (None, "", "Kay", "")]
            );

            let names: Vec<String> =
                candidates(&pool).await.expect("candidates").iter().map(BaptismCandidate::name).collect();
            assert_eq!(names, ["Grace Rivera", "Elijah Turner"]);

            // A member's name follows their record; a visitor's can be edited.
            sqlx::query("UPDATE persons SET first_name = 'Samuel' WHERE id = 2")
                .execute(&pool)
                .await
                .expect("rename");
            let mut edited: Vec<Baptism> = list(&pool).await.expect("list");
            for b in &mut edited {
                b.first_name = "Changed".to_string();
                b.witness = "Pat".to_string();
                update(&pool, b).await.expect("update");
            }
            let after: Vec<(String, String)> = list(&pool)
                .await
                .expect("list")
                .into_iter()
                .map(|b| (b.first_name, b.witness))
                .collect();
            assert_eq!(
                after,
                [
                    ("Samuel".to_string(), "Pat".to_string()),
                    ("Changed".to_string(), "Pat".to_string()),
                ]
            );

            // Deleting the person keeps the baptism, unlinked, with its household.
            sqlx::query("DELETE FROM persons WHERE id = 2")
                .execute(&pool)
                .await
                .expect("delete person");
            let kept = list(&pool).await.expect("list");
            let first = kept.first().expect("kept");
            assert_eq!(
                (first.person_id, first.family_id.as_str(), first.household_name.as_str()),
                (None, "0478", "Grace Rivera")
            );
        });
    }
}
