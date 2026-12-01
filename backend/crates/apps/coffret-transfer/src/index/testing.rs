use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// An Index file holding the tables `Index` reads, with `rows` run against it.
pub(crate) fn index_with(dir: &Path, file: &str, rows: &str) -> PathBuf {
    let path = dir.join(file);
    let connection = Connection::open(&path).expect("a database");
    connection
        .execute_batch(&format!(
            "CREATE TABLE keyring_segments (generation INTEGER PRIMARY KEY, \
               replica_count INTEGER NOT NULL, set_digest TEXT NOT NULL);
             CREATE TABLE snapshot_pieces (first_path TEXT PRIMARY KEY, \
               generation INTEGER NOT NULL, digest TEXT NOT NULL, \
               entry_count INTEGER NOT NULL, list_generation INTEGER NOT NULL);
             CREATE TABLE catalog_counts (only_row INTEGER PRIMARY KEY, \
               containers INTEGER NOT NULL);
             CREATE TABLE checkpoint (only_row INTEGER PRIMARY KEY, adopted_snapshot TEXT);
             CREATE TABLE entries (path TEXT PRIMARY KEY, captured_path TEXT NOT NULL, \
               container_id BLOB NOT NULL, entry_number INTEGER NOT NULL, \
               \"offset\" INTEGER NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL, \
               btime INTEGER, deposited_at INTEGER NOT NULL, hash BLOB NOT NULL, mime TEXT);
             {rows}"
        ))
        .expect("rows");
    path
}
