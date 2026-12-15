//! Exercise the CLI boundary without requiring a browser or a network connection.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const STATE: &str = r#"{"index":0,"metadata":{"state":{}},"payload_bytes":0}"#;
const TIMEOUT: &str = r#"{"action":{"Click":{}},"error":{"kind":"time_limit"}}"#;

struct Run {
    dir: PathBuf,
    output: Output,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn verify(trace: &str, exit: u8, keep: bool) -> Run {
    run_bombadil(Some(trace), exit, 0, keep)
}

fn run_bombadil(trace: Option<&str>, exit: u8, decoder_exit: u8, keep: bool) -> Run {
    let dir = std::env::temp_dir().join(slabs_core::id::new("verify_ui"));
    fs::create_dir(&dir).unwrap();
    let binary = dir.join("bombadil");
    fs::write(
        &binary,
        r#"#!/bin/sh
set -eu
case "$1" in
  browser)
    while [ "$1" != "--output-path" ]; do shift; done
    if [ "${RECORDS+x}" = x ]; then printf '%s' "$RECORDS" > "$2"; fi
    echo 'quiescence timer failed, sending Quiesced anyway to avoid stall' >&2
    echo 'Test finished after time limit!'
    exit "$BROWSER_EXIT" ;;
  trace)
    [ "$2" = "--json" ] || exit 1
    cat "$3"
    exit "$DECODER_EXIT" ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(dir.join("spec.ts"), "").unwrap();
    let mut cli = Command::new(env!("CARGO_BIN_EXE_slabs"));
    cli.current_dir(&dir)
        .env("BOMBADIL_BIN", binary)
        .env("TMPDIR", &dir)
        .env_remove("RECORDS")
        .env("DECODER_EXIT", decoder_exit.to_string())
        .env("BROWSER_EXIT", exit.to_string())
        .args([
            "verify",
            "ui",
            "--spec",
            "spec.ts",
            "--url",
            "http://127.0.0.1:1",
        ]);
    if let Some(records) = trace {
        cli.env("RECORDS", records);
    }
    if keep {
        cli.args(["--trace", "saved.trace"]);
    }
    Run {
        dir,
        output: cli.output().unwrap(),
    }
}

#[test]
fn driver_deadline_with_partial_progress_is_incomplete_and_keeps_the_trace() {
    let run = verify(&format!("{STATE}\n{TIMEOUT}"), 0, false);
    assert!(!run.output.status.success());
    let stderr = String::from_utf8_lossy(&run.output.stderr);
    assert!(
        stderr.contains("INCOMPLETE") && stderr.contains("driver"),
        "{stderr}"
    );
    assert!(!String::from_utf8_lossy(&run.output.stdout).contains("PASS"));
    let trace = fs::read_dir(&run.dir)
        .unwrap()
        .flatten()
        .find(|f| f.path().extension().is_some_and(|ext| ext == "trace"))
        .unwrap();
    assert!(stderr.contains(trace.path().to_str().unwrap()));
}

#[test]
fn clean_deadline_after_recovery_passes_and_respects_trace_choice() {
    for keep in [false, true] {
        let run = verify(STATE, 0, keep);
        assert!(run.output.status.success(), "{:?}", run.output);
        let stdout = String::from_utf8_lossy(&run.output.stdout);
        assert!(stdout.contains("explored 1 browser state") && stdout.contains("PASS"));
        assert_eq!(run.dir.join("saved.trace").exists(), keep);
        assert!(!fs::read_dir(&run.dir).unwrap().flatten().any(|file| {
            file.file_name()
                .to_string_lossy()
                .starts_with("slabs-bombadil-")
        }));
    }
}

#[test]
fn no_progress_or_unreadable_trace_cannot_pass() {
    for records in ["", "invalid", "{}", TIMEOUT] {
        let run = verify(records, 0, true);
        assert!(!run.output.status.success(), "{records}");
        assert!(String::from_utf8_lossy(&run.output.stderr).contains("INCOMPLETE"));
        assert!(run.dir.join("saved.trace").exists());
    }
}

#[test]
fn missing_trace_or_failed_decoder_cannot_pass_even_after_valid_output() {
    for trace in [None, Some(STATE)] {
        let run = run_bombadil(trace, 0, 1, true);
        assert!(!run.output.status.success());
        let stderr = String::from_utf8_lossy(&run.output.stderr);
        assert!(stderr.contains("INCOMPLETE"), "{stderr}");
        assert_eq!(stderr.contains("Trace preserved"), trace.is_some());
    }
}

#[test]
fn distinguishes_stalls_from_property_violations() {
    for (exit, expected) in [(1, "stalled"), (2, "property violations")] {
        let run = verify(r#"{"action":null,"error":{"kind":"stalled"}}"#, exit, true);
        assert!(!run.output.status.success());
        assert!(String::from_utf8_lossy(&run.output.stderr).contains(expected));
        assert!(run.dir.join("saved.trace").exists());
    }
}
