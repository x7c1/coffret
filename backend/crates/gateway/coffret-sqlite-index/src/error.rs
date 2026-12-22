use std::error;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use coffret_usecase::{IndexError, IndexResult};
use rusqlite::ffi;

/// Turns a SQLite failure into the port's vocabulary.
///
/// The whole point of doing it here is that nothing above this crate sees a
/// SQLite error code, and nothing above it reads a message to find out what
/// happened. The failure travels as the structured cause of
/// [`IndexError::Backend`] rather than flattened into a string, so a caller that
/// wants the detail can still reach it through `source`.
///
/// What the Index was doing comes in alongside, because a bare "database is
/// locked" says nothing about which of a catalog's operations hit it.
pub(crate) fn classify(operation: &'static str) -> impl Fn(rusqlite::Error) -> IndexError {
    move |error| IndexError::Backend {
        operation,
        cause: Arc::new(error),
    }
}

/// Which constraint a write ran into, if it ran into one.
///
/// The catalog's constraints are not decoration: the primary key on `entries`
/// is EP-5's uniqueness written down, and the foreign key from an Entry to its
/// Container is CP-11's promise that a record carries the Containers its
/// Entries belong to. A caller is told which of the two was broken rather than
/// that "a constraint failed".
pub(crate) enum Violation {
    /// Two rows claimed one key.
    Duplicate,
    /// A row referred to something that is not there.
    Missing,
    /// Not a constraint failure at all.
    None,
}

/// Reads what a failed write ran into.
pub(crate) fn violation(error: &rusqlite::Error) -> Violation {
    let rusqlite::Error::SqliteFailure(failure, _) = error else {
        return Violation::None;
    };
    match failure.extended_code.get() {
        ffi::SQLITE_CONSTRAINT_PRIMARYKEY | ffi::SQLITE_CONSTRAINT_UNIQUE => Violation::Duplicate,
        ffi::SQLITE_CONSTRAINT_FOREIGNKEY => Violation::Missing,
        _ => Violation::None,
    }
}

/// A stored value spelled in a vocabulary this build has no reading for.
///
/// It is what [`IndexError::UnreadableCatalog`] carries as its cause, so what
/// was expected and what was in the file are both reported rather than guessed
/// at.
#[derive(Debug)]
pub(crate) struct UnreadableValue {
    expected: &'static str,
    found: String,
}

impl UnreadableValue {
    pub(crate) fn new(expected: &'static str, found: impl Into<String>) -> Self {
        Self {
            expected,
            found: found.into(),
        }
    }
}

impl fmt::Display for UnreadableValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} is not a {} this build knows",
            self.found, self.expected
        )
    }
}

impl error::Error for UnreadableValue {}

/// A negative integer in a column every writer fills with a count, a size, or a
/// position.
///
/// Its own cause type rather than an [`UnreadableValue`] because what is wrong
/// with it is not a vocabulary: the number is perfectly readable, and the file
/// is refused because nothing that writes this catalog could have put it there.
#[derive(Debug)]
pub(crate) struct NegativeInteger {
    column: &'static str,
    value: i64,
}

impl fmt::Display for NegativeInteger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the {} column holds {}, and every value a writer puts there counts, \
             sizes, or places something",
            self.column, self.value
        )
    }
}

impl error::Error for NegativeInteger {}

/// A `spooling` row that names an uploaded object.
///
/// Its own cause type for the reason [`NegativeInteger`] is one: both columns
/// read, and the row is refused because no writer of this catalog could have
/// put the two together — a Container is uploaded only out of a finished spool,
/// so a row still spooling has no object (spec: OC-2).
#[derive(Debug)]
pub(crate) struct ObjectOnSpoolingRow;

impl fmt::Display for ObjectOnSpoolingRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "a spool still being written names an uploaded object, and only a whole \
             spool is ever uploaded",
        )
    }
}

impl error::Error for ObjectOnSpoolingRow {}

/// A `spooling` row that names an uploaded object, refused as a catalog this
/// build cannot read, the way an unknown state is.
pub(crate) fn object_on_spooling_row(operation: &'static str) -> IndexError {
    IndexError::UnreadableCatalog {
        operation,
        cause: Arc::new(ObjectOnSpoolingRow),
    }
}

/// A local path as the text a column holds.
///
/// Paths are stored as text, and a filesystem may hand out a name that is not
/// valid UTF-8. Such a path is refused as
/// [`IndexError::UnrepresentablePath`] — a refusal of what was handed in, not a
/// failure of the store.
pub(crate) fn path_text<'a>(path: &'a Path, operation: &'static str) -> IndexResult<&'a str> {
    path.to_str()
        .ok_or_else(|| IndexError::UnrepresentablePath {
            operation,
            path: path.to_path_buf(),
        })
}

/// A value the catalog holds that this build cannot read back.
pub(crate) fn unreadable(
    operation: &'static str,
    expected: &'static str,
    found: impl Into<String>,
) -> IndexError {
    IndexError::UnreadableCatalog {
        operation,
        cause: Arc::new(UnreadableValue::new(expected, found)),
    }
}

/// A negative integer where the catalog holds only non-negative ones.
///
/// The same answer as [`unreadable`], and for the same reason: a value no
/// writer of this file produces says the file was written by something else or
/// damaged, and a catalog can be rebuilt from Storage (spec: RV-5). The column
/// is named so the report says which of a row's numbers it was.
pub(crate) fn negative(operation: &'static str, column: &'static str, value: i64) -> IndexError {
    IndexError::UnreadableCatalog {
        operation,
        cause: Arc::new(NegativeInteger { column, value }),
    }
}

/// A value the catalog holds that the domain does not admit.
///
/// The same answer as [`unreadable`] — the file is not one this build can read
/// — with the domain's own refusal carried as the structured cause, and with
/// what the Index was doing alongside it, which the model error alone cannot
/// say.
pub(crate) fn unreadable_model(
    operation: &'static str,
) -> impl Fn(coffret_model::Error) -> IndexError {
    move |error| IndexError::UnreadableCatalog {
        operation,
        cause: Arc::new(error),
    }
}
