use tauri::Manager;

use models::{MemberWorkView, Person};

use super::DbState;

/// Everyone in every household (heads, spouses, children). The Members
/// tab uses it so searching for a spouse or child finds their household.
///
/// # Errors
///
/// Returns an error if the persons cannot be retrieved.
#[tauri::command]
#[tracing::instrument(skip_all, err)]
pub async fn get_all_persons(app: tauri::AppHandle) -> Result<Vec<Person>, String> {
    let pool = app
        .try_state::<DbState>()
        .ok_or("database is not initialized")?
        .0
        .clone();

    sqlx::query_as::<_, Person>(
        "SELECT id, family_id, role, first_name, last_name FROM persons ORDER BY family_id, id",
    )
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())
}

/// # Errors
///
/// Returns an error if the persons cannot be retrieved.
#[tauri::command]
#[tracing::instrument(skip_all, err)]
pub async fn get_persons_for_family(
    app: tauri::AppHandle,
    family_id: String,
) -> Result<Vec<Person>, String> {
    let pool = app
        .try_state::<DbState>()
        .ok_or("database is not initialized")?
        .0
        .clone();

    sqlx::query_as::<_, Person>(
        "SELECT id, family_id, role, first_name, last_name
        FROM persons
        WHERE family_id = ?
        ORDER BY CASE role
            WHEN 'head'   THEN 0
            WHEN 'spouse' THEN 1
            WHEN 'child'  THEN 2
        END",
    )
    .bind(&family_id)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())
}

/// # Errors
///
/// Returns an error if the works cannot be retrieved.
#[tauri::command]
#[tracing::instrument(skip_all, err)]
pub async fn get_works_for_person(
    app: tauri::AppHandle,
    person_id: i64,
) -> Result<Vec<MemberWorkView>, String> {
    let pool = app
        .try_state::<DbState>()
        .ok_or("database is not initialized")?
        .0
        .clone();

    sqlx::query_as::<_, MemberWorkView>(
        "SELECT mw.id, mw.person_id,
                p.first_name, p.last_name, p.role, p.family_id,
                w.id AS work_id, w.description,
                c.name AS category_name
         FROM member_works mw
         JOIN persons p ON mw.person_id = p.id
         JOIN works w ON mw.work_id = w.id
         JOIN categories c ON w.category_id = c.id
         WHERE mw.person_id = ?
         ORDER BY c.name, w.category_id",
    )
    .bind(person_id)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())
}

/// # Errors
///
/// Returns an error if the persons cannot be retrieved.
#[tauri::command]
#[tracing::instrument(skip_all, err)]
pub async fn get_persons_for_work(
    app: tauri::AppHandle,
    work_id: i64,
) -> Result<Vec<MemberWorkView>, String> {
    let pool = app
        .try_state::<DbState>()
        .ok_or("database is not initialized")?
        .0
        .clone();

    sqlx::query_as::<_, MemberWorkView>(
        "SELECT mw.id, mw.person_id,
                p.first_name, p.last_name, p.role, p.family_id,
                w.id AS work_id, w.work_code, w.description,
                c.name AS category_name
         FROM member_works mw
         JOIN persons p ON mw.person_id = p.id
         JOIN works w ON mw.work_id = w.id
         JOIN categories c ON w.category_id = c.id
         WHERE mw.work_id = ?
         ORDER BY p.last_name, p.first_name",
    )
    .bind(work_id)
    .fetch_all(&pool)
    .await
    .map_err(|e| e.to_string())
}

/// # Errors
///
/// Returns an error if the works cannot be retrieved.
#[tauri::command]
#[tracing::instrument(skip_all, fields(work_ids = work_ids.len()), err)]
pub async fn set_works_for_person(
    app: tauri::AppHandle,
    person_id: i64,
    work_ids: Vec<i64>,
) -> Result<(), String> {
    let pool = app
        .try_state::<DbState>()
        .ok_or("database is not initialized")?
        .0
        .clone();

    sqlx::query("DELETE FROM member_works WHERE person_id = ?")
        .bind(person_id)
        .execute(&pool)
        .await
        .map_err(|e| e.to_string())?;

    for work_id in &work_ids {
        sqlx::query("INSERT OR IGNORE INTO member_works (person_id, work_id) VALUES (?, ?)")
            .bind(person_id)
            .bind(work_id)
            .execute(&pool)
            .await
            .map_err(|e| e.to_string())?;
    }

    Ok(())
}
