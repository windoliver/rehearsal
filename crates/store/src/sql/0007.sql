-- Migration 7: masking, and nothing looser (#147, sentence 6). Migration 6 let a masking
-- update through once the marker was somewhere in the fields, so any other field, and the
-- content key, could change with it. Now each field that changes is text that holds the
-- marker, and is not where the record came from; none goes, and none is added but the
-- count. The content key stays, takes the marker, or is given up to the record that
-- holds it. Erasure is as it was.

DROP TRIGGER observed_append_only;
CREATE TRIGGER observed_append_only BEFORE UPDATE ON observed
-- A condition SQLite reads as NULL (a count that is not there) refuses the change too.
WHEN NOT coalesce((NEW.seq = OLD.seq AND NEW.id = OLD.id AND NEW.type = OLD.type
    AND NEW.at = OLD.at AND NEW.recorded_at = OLD.recorded_at
    AND NEW.supersedes IS OLD.supersedes AND NEW.deleted = OLD.deleted
    AND OLD.erased = 0
    AND ((NEW.erased = 1
          AND NEW.entities = '[]' AND NEW.fields = '{}' AND NEW.content_key IS NULL)
      OR (NEW.erased = 0 AND NEW.entities = OLD.entities
          AND (NEW.content_key IS OLD.content_key OR NEW.content_key IS NULL
              OR (OLD.content_key IS NOT NULL
                  AND instr(NEW.content_key, '[masked credential]') > 0))
          AND json_type(NEW.fields, '$.credentials_masked') IN ('integer', 'real')
          AND json_extract(NEW.fields, '$.credentials_masked')
              > coalesce(json_extract(OLD.fields, '$.credentials_masked'), 0)
          -- Some text changed.
          AND EXISTS (SELECT 1 FROM json_each(OLD.fields) o JOIN json_each(NEW.fields) n
              ON n.key = o.key
              WHERE o.key <> 'credentials_masked' AND n.value IS NOT o.value)
          -- No field went, or changed in any other way.
          AND NOT EXISTS (SELECT 1 FROM json_each(OLD.fields) o
              LEFT JOIN json_each(NEW.fields) n ON n.key = o.key
              WHERE o.key <> 'credentials_masked' AND NOT (n.type IS o.type
                  AND (n.value IS o.value
                      OR (o.type = 'text' AND o.key NOT IN ('seen_via', 'raw_ref')
                          AND instr(n.value, '[masked credential]') > 0))))
          -- None was added but the count.
          AND NOT EXISTS (SELECT 1 FROM json_each(NEW.fields) n
              WHERE n.key <> 'credentials_masked'
              AND n.key NOT IN (SELECT o.key FROM json_each(OLD.fields) o))))), 0)
BEGIN SELECT RAISE(ABORT, 'observed rows are append-only: the changes allowed are erasure, which removes the content and keeps the row, and masking, which puts a marker in place of a credential'); END;
