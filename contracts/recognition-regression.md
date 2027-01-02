# Frame-replay recognition regression

Workflow #331 RSU-1 (additions-v012 §1.5b row RSU-1; forced-compromises mapping T-01).

`actinglab --json recognition-regression --state-root <Runtime state root> --evidence <file> [--evidence <file> ...] (--package <path> | --zip <published .zip>)`
replays the frames a run's ledger kept with the recognition of a new package, or a new version
of one. It compares each frame with the run's original record.

It is an offline package tool (option one), like `replay`. It opens the state root's ledger and
artifact store read-only, connects to no Runtime, touches no device and writes nothing. It is
not wired into any repository's CI. Whether it becomes a required gate is an open policy
question (additions-v012 question 5).

Opening the ledger has SQLite check the whole database file and keeps every record in memory. Since
0.12.205 (#285 S2) a state root whose database file and write-ahead log are longer than 4 GiB together
is refused before it is opened ([runtime-database.md](runtime-database.md), "A read of the whole
file"), and no switch asks for it all the same. For a run such a root holds, write the frames its
evidence names with the Lab's `material <ref> --out <directory>` and read a target on each with
`recognize --scene`; the evidence's steps hold what the run recorded.

## Input

- `--evidence` is the run's evidence: the answer of the Lab's `run evidence` or MCP
  `ac_run_evidence` (Workflow #389 MCP-6), saved unchanged. Several pages of one run may be given,
  one `--evidence` each; pages of different runs are refused.
- Only these members are read: `request_id`, and each step's `step_index` and `frames[].ref`.
  Every other member is ignored, including the CLI line's `outcome`.
- A frame that several steps reference is replayed once, with every step that names it.
- Each reference (`<sequence>:<event_id>:<artifact_id>`) must name a verified capture frame of
  the run's request in the ledger of `--state-root`. Otherwise the command fails with
  `recognition_regression_frame_unknown`.
- The package is read by its path, as the other offline commands read it. Its recognition pack
  gives the targets.

## The original record

A frame's original record is the last recognition fact (`task.recognition_completed`) that the
run recorded on that frame: each target with whether it passed.

A frame is listed, but not compared, in these cases:
- the run recorded no recognition on it (`no_original_record`);
- the retention rules removed its material (`material_missing`, Workflow #375);
- since 0.12.206 (Workflow #285; [ledger-observer.md](ledger-observer.md) §11.12), the recognition the
  run recorded on it was taken out of the ledger because its look-back is over
  (`original_record_reclaimed`), or it is not known whether there was one (`original_record_not_known`).

Before it says of any frame that the run recorded none, the command asks the state root what was
reclaimed of the run. Where no recognition of it was, that is so. Where some was, or that could not be
read, a frame without a recognition is told by what is left:

| The frame's file | The run's capture summary | `status` |
|---|---|---|
| there, in `artifacts` or `kept`: a reclaiming takes no record that names it | whatever it says | `no_original_record` |
| gone | the run began no recognition on it | `no_original_record` |
| gone | the run began one on it | `original_record_reclaimed`, or `original_record_not_known` where what was reclaimed could not be read |
| gone | there is none, or the frame is the last of a run that did not succeed, which may have ended before that recognition had a result | `original_record_not_known` |

Where it cannot be told whether the file is there, only a summary that says that no recognition was begun
decides it; else it is `original_record_not_known`. The summary does not say how a recognition ended: one
that failed within the run, which then recognized another frame, is taken for one whose record was taken
out once the frame's file is gone.

## Comparison

Each target of a frame's original record is evaluated on that frame with the package:

- `compared`: the result has `matched` (whether it passed now), `agrees` (whether that equals
  the original record) and, when its kind has one, `score`:
  - a template: `score_milli` and `threshold_milli`;
  - a colour: `distance_milli` and `max_distance_milli`;
  - a colour share: `share_milli` and `min_milli`;
  - an OCR read: `confidence_milli`;
  - a classifier: the selected `score_milli`.
- `absent`: the package declares no target of that id.
- `failed`: the evaluation failed. `failure` holds the error.

Without an OCR model, a comparison that reaches an OCR target is refused with
`lab_ocr_unavailable` before any frame is evaluated.

## Output

- `frames`: every referenced frame, in the evidence's order, with its `ref`, `steps`,
  `frame_id`, `status` (`compared`, `material_missing`, `no_original_record`,
  `original_record_reclaimed`, `original_record_not_known`) and its `targets`.
- `targets`: one tally per target id. A tally has:
  - `frames`: the frames whose original record names the target;
  - `compared`, `absent`, `failed`;
  - `original_hits` and `hits`;
  - `lost` (passed in the original record, not now) and `gained` (the reverse);
  - `disagreements`, which is `lost` plus `gained`;
  - `error_rate_milli`: the disagreements per mille of the frames compared, rounded down; `null`
    when none was compared.
- `summary`: the same counts over every target entry, with `records` in place of `frames`.
  It also has `frames_referenced`, `frames_replayed`, `frames_material_missing` and
  `frames_without_original_record`; and, each only where there is such a frame,
  `frames_original_record_reclaimed` and `frames_original_record_not_known`, which are not among the
  frames without one.
- `reclaimed`, only where the command asked what was reclaimed of the run and there is something to say:
  as `run show` has it, which class of the run's records, how many and when, or `unread_code`, the code
  of why it is not known. The answer about a run nothing was reclaimed of is as before.
- `mode` is `offline_recognition_regression`, with `executed: false`. The output also carries
  `request_id`, the package's `package_id`, the `ocr` status and
  `production_global_ledger_written: false`.

The command reports and decides nothing. It exits 0 whenever the comparison was made, whatever
the error rate.

## Errors

The command fails, and compares nothing, in these cases:

| Code | When |
|---|---|
| `recognition_regression_evidence_unreadable` | an evidence file cannot be read |
| `recognition_regression_evidence_invalid` | an evidence file is not a page of a run's evidence, its pages are of different runs, or it names no frame |
| `state_database_whole_read_too_large` | the state root's database files are longer than 4 GiB together (`actual_bytes`, `limit_bytes`); nothing was opened |
| `recognition_regression_ledger_unreadable` | the ledger does not open, is incomplete, or the run's events or an artifact do not read |
| `recognition_regression_frame_unknown` | a reference names no verified capture frame of the run |
| `recognition_regression_frame_invalid` | a referenced frame is not a PNG image, its material does not read for a reason other than its absence, or it does not decode |

The global Runtime, device and execution flags, `--dry-run` included, are refused with
`offline_device_scope_forbidden`.
