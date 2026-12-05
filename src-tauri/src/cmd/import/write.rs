//! Inserting imported records. Each insert writes the same columns (and
//! `persons` rows) as adding the record in the app, re-checks inside the
//! transaction that the record isn't already there, and never updates an
//! existing record.

use std::collections::HashMap;

use models::{Baptism, Child, Death, Family, Spouse};
use sqlx::{Sqlite, SqlitePool, Transaction};

use super::alpha5::{Entry, Record};
use super::existing::{MISC_TAG, file_categories};

type Tx<'a> = Transaction<'a, Sqlite>;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub imported: usize,
    pub existing: usize,
    pub no_household: usize,
}

enum Outcome {
    Inserted,
    Exists,
    NoHousehold,
}

/// Inserts every entry in one transaction. Works categories go first, so
/// work items can find them whatever order the file lists them in.
pub async fn insert_entries(pool: &SqlitePool, entries: &[Entry]) -> Result<Counts, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let mut counts = Counts::default();
    let file = file_categories(entries);
    let mut category_ids: HashMap<String, i64> = HashMap::new();

    let (categories, others): (Vec<&Entry>, Vec<&Entry>) = entries
        .iter()
        .partition(|e| matches!(e.record, Record::Category { .. }));

    for entry in categories.into_iter().chain(others) {
        let outcome = match &entry.record {
            Record::Household(family) => insert_family(&mut tx, family).await?,
            Record::Spouse(spouse) => insert_spouse(&mut tx, spouse).await?,
            Record::Child(child) => insert_child(&mut tx, child).await?,
            Record::Baptism(baptism) => insert_baptism(&mut tx, baptism).await?,
            Record::Death(death) => insert_death(&mut tx, death).await?,
            Record::Category { letter, .. } => {
                let (id, created) = category_id(&mut tx, letter, file.get(letter)).await?;
                category_ids.insert(letter.clone(), id);
                if created { Outcome::Inserted } else { Outcome::Exists }
            }
            Record::Work {
                letter,
                description,
                ..
            } => {
                let id = if let Some(&id) = category_ids.get(letter) {
                    id
                } else {
                    let (id, _) = category_id(&mut tx, letter, file.get(letter)).await?;
                    category_ids.insert(letter.clone(), id);
                    id
                };
                insert_work(&mut tx, id, description).await?
            }
        };
        let counter = match outcome {
            Outcome::Inserted => &mut counts.imported,
            Outcome::Exists => &mut counts.existing,
            Outcome::NoHousehold => &mut counts.no_household,
        };
        *counter = counter.saturating_add(1);
    }

    // Link baptisms to people by family ID and name. Covers baptisms just
    // imported, and older ones whose person was only now imported.
    crate::cmd::db::baptism::link_baptisms(&mut *tx).await?;

    tx.commit().await?;
    Ok(counts)
}

async fn household_exists(tx: &mut Tx<'_>, family_id: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM families WHERE family_id = ?)")
        .bind(family_id)
        .fetch_one(&mut **tx)
        .await
}

/// Keeps the family ID from the file.
async fn insert_family(tx: &mut Tx<'_>, family: &Family) -> Result<Outcome, sqlx::Error> {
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

async fn insert_spouse(tx: &mut Tx<'_>, spouse: &Spouse) -> Result<Outcome, sqlx::Error> {
    if !household_exists(tx, &spouse.family_id).await? {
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

/// A family can have several children; the same name twice in one family
/// is treated as the same child.
async fn insert_child(tx: &mut Tx<'_>, child: &Child) -> Result<Outcome, sqlx::Error> {
    if !household_exists(tx, &child.family_id).await? {
        return Ok(Outcome::NoHousehold);
    }

    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM children
         WHERE family_id = ?
           AND lower(trim(first_name)) = lower(trim(?))
           AND lower(trim(last_name)) = lower(trim(?)))",
    )
    .bind(&child.family_id)
    .bind(&child.first_name)
    .bind(&child.last_name)
    .fetch_one(&mut **tx)
    .await?;
    if exists {
        return Ok(Outcome::Exists);
    }

    let person_id: i64 = sqlx::query_scalar(
        "INSERT INTO persons (family_id, role, first_name, last_name)
         VALUES (?, 'child', ?, ?) RETURNING id",
    )
    .bind(&child.family_id)
    .bind(&child.first_name)
    .bind(&child.last_name)
    .fetch_one(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT INTO children
            (family_id, person_id, first_name, last_name, is_member, is_active,
             date_of_birth, cell_phone, work_phone, email_address, on_bulletin_email_list)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&child.family_id)
    .bind(person_id)
    .bind(&child.first_name)
    .bind(&child.last_name)
    .bind(child.is_member)
    .bind(child.is_active)
    .bind(&child.date_of_birth)
    .bind(&child.cell_phone)
    .bind(&child.work_phone)
    .bind(&child.email_address)
    .bind(child.on_bulletin_email_list)
    .execute(&mut **tx)
    .await?;
    Ok(Outcome::Inserted)
}

/// A household can have several baptisms and a baptism may have no family
/// ID, so the same name and date is what makes it the same baptism.
async fn insert_baptism(tx: &mut Tx<'_>, baptism: &Baptism) -> Result<Outcome, sqlx::Error> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM baptisms
         WHERE lower(trim(first_name)) = lower(trim(?))
           AND lower(trim(last_name)) = lower(trim(?))
           AND date_baptized = ?)",
    )
    .bind(&baptism.first_name)
    .bind(&baptism.last_name)
    .bind(&baptism.date_baptized)
    .fetch_one(&mut **tx)
    .await?;
    if exists {
        return Ok(Outcome::Exists);
    }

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
    .execute(&mut **tx)
    .await?;
    Ok(Outcome::Inserted)
}

/// The same name and date of death is treated as the same record.
async fn insert_death(tx: &mut Tx<'_>, death: &Death) -> Result<Outcome, sqlx::Error> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM deaths
         WHERE lower(trim(first_name)) = lower(trim(?))
           AND lower(trim(last_name)) = lower(trim(?))
           AND date_of_death = ?)",
    )
    .bind(&death.first_name)
    .bind(&death.last_name)
    .bind(&death.date_of_death)
    .fetch_one(&mut **tx)
    .await?;
    if exists {
        return Ok(Outcome::Exists);
    }

    sqlx::query("INSERT INTO deaths (first_name, last_name, date_of_death) VALUES (?, ?, ?)")
        .bind(&death.first_name)
        .bind(&death.last_name)
        .bind(&death.date_of_death)
        .execute(&mut **tx)
        .await?;
    Ok(Outcome::Inserted)
}

/// The category for a work-code letter, and whether it was just created.
///
/// Same choice as `Existing::category_for`: an existing category tagged
/// with the letter; else the file's `A0` category, reusing one with the
/// same name if Eusebius has it; else Miscellaneous.
async fn category_id(
    tx: &mut Tx<'_>,
    letter: &str,
    file_name: Option<&String>,
) -> Result<(i64, bool), sqlx::Error> {
    let by_tag: Option<i64> = sqlx::query_scalar("SELECT id FROM categories WHERE upper(tag) = upper(?)")
        .bind(letter)
        .fetch_optional(&mut **tx)
        .await?;
    if let Some(id) = by_tag {
        return Ok((id, false));
    }

    let Some(name) = file_name else {
        let misc: Option<i64> = sqlx::query_scalar("SELECT id FROM categories WHERE tag = ?")
            .bind(MISC_TAG)
            .fetch_optional(&mut **tx)
            .await?;
        if let Some(id) = misc {
            return Ok((id, false));
        }
        let id = sqlx::query_scalar("INSERT INTO categories (tag, name) VALUES (?, 'Miscellaneous') RETURNING id")
            .bind(MISC_TAG)
            .fetch_one(&mut **tx)
            .await?;
        return Ok((id, true));
    };

    let by_name: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM categories WHERE lower(trim(name)) = lower(trim(?))",
    )
    .bind(name)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(id) = by_name {
        return Ok((id, false));
    }

    let id = sqlx::query_scalar("INSERT INTO categories (tag, name) VALUES (?, ?) RETURNING id")
        .bind(letter.to_ascii_uppercase())
        .bind(name)
        .fetch_one(&mut **tx)
        .await?;
    Ok((id, true))
}

/// The same description in the same category is treated as the same work.
async fn insert_work(
    tx: &mut Tx<'_>,
    category_id: i64,
    description: &str,
) -> Result<Outcome, sqlx::Error> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM works
         WHERE category_id = ? AND lower(trim(description)) = lower(trim(?)))",
    )
    .bind(category_id)
    .bind(description)
    .fetch_one(&mut **tx)
    .await?;
    if exists {
        return Ok(Outcome::Exists);
    }

    sqlx::query("INSERT INTO works (description, category_id) VALUES (?, ?)")
        .bind(description)
        .bind(category_id)
        .execute(&mut **tx)
        .await?;
    Ok(Outcome::Inserted)
}
