-- SPDX-License-Identifier: AGPL-3.0-only
-- Statement D, per chunk of the live store's JSON objects (at most
-- `ledger_observer.frame_query_chunk_frames`), run only while
-- `frame_retention_diagnostic_max_age_days` is set: whether the frame cleaner may remove each
-- object at :now. :diagnostics is a JSON array of artifact ids. An object that is no
-- `diagnostic.json` with an `artifact.verified` row and a run link gives no row (a manifest, a
-- report, a diagnostic without a run, an object this ledger does not know). An object is
-- `confirmed` when a read confirmation names its run (index row `read_confirmed`) in a record after
-- its own `artifact.verified`: by the ledger's order, never by time, because its ingestion time is
-- its run's start and its verified record is written once it is whole, so a confirmation recorded
-- while it was still being written does not count for it. The action of a row: `keep_lab` when its
-- run is in a Lab scope (a Lab record in a request or a correlation of the run, statement L's
-- `lab_runs`) and it is not confirmed; `keep_referenced` when an index row `published_artifact` or
-- `summary_pin` names it, confirmed or not; `keep` while it is younger than :max_age_ms by its
-- ingestion time and not confirmed; `running` while its run has not ended (no terminal, a debug
-- package's any terminal and any other run's semantic one, and no start or takeover after the
-- run's first record: statement L's `rw`, `rx` and `ry`); else `remove`. Integers are ordered-u64
-- (`encode`).
WITH
listed(artifact_id) AS (SELECT value FROM json_each(:diagnostics)),
d AS MATERIALIZED (
  SELECT a.artifact_id, a.run_id, a.created_at_unix_ms AS at,
    EXISTS (SELECT 1 FROM ledger_frame_refs cr
            WHERE cr.target_kind = 'run' AND cr.target_id = a.run_id
              AND cr.pointer = 'read_confirmed' AND cr.sequence > a.sequence) AS confirmed
  FROM listed
  CROSS JOIN ledger_artifacts a INDEXED BY ledger_artifacts_artifact ON a.artifact_id = listed.artifact_id
  CROSS JOIN ledger_events e ON e.sequence = a.sequence
  WHERE a.kind = 'diagnostic.json' AND +e.event_type = 'artifact.verified' AND a.run_id IS NOT NULL
),
-- each run once
runs AS MATERIALIZED (SELECT DISTINCT run_id FROM d),
-- each run's first record, whether it is a debug package's, and its terminals
rx AS MATERIALIZED (
  SELECT x.run_id,
    (SELECT MIN(fl.sequence) FROM ledger_links fl INDEXED BY ledger_links_run
     WHERE fl.run_id = x.run_id) AS first_seq,
    EXISTS (SELECT 1 FROM ledger_links dl INDEXED BY ledger_links_run
            CROSS JOIN ledger_events de ON de.sequence = dl.sequence
            WHERE dl.run_id = x.run_id AND +de.event_type = 'task.requested'
              AND json_extract(CAST(de.canonical_record AS TEXT), '$.payload.payload.data.action')
                  = 'runtime.debug_package') AS debug,
    EXISTS (SELECT 1 FROM ledger_links tl INDEXED BY ledger_links_run
            CROSS JOIN ledger_events te ON te.sequence = tl.sequence
            WHERE tl.run_id = x.run_id
              AND +te.event_type IN ('task.completed', 'task.failed', 'task.cancelled')) AS any_term,
    EXISTS (SELECT 1 FROM ledger_links sl INDEXED BY ledger_links_run
            CROSS JOIN ledger_events sm ON sm.sequence = sl.sequence
            WHERE sl.run_id = x.run_id
              AND +sm.event_type IN ('task.completed', 'task.failed', 'task.cancelled')
              AND json_extract(CAST(sm.canonical_record AS TEXT), '$.payload.payload.kind')
                  = 'semantic') AS sem_term
  FROM runs x
),
-- Lab uses in the scopes of the runs
lab_runs AS MATERIALIZED (
  SELECT x.run_id FROM runs x
  WHERE EXISTS (SELECT 1 FROM ledger_links al INDEXED BY ledger_links_request
                CROSS JOIN ledger_events ae ON ae.sequence = al.sequence
                WHERE al.request_id IN (SELECT rl.request_id FROM ledger_links rl INDEXED BY ledger_links_run
                                        WHERE rl.run_id = x.run_id AND rl.request_id IS NOT NULL)
                  AND (+ae.origin_source = 'lab' OR +ae.event_type = 'lab.request'))
     OR EXISTS (SELECT 1 FROM ledger_links al INDEXED BY ledger_links_correlation
                CROSS JOIN ledger_events ae ON ae.sequence = al.sequence
                WHERE al.correlation_id IN (SELECT rl.correlation_id FROM ledger_links rl INDEXED BY ledger_links_run
                                            WHERE rl.run_id = x.run_id AND rl.correlation_id IS NOT NULL)
                  AND (+ae.origin_source = 'lab' OR +ae.event_type = 'lab.request'))
)
SELECT d.artifact_id, d.at, d.run_id,
  CASE WHEN lr.run_id IS NOT NULL AND NOT d.confirmed THEN 'keep_lab'
       WHEN EXISTS (SELECT 1 FROM ledger_frame_refs xr
                    WHERE xr.target_kind = 'artifact' AND xr.target_id = d.artifact_id
                      AND xr.pointer IN ('summary_pin', 'published_artifact')) THEN 'keep_referenced'
       WHEN d.at + :max_age_ms > :now AND NOT d.confirmed THEN 'keep'
       WHEN (CASE WHEN r.debug THEN r.any_term ELSE r.sem_term END)
         OR (SELECT MIN(ne.sequence) FROM ledger_events ne INDEXED BY ledger_view_index_type_v1
             WHERE ne.event_type IN ('runtime.started', 'runtime.takeover')
               AND ne.sequence > r.first_seq) IS NOT NULL THEN 'remove'
       ELSE 'running' END AS action
FROM d LEFT JOIN rx r ON r.run_id = d.run_id LEFT JOIN lab_runs lr ON lr.run_id = d.run_id
ORDER BY d.artifact_id
