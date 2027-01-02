// SPDX-License-Identifier: AGPL-3.0-only

//! The tool is in no release and no installation: what builds, lists or installs the shipped
//! programs names it nowhere but to leave it out.

use std::fs;
use std::path::{Path, PathBuf};

const BUILD_WORKFLOW: &str = ".github/workflows/windows-remote-build.yml";
const RELEASE_WORKFLOW: &str = ".github/workflows/release.yml";
/// The files that go into the release as they are, and the installer with its list of programs.
const SHIPPED_FOLDERS: [&str; 2] = ["distribution/windows", "crates/lab-rescue/src"];
const LEFT_OUT: &str = "--exclude actingcommand-ledger-stress";
/// A program that is shipped, which these files must name: they are still the ones to look in.
const SHIPPED: &str = "actingledger";

pub fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn names_the_tool(line: &str) -> bool {
    line.contains("ledger-stress") || line.contains("ledger_stress")
}

pub fn read(path: &Path) -> String {
    let bytes = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn the_release_build_leaves_the_tool_out() {
    let build = read(&repository().join(BUILD_WORKFLOW));
    assert!(build.contains(&format!("'{SHIPPED}.exe'")));
    assert_eq!(build.matches(LEFT_OUT).count(), 1);
    for workflow in [build, read(&repository().join(RELEASE_WORKFLOW))] {
        for line in workflow.lines().filter(|line| names_the_tool(line)) {
            assert!(
                line.trim_start().starts_with('#')
                    || !names_the_tool(&line.replacen(LEFT_OUT, "", 1)),
                "{line}"
            );
        }
    }
}

#[test]
fn no_shipped_file_and_no_installer_names_the_tool() {
    let mut left = SHIPPED_FOLDERS
        .map(|folder| repository().join(folder))
        .to_vec();
    let mut names_a_shipped_program = false;
    while let Some(path) = left.pop() {
        if path.is_dir() {
            left.extend(
                fs::read_dir(&path)
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
                    .map(|entry| entry.expect("an entry").path()),
            );
            continue;
        }
        let text = read(&path);
        names_a_shipped_program |= text.contains(SHIPPED);
        assert!(!names_the_tool(&text), "{}", path.display());
    }
    assert!(names_a_shipped_program);
}
