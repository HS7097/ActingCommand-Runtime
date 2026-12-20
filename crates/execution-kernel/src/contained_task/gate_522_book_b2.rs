// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 BOOK-B2 (the owner's plan for v1.0.0; the coordinator's rulings of 12-20;
// `contracts/resource-readings.md`, "Bookings"), the kernel's half: admission refuses what the
// declaration gate refuses, by the same rule; a run tells the host each confirmation of an
// operation a booking counts, on the frame its step finished on, and nothing for a booking of the
// run; a reading package and a host-scheduled run book nothing. The device, the pack and the
// pages are the parent file's; the keys and ids are made up.

use super::*;

// The page-graph task of one tap `buy` from `home` to `terminal` (outcome `done`), with
// `bookings`, `marks` and no adjustment.
fn booking_task(bookings: Value, marks: Vec<Value>) -> Value {
    let mut task = buy_task(json!([]), marks);
    let object = task.as_object_mut().expect("task");
    object.remove("resource_adjustments");
    object.insert("resource_bookings".to_owned(), bookings);
    task
}

fn per_buy(id: &str, key: &str) -> Value {
    json!({"id": id, "fact_key": key, "direction": "consume", "amount": 30,
           "per": {"operation_id": "buy"}, "on_outcomes": ["done"], "max_runs": 8})
}

fn per_run(id: &str, key: &str) -> Value {
    json!({"id": id, "fact_key": key, "direction": "gain", "amount": 5, "per": "run",
           "on_outcomes": ["done"], "max_runs": 4})
}

// Admission's own check of the task's bookings, as `TaskProgram::validate` makes it.
fn admission(task: Value) -> Result<(), (String, Option<String>)> {
    let program: TaskProgram = serde_json::from_value(task).expect("task program");
    program.validate_bookings().map_err(|error| {
        (
            error.code().as_str().to_owned(),
            error.detail().map(str::to_owned),
        )
    })
}

// Each refusal of the declaration table is the gate's at its pointer and admission's with the
// detail that names the entry and its member, or its rule, by the one shared rule; a package the
// gate admits is admitted by admission's check too.
#[test]
fn book_b2_k1_admission_refuses_what_the_gate_refuses() {
    let valid = booking_task(
        json!([
            per_buy("spent", "resource.k1"),
            per_run("claimed", "resource.k2")
        ]),
        Vec::new(),
    );
    let admitted = admit(valid.clone()).expect("the gate admits the bookings");
    assert!(admitted.has_resource_bookings());
    assert_eq!(admitted.resource_bookings().len(), 2);
    assert_eq!(admission(valid), Ok(()));

    let invalid = ExecutionKernelCode::ContainedTaskResourceReadingInvalid
        .code()
        .as_str()
        .to_owned();
    let with = |member: &str, value: Value| {
        let mut booking = per_buy("spent", "resource.k1");
        booking[member] = value;
        booking_task(json!([booking]), Vec::new())
    };
    let cases = [
        (
            with("fact_key", json!("session.k1")),
            "/resource_bookings/0/fact_key",
            "spent:fact_key",
        ),
        (
            with("amount", json!(0)),
            "/resource_bookings/0/amount",
            "spent:amount",
        ),
        (
            with("per", json!({"operation_id": "missing"})),
            "/resource_bookings/0/per/operation_id",
            "spent:per/operation_id",
        ),
        (
            with("on_outcomes", json!(["unknown"])),
            "/resource_bookings/0/on_outcomes/0",
            "spent:on_outcomes/0",
        ),
        (
            with("max_runs", json!(1_001)),
            "/resource_bookings/0/max_runs",
            "spent:max_runs",
        ),
        (
            booking_task(
                json!([
                    per_buy("spent", "resource.k1"),
                    per_buy("again", "resource.k1")
                ]),
                Vec::new(),
            ),
            "/resource_bookings/1/fact_key",
            "again:booking_key_duplicate",
        ),
        (
            {
                let mut task = buy_task(json!([gain("gained", "resource.k1")]), Vec::new());
                task["resource_bookings"] = json!([per_buy("spent", "resource.k1")]);
                task
            },
            "/resource_bookings/0/per/operation_id",
            "spent:booking_adjustment_overlap",
        ),
        (
            {
                let mut task = booking_task(json!([per_buy("k1", "resource.k1")]), Vec::new());
                task["resource_readings"] = json!([mark("k1", "terminal")]);
                task
            },
            "/resource_bookings/0/id",
            "k1:id",
        ),
    ];
    for (task, pointer, detail) in cases {
        assert_eq!(
            refused_at(admit(task.clone())),
            (
                pointer.to_owned(),
                format!("{:?}", ResourceDeclarationReason::InvalidValue)
            ),
            "{task}"
        );
        assert_eq!(
            admission(task.clone()),
            Err((invalid.clone(), Some(detail.to_owned()))),
            "{task}"
        );
    }
    // A task schema before 0.9 and a task without an outcome, refused alike.
    let mut older = booking_task(json!([per_buy("spent", "resource.k1")]), Vec::new());
    older["schema_version"] = json!("0.8");
    assert_eq!(
        admission(older),
        Err((invalid.clone(), Some("resource_bookings".to_owned())))
    );
    let mut unmapped = booking_task(json!([per_buy("spent", "resource.k1")]), Vec::new());
    unmapped
        .as_object_mut()
        .expect("task")
        .remove("scheduling_outcome");
    assert_eq!(
        admission(unmapped),
        Err((invalid, Some("scheduling_outcome".to_owned())))
    );
}

// A run that confirms `buy` tells the host once, on the frame its step finished on, right after
// its `StepFinished` and before `Finalizing`, without a reading or an adjustment of its own; a
// booking of the run tells nothing during the run. A reading package that books is no reader
// (`bookings`), a host-scheduled run takes no package that books, and neither does a layer (a
// prerequisite, a return-home or an entry recovery package; ruling 7).
#[test]
fn book_b2_k2_a_run_tells_each_confirmation_of_a_counted_operation() {
    let task = prepared(
        control("navigable_route", None),
        booking_task(
            json!([
                per_buy("spent", "resource.k1"),
                per_run("claimed", "resource.k2")
            ]),
            Vec::new(),
        ),
    );
    let mut device = Device::new(screen("home", 1, 0, 0), &[(1, screen("terminal", 1, 3, 4))]);
    match task.run(&mut device) {
        Ok(outcome) if outcome.outcome == TaskOutcome::Success => {}
        other => panic!("expected a successful run, got {other:?}"),
    }
    let Some(confirmed_at) = device.frames_of("terminal").first().copied() else {
        panic!("no terminal frame: {:?}", device.shown);
    };
    let booked = device
        .traces
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::ResourceBookingConfirmed {
                captured_at,
                operation_label,
            } => Some((*captured_at, operation_label.clone())),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(booked, vec![(confirmed_at, "buy".to_owned())]);
    let finished = device
        .position(|trace| {
            matches!(trace, ContainedTaskTrace::StepFinished { operation_label, .. }
                if operation_label == "buy")
        })
        .expect("the step finished");
    let confirmed = device
        .position(|trace| matches!(trace, ContainedTaskTrace::ResourceBookingConfirmed { .. }))
        .expect("the confirmation was told");
    let finalizing = device
        .position(|trace| matches!(trace, ContainedTaskTrace::Finalizing { .. }))
        .expect("the run finalized");
    assert!(finished < confirmed && confirmed < finalizing);
    assert!(device.confirmations().is_empty(), "no adjustment confirmed");
    assert!(device.adjustment_evaluations.is_empty(), "nothing read");

    // A booking of the run alone tells nothing during the run.
    let run_only = prepared(
        control("navigable_route", None),
        booking_task(json!([per_run("claimed", "resource.k2")]), Vec::new()),
    );
    let mut device = Device::new(screen("home", 1, 0, 0), &[(1, screen("terminal", 1, 3, 4))]);
    match run_only.run(&mut device) {
        Ok(outcome) if outcome.outcome == TaskOutcome::Success => {}
        other => panic!("expected a successful run, got {other:?}"),
    }
    assert!(
        device
            .traces
            .iter()
            .all(|trace| !matches!(trace, ContainedTaskTrace::ResourceBookingConfirmed { .. }))
    );

    // A package that books is no reader, no host-scheduled run and (the coordinator's rulings of
    // 12-20, ruling 7) no layer: no prerequisite, return-home or entry recovery package.
    let reader = prepared(
        control("navigable_route", None),
        booking_task(
            json!([per_run("claimed", "resource.k2")]),
            vec![mark("k1", "terminal")],
        ),
    );
    assert_eq!(
        reader.recognition_incompatibility(),
        Some(actingcommand_contract::ReaderProblem::Bookings)
    );
    assert_eq!(
        run_only.startup_incompatibility(),
        Some("resource_bookings")
    );
    assert_eq!(
        run_only.prerequisite_incompatibility(),
        Some("resource_bookings")
    );
    assert!(!run_only.is_prerequisite_compatible());
}
