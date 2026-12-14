// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-V (`contracts/runtime-config.md`, "Template variants";
//! `contracts/package-reference.md`, "Template variants"; the coordinator's rulings of 12-06): an
//! instance's template variants, the names under which a package may carry another image of the
//! same template, and the one rule a variant's name and place follow.
//!
//! A package keeps a variant of the template its rules read at `template_path` (relative to its
//! resource root) at `template_variants/<name>/<template_path>`, the same size as the template and
//! cut with the same box; its rules are not changed. An instance names up to
//! [`MAX_INSTANCE_TEMPLATE_VARIANTS`] variants in order, and the package prepared for it reads each
//! template from the first of them that holds an image of it, else the template itself. The
//! Runtime names no variant and derives none from a device: the names are a person's.

/// The directory, below a package's resource root, that holds its template variants.
pub const TEMPLATE_VARIANTS_DIRECTORY: &str = "template_variants";

/// The longest variant name, in bytes.
pub const MAX_TEMPLATE_VARIANT_NAME_BYTES: usize = 32;

/// The most variants an instance names.
pub const MAX_INSTANCE_TEMPLATE_VARIANTS: usize = 4;

/// Whether `name` is a variant name: 1 to [`MAX_TEMPLATE_VARIANT_NAME_BYTES`] bytes of
/// `[a-z0-9_-]` that does not start with `-`. It is a segment of a path inside a package, so no
/// other byte is taken and two names never differ only in case.
pub fn template_variant_name(name: &str) -> bool {
    (1..=MAX_TEMPLATE_VARIANT_NAME_BYTES).contains(&name.len())
        && !name.starts_with('-')
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
        })
}

/// The path, relative to a package's resource root, of the variant `name` of the template at
/// `template_path`: `template_variants/<name>/<template_path>`.
pub fn template_variant_path(name: &str, template_path: &str) -> String {
    format!("{TEMPLATE_VARIANTS_DIRECTORY}/{name}/{template_path}")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Workflow #392 DA-V: a name is 1 to 32 bytes of `[a-z0-9_-]`, not starting with `-`; a
    // variant's path is the template's below its name.
    #[test]
    fn da_v_a_variant_name_is_a_short_lowercase_path_segment() {
        for name in ["a", "phone_a", "p-1", "0", &"x".repeat(32)] {
            assert!(template_variant_name(name), "{name}");
        }
        for name in [
            "",
            "-a",
            "Phone",
            "a b",
            "a/b",
            "a.b",
            "..",
            "\u{e9}",
            &"x".repeat(33),
        ] {
            assert!(!template_variant_name(name), "{name}");
        }
        assert_eq!(
            template_variant_path("phone_a", "operations/daily/assets/claim.png"),
            "template_variants/phone_a/operations/daily/assets/claim.png"
        );
    }
}
