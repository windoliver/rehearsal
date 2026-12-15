-- Migration 7: the latest cursor of each source, found in one pass. The view asked for
-- the last cursor of the source once per cursor, so reading it whole took time in the
-- square of the cursors, and an import keeps one per message. Same columns, same rows.
-- The source comes from the grouping, so a read of one source walks only its cursors.

DROP VIEW watermarks;
CREATE VIEW watermarks AS
    SELECT latest.source, c.position, c.watermark, c.recorded_at
    FROM (SELECT source, max(seq) AS seq FROM cursors GROUP BY source) latest
    JOIN cursors c ON c.seq = latest.seq;
