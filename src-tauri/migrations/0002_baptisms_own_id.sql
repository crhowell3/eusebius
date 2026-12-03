-- Baptisms get their own ID instead of being keyed by family ID.
--
-- Before: family_id was the primary key, so a family could have only one
-- baptism and every baptism needed a family ID.
-- After: several baptisms per family, and baptisms of non-members with no
-- family ID at all. family_id is an optional link to a household: when it
-- matches families.family_id the baptism belongs to that household. It
-- isn't a foreign key on purpose, so a baptism can name a household that
-- hasn't been entered (or imported) yet, and deleting a household keeps
-- its baptism history.
--
-- SQLite can't change a table's primary key in place, so the table is
-- rebuilt and every existing row copied across.

CREATE TABLE baptisms_new (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    family_id       TEXT,
    last_name       TEXT NOT NULL,
    first_name      TEXT NOT NULL,
    date_baptized   TEXT NOT NULL,
    witness         TEXT NOT NULL DEFAULT '',
    location        TEXT NOT NULL DEFAULT ''
);

INSERT INTO baptisms_new (family_id, last_name, first_name, date_baptized, witness, location)
SELECT NULLIF(TRIM(family_id), ''), last_name, first_name, date_baptized, witness, location
FROM baptisms
ORDER BY rowid;

DROP TABLE baptisms;

ALTER TABLE baptisms_new RENAME TO baptisms;

CREATE INDEX IF NOT EXISTS idx_baptisms_family_id ON baptisms(family_id);
