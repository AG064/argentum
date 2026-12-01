// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A database at the expected schema version can still lack
//! `event_log.run_id` (issue #41). Inspection must not fail on it, the
//! doctor check must report it, and opening the store for the host must
//! repair it without losing rows.

use rusqlite::Connection;

use super::*;
use crate::SCHEMA_VERSION;

fn database_missing_run_id() -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().expect("directory");
    let database = directory.path().join("argentum.db");
    drop(Store::open(&database).expect("fresh store"));
    let connection = Connection::open(&database).expect("connection");
    connection
        .execute_batch(
            "INSERT INTO event_log (event_type, created_at, payload)
                 VALUES ('error', 0, '{\"Error\":{\"message\":\"kept\",\"recoverable\":true}}');
             ALTER TABLE event_log DROP COLUMN run_id;",
        )
        .expect("drop run_id");
    let version: u16 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("version");
    assert_eq!(version, SCHEMA_VERSION);
    drop(connection);
    (directory, database)
}

#[test]
fn doctor_view_reports_missing_event_log_run_id_at_expected_version() {
    let (_directory, database) = database_missing_run_id();
    let store = Store::open_existing_read_only(&database).expect("read-only store");
    assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);
    assert_eq!(
        store.missing_schema_columns().expect("columns"),
        vec!["event_log.run_id"]
    );
}

#[test]
fn inspection_succeeds_without_event_log_run_id_and_mutates_nothing() {
    let (_directory, database) = database_missing_run_id();
    let inspection = Store::inspect_recovery(&database).expect("inspection");
    assert!(!inspection.mutation_performed);
    assert!(inspection.legacy_ambiguities.is_empty());
    assert!(inspection.legacy_work_ambiguities.is_empty());
    assert_eq!(
        inspection.ownership.outcome,
        OwnershipOutcome::OwnershipUnknown
    );
    let connection = Connection::open(&database).expect("connection");
    let columns: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('event_log') WHERE name = 'run_id'",
            [],
            |row| row.get(0),
        )
        .expect("column count");
    assert_eq!(
        columns, 0,
        "inspection must not repair or change the schema"
    );
}

#[test]
fn startup_recovery_and_host_open_repair_missing_event_log_run_id() {
    let (_directory, database) = database_missing_run_id();
    // Startup first runs recovery, which must not block on the missing column,
    // then opens the store for the host, which migrates it additively.
    Store::recover_after_unclean_exit(&database).expect("startup recovery");
    let (store, owner) = Store::open_for_host(&database).expect("host open");
    assert!(store.missing_schema_columns().expect("columns").is_empty());
    assert_eq!(store.events().expect("events").len(), 1);
    drop(owner);
}
