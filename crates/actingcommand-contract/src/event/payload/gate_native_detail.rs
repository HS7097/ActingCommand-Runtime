// SPDX-License-Identifier: AGPL-3.0-only

// NATIVE-DETAIL (the coordinator's ruling of 12-10, N8): a native detail is cleaned where it is
// made (`LifecycleNativeDetail::new`, which `bounded` takes), so what a constructor gives passes
// the check (`LifecycleNativeDetail::validate`) unless it is empty.
// 1. Each secret's word of the table, at the start, in the middle, at the end, in mixed case and
//    twice: the text is what came before the first word, then `[redacted]`, truncated.
// 2. NUL, ESC, BEL, DEL and U+0085, and controls among `\n` `\r` `\t`: each becomes U+FFFD, the
//    three stay; `truncated` as given.
// 3. Texts the check takes today come out byte for byte: the value equals one read back of the
//    same text (its `truncated`, sensitivity and source too).
// 4. The length: 1025 ASCII bytes, a cut inside a character, controls that grow past 1 KiB, a word
//    past the first 1 KiB, a word across that line and one whose placeholder needs room.
// 5. `new` holds a long text to 1 KiB; `bounded("")` is none and `new("")` stays empty.
// 6. Dirty device text makes a backend open report and a lifecycle failure that pass.
// 7. Tripwire: the check refuses each word of the table, read back alone.
// The coordinator's revision of 12-10 (F1, F2):
// 8. A word that control characters split (a NUL inside it, UTF-16 read as UTF-8, a CSI sequence
//    inside it, a coloured word) is found in the text's skeleton: the text goes from where the
//    word's first letter stood, the part before it kept with its controls as U+FFFD.
// 9. Control characters with no word in the skeleton: replaced, nothing dropped.
// 10. The word first in the text, not the one first in the table, is where the text goes.

use super::*;

const REFUSED: &str = "invalid_lifecycle_native_detail";
const PLACEHOLDER: &str = "[redacted]";
const LIMIT: usize = 1_024;
/// What follows a secret's word in the texts: none of it may be kept.
const SECRET_VALUE: &str = "s3cr3t-value";

/// `text` as a record holds it, read back: no constructor cleaned it.
fn read_back(text: &str, truncated: bool) -> LifecycleNativeDetail {
    serde_json::from_value(serde_json::json!({
        "text": text,
        "truncated": truncated,
        "declared_sensitivity": "sensitive"
    }))
    .expect("a native detail as a record holds it")
}

/// The code of the check's refusal of `detail`, `None` when it takes it.
fn refusal(detail: &LifecycleNativeDetail) -> Option<String> {
    detail
        .validate()
        .err()
        .map(|error| error.code().as_str().to_owned())
}

/// Every `raw_text` of `outcome` and of its links, depth first.
fn raw_texts(outcome: &Outcome, texts: &mut Vec<String>) {
    if let Some(text) = outcome
        .value("raw_text")
        .and_then(serde_json::Value::as_str)
    {
        texts.push(text.to_owned());
    }
    for link in outcome.causes() {
        raw_texts(link.outcome(), texts);
    }
}

/// `text`, ASCII, as its UTF-16LE bytes read as UTF-8: a NUL after each letter.
fn utf16_read_as_utf8(text: &str) -> String {
    text.chars().flat_map(|letter| [letter, '\u{0}']).collect()
}

/// `marker` with every other letter upper case (`ToKeN=`).
fn mixed_case(marker: &str) -> String {
    marker
        .chars()
        .enumerate()
        .map(|(at, letter)| {
            if at % 2 == 0 {
                letter.to_ascii_uppercase()
            } else {
                letter
            }
        })
        .collect()
}

#[test]
fn nd_1_a_secret_word_drops_the_text_from_its_start_and_leaves_the_placeholder() {
    for marker in NATIVE_DETAIL_SECRET_MARKERS {
        let mixed = mixed_case(marker);
        let cases = [
            (format!("{marker}{SECRET_VALUE}"), String::new()),
            (
                format!("adb said {marker}{SECRET_VALUE} and more"),
                "adb said ".to_owned(),
            ),
            (format!("adb said {marker}"), "adb said ".to_owned()),
            (
                format!("header {mixed}{SECRET_VALUE}"),
                "header ".to_owned(),
            ),
            (
                format!("first {marker}{SECRET_VALUE} then {marker}two"),
                "first ".to_owned(),
            ),
        ];
        for (text, before) in cases {
            let detail = LifecycleNativeDetail::new(text.as_str(), false);
            assert_eq!(refusal(&detail), None, "{text:?}");
            assert_eq!(detail.text(), format!("{before}{PLACEHOLDER}"), "{text:?}");
            assert!(detail.truncated(), "{text:?}");
            assert!(!detail.text().contains(SECRET_VALUE), "{text:?}");
            assert!(
                !detail.text().to_ascii_lowercase().contains(marker),
                "{text:?}"
            );
        }
    }
}

#[test]
fn nd_2_a_control_character_becomes_the_replacement_character() {
    for control in ['\u{0}', '\u{1b}', '\u{7}', '\u{7f}', '\u{85}'] {
        let text = format!("before{control}after");
        for truncated in [false, true] {
            let detail = LifecycleNativeDetail::new(text.as_str(), truncated);
            assert_eq!(refusal(&detail), None, "{text:?}");
            assert_eq!(detail.text(), "before\u{fffd}after", "{text:?}");
            assert_eq!(detail.truncated(), truncated, "{text:?}");
        }
    }
    let detail = LifecycleNativeDetail::new("line\none\r\n\tcol\u{1b}[31mred\u{0}end\t", false);
    assert_eq!(refusal(&detail), None);
    assert_eq!(
        detail.text(),
        "line\none\r\n\tcol\u{fffd}[31mred\u{fffd}end\t"
    );
    assert!(!detail.truncated());
}

#[test]
fn nd_3_a_text_the_check_takes_is_kept_byte_for_byte() {
    let texts = [
        "device offline".to_owned(),
        "设备离线，连接被拒绝".to_owned(),
        "デバイスが応答しません".to_owned(),
        "first line\nsecond line\r\n\tindented".to_owned(),
        "a".repeat(LIMIT),
        format!("{}a", "雪".repeat(341)),
        "the \"token\" was not accepted".to_owned(),
        "tokens expired".to_owned(),
        "the secretary asked for a password reset".to_owned(),
        "token = spaced".to_owned(),
        "authorization failed".to_owned(),
        "no bearer".to_owned(),
    ];
    for text in texts {
        let before = read_back(&text, false);
        assert_eq!(refusal(&before), None, "the check takes {text:?} today");
        for truncated in [false, true] {
            assert_eq!(
                LifecycleNativeDetail::new(text.as_str(), truncated),
                read_back(&text, truncated),
                "{text:?}"
            );
        }
        assert_eq!(
            LifecycleNativeDetail::bounded(&text),
            Some(before),
            "{text:?}"
        );
    }
}

#[test]
fn nd_4_the_text_ends_within_one_kib_on_a_character_boundary() {
    // 1025 ASCII bytes: the last one goes.
    let detail = LifecycleNativeDetail::new("a".repeat(LIMIT + 1), false);
    assert_eq!(detail.text(), "a".repeat(LIMIT));
    assert!(detail.truncated());
    assert_eq!(refusal(&detail), None);
    // The line falls inside a three-byte character: the whole character goes.
    let detail = LifecycleNativeDetail::new(format!("{}雪", "a".repeat(LIMIT - 1)), false);
    assert_eq!(detail.text(), "a".repeat(LIMIT - 1));
    assert!(detail.truncated());
    assert_eq!(refusal(&detail), None);
    // 400 ESC bytes grow to 1200 as U+FFFD: 341 of them are kept.
    let detail = LifecycleNativeDetail::new("\u{1b}".repeat(400), false);
    assert_eq!(detail.text(), "\u{fffd}".repeat(341));
    assert!(detail.truncated());
    assert_eq!(refusal(&detail), None);
    // A word past the first 1 KiB goes with the rest: no word, no placeholder.
    let past = format!("{}token={SECRET_VALUE}", "a".repeat(LIMIT + 76));
    for detail in [
        LifecycleNativeDetail::new(past.as_str(), false),
        LifecycleNativeDetail::bounded(&past).expect("a text"),
    ] {
        assert_eq!(detail.text(), "a".repeat(LIMIT));
        assert!(detail.truncated());
        assert_eq!(refusal(&detail), None);
    }
    // A word across the 1 KiB line is cut by the length as before: what is left of it is no
    // word, nothing after it is kept, and the value is the one the check took before.
    let across = format!("{}token={SECRET_VALUE}", "a".repeat(LIMIT - 4));
    let detail = LifecycleNativeDetail::new(across.as_str(), false);
    assert_eq!(
        detail,
        read_back(&format!("{}toke", "a".repeat(LIMIT - 4)), true)
    );
    assert_eq!(refusal(&detail), None);
    assert_eq!(LifecycleNativeDetail::bounded(&across), Some(detail));
    // A whole word just inside the line: the placeholder stays whole, what is before it gives way.
    let inside = format!("{}token={SECRET_VALUE}", "a".repeat(LIMIT - 9));
    let detail = LifecycleNativeDetail::new(inside.as_str(), false);
    assert_eq!(
        detail.text(),
        format!("{}{PLACEHOLDER}", "a".repeat(LIMIT - PLACEHOLDER.len()))
    );
    assert_eq!(detail.text().len(), LIMIT);
    assert!(detail.truncated());
    assert_eq!(refusal(&detail), None);
}

#[test]
fn nd_5_new_holds_a_long_text_to_one_kib_and_an_empty_text_stays_empty() {
    let detail = LifecycleNativeDetail::new("x".repeat(4 * LIMIT), false);
    assert_eq!(detail.text(), "x".repeat(LIMIT));
    assert!(detail.truncated());
    assert_eq!(refusal(&detail), None);
    assert_eq!(LifecycleNativeDetail::bounded(""), None);
    // N6: no placeholder is made up for an empty text; the check refuses it as before.
    let empty = LifecycleNativeDetail::new("", false);
    assert_eq!(empty.text(), "");
    assert!(!empty.truncated());
    assert_eq!(refusal(&empty).as_deref(), Some(REFUSED));
}

#[test]
fn nd_6_dirty_device_text_makes_records_that_pass_the_check() {
    let control = "open failed\u{1b}[0m\u{0}";
    let secret = format!("connect refused; Authorization: Bearer {SECRET_VALUE}");
    let bounded = |text: &str| LifecycleNativeDetail::bounded(text).expect("a device text");
    // A backend open report: an attempt's error, the screen size string and the warnings.
    let mut report = crate::BackendOpenReport::unobserved(crate::BackendOpenEntry::Capture);
    report.session_generation = 1;
    report.source = crate::BackendOpenSource::Native;
    report.requested = "adb_screencap".to_owned();
    report.status = crate::BackendObservationStatus::Failed;
    report.connection = crate::BackendObservationStatus::Failed;
    report.screen_size = Some(bounded("1080x1920\u{7}"));
    report.warnings = vec![bounded(control), bounded(secret.as_str())];
    report.push_attempt(crate::BackendOpenAttempt {
        backend: "adb_screencap".to_owned(),
        stage: crate::BackendOpenStage::Connect,
        status: crate::BackendObservationStatus::Failed,
        elapsed_ms: Some(12),
        detail: Some(bounded(secret.as_str())),
        input_parameters: None,
    });
    report
        .validate()
        .expect("the backend open report passes the check");
    assert_eq!(
        report.screen_size.as_ref().map(LifecycleNativeDetail::text),
        Some("1080x1920\u{fffd}")
    );
    let wire = serde_json::to_string(&report).expect("the report's wire form");
    assert!(!wire.contains(SECRET_VALUE));
    // A lifecycle failure with its native text, its cause's two and its cleanup's.
    let epoch = *crate::IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport();
    let failure = Outcome::new(crate::RuntimeErrorCode::BackendOperationFailed)
        .operation(crate::codes::ContractLocation::ControlInstance);
    let draft = RuntimeLifecycleFailureDraft::new(epoch, "runtime_host", failure)
        .with_native_detail(Some(LifecycleNativeDetail::new(secret.as_str(), false)))
        .with_cause(Some(
            LifecycleCauseDraft::new(
                LifecycleFailurePhase::Reset,
                "maatouch",
                crate::RuntimeErrorCode::CaptureFailed,
                CleanupCauseSeverity::Transient,
            )
            .with_native_detail(LifecycleNativeDetail::new(control, false))
            .with_last_native_detail(Some(LifecycleNativeDetail::new(secret.as_str(), false))),
        ))
        .with_cleanup_cause(Some(
            CleanupCauseDraft::new(
                crate::RuntimeErrorCode::BackendOpenFailed,
                CleanupCauseSeverity::Fatal,
                None,
            )
            .with_native_detail(Some(LifecycleNativeDetail::new(control, false))),
        ));
    let (_, outcome) = draft
        .sanitize()
        .expect("the lifecycle failure passes the check");
    let mut texts = Vec::new();
    raw_texts(&outcome, &mut texts);
    texts.sort();
    let cleaned_secret = format!("connect refused; {PLACEHOLDER}");
    let cleaned_control = "open failed\u{fffd}[0m\u{fffd}";
    assert_eq!(
        texts,
        [
            cleaned_secret.as_str(),
            cleaned_secret.as_str(),
            cleaned_control,
            cleaned_control
        ]
    );
}

#[test]
fn nd_7_the_check_refuses_each_word_of_the_table_the_cleaning_reads() {
    for marker in NATIVE_DETAIL_SECRET_MARKERS {
        assert_eq!(
            refusal(&read_back(marker, false)).as_deref(),
            Some(REFUSED),
            "{marker:?}"
        );
        assert_eq!(
            refusal(&read_back(&mixed_case(marker), false)).as_deref(),
            Some(REFUSED),
            "{marker:?}"
        );
        assert_eq!(
            LifecycleNativeDetail::new(marker, false).text(),
            PLACEHOLDER
        );
    }
}

#[test]
fn nd_8_a_word_split_by_control_characters_drops_the_text_from_its_first_letter() {
    // Each text and what stood before the word's first letter, cleaned: the value is that and the
    // placeholder, so nothing from the word on is kept.
    let cases = [
        // A NUL inside the word.
        ("to\u{0}ken:abc".to_owned(), String::new()),
        // UTF-16 read as UTF-8: a NUL after each letter, with and without a part before the word.
        (utf16_read_as_utf8("token: abc"), String::new()),
        (
            utf16_read_as_utf8("error token: abc"),
            utf16_read_as_utf8("error ").replace('\u{0}', "\u{fffd}"),
        ),
        // A CSI sequence inside the word.
        ("tok\u{1b}[1men: abc".to_owned(), String::new()),
        // A coloured word: the part before it stays, its ESC as U+FFFD.
        (
            "\u{1b}[31mtoken\u{1b}[0m: abc".to_owned(),
            "\u{fffd}[31m".to_owned(),
        ),
        // A sequence whose final byte is the word's first letter: the word still stands in the
        // text itself, where it is found as the check finds it.
        ("\u{1b}[token: abc".to_owned(), "\u{fffd}[".to_owned()),
    ];
    for (text, before) in cases {
        let detail = LifecycleNativeDetail::new(text.as_str(), false);
        assert_eq!(refusal(&detail), None, "{text:?}");
        assert_eq!(detail.text(), format!("{before}{PLACEHOLDER}"), "{text:?}");
        assert!(detail.truncated(), "{text:?}");
    }
}

#[test]
fn nd_9_control_characters_with_no_word_in_the_skeleton_drop_nothing() {
    let cases = [
        (
            "tok\u{1b}[1men expired".to_owned(),
            "tok\u{fffd}[1men expired".to_owned(),
        ),
        (
            "\u{1b}[31mtokens\u{1b}[0m: none".to_owned(),
            "\u{fffd}[31mtokens\u{fffd}[0m: none".to_owned(),
        ),
        (
            "bear\u{0}er\u{7}".to_owned(),
            "bear\u{fffd}er\u{fffd}".to_owned(),
        ),
        (
            utf16_read_as_utf8("password reset"),
            utf16_read_as_utf8("password reset").replace('\u{0}', "\u{fffd}"),
        ),
    ];
    for (text, cleaned) in cases {
        for truncated in [false, true] {
            let detail = LifecycleNativeDetail::new(text.as_str(), truncated);
            assert_eq!(refusal(&detail), None, "{text:?}");
            assert_eq!(detail.text(), cleaned, "{text:?}");
            assert_eq!(detail.truncated(), truncated, "{text:?}");
        }
    }
}

#[test]
fn nd_10_the_text_goes_from_the_word_first_in_it_not_the_one_first_in_the_table() {
    let rank = |word: &str| {
        NATIVE_DETAIL_SECRET_MARKERS
            .iter()
            .position(|&marker| marker == word)
            .expect("a word of the table")
    };
    assert!(rank("bearer ") > rank("authorization:"));
    for text in [
        "x bearer A then authorization: B",
        // The earlier word split by a NUL: found in the skeleton only, it is still the earlier.
        "x bea\u{0}rer A then authorization: B",
    ] {
        let detail = LifecycleNativeDetail::new(text, false);
        assert_eq!(refusal(&detail), None, "{text:?}");
        assert_eq!(detail.text(), format!("x {PLACEHOLDER}"), "{text:?}");
        assert!(detail.truncated(), "{text:?}");
    }
}
