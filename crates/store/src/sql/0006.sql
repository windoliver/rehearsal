-- Migration 6: masking (#147). Guarantee 1 reads "append-only, except erasure".
-- Masking a credential is erasure of part of a record: the credential in its text goes,
-- a fixed marker takes its place, and the row stays. Ingest masks a record before it is
-- stored; records stored before it did are masked in place, the one update besides
-- erasure the observed log allows: the text fields and the content key change, the
-- count of credentials masked in the record rises, its text holds the marker, and
-- everything else is as it was.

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
          AND instr(NEW.fields, '[masked credential]') > 0
          AND json_type(NEW.fields, '$.credentials_masked') IN ('integer', 'real')
          AND json_extract(NEW.fields, '$.credentials_masked')
              > coalesce(json_extract(OLD.fields, '$.credentials_masked'), 0)))), 0)
BEGIN SELECT RAISE(ABORT, 'observed rows are append-only: the changes allowed are erasure, which removes the content and keeps the row, and masking, which puts a marker in place of a credential'); END;
