-- Links a baptism to the person who was baptized.
--
-- person_id points at persons (a head, spouse or child of a household).
-- It is NULL for someone who isn't a member. Each person has at most one
-- baptism, which is how the Baptisms screen knows who has not been
-- baptized yet. If the person is deleted the baptism is kept, unlinked.
--
-- family_id stays as it is: for a linked baptism it is the person's
-- household; for an unlinked one it may name a household that isn't in
-- Eusebius yet (from an Alpha 5 import), or be NULL.

ALTER TABLE baptisms ADD COLUMN person_id INTEGER
    REFERENCES persons(id) ON DELETE SET NULL;

-- Link existing baptisms to the person with the same family ID and name.
-- If one family has several baptisms with the same name, only the first
-- is linked, so no person ends up with two. (Same statement as
-- LINK_BAPTISMS in src-tauri/src/cmd/db/baptism.rs, which repeats this
-- after every import.)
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
  );

CREATE UNIQUE INDEX IF NOT EXISTS idx_baptisms_person_id
ON baptisms (person_id) WHERE person_id IS NOT NULL;
