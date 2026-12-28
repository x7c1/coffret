use coffret_model::LibraryId;

/// What Drive calls a folder.
pub const FOLDER_MIME_TYPE: &str = "application/vnd.google-apps.folder";

/// The query that selects the live folders a Library may live in, wherever in
/// the account they are (spec: FM-18).
///
/// No parent is named: where a Library's folder sits is a choice made as it was
/// created, which a device holding nothing but a Recovery Code was never told.
/// The grant reaches only what this application created (spec: SA-3), so this
/// is no wider than that. As in [`name_prefixes_query`], `contains` narrows the
/// listing without deciding it, and a caller reads each name for what it is.
pub fn app_folders_query() -> String {
    format!(
        "mimeType = {} and trashed = false and name contains {}",
        quoted(FOLDER_MIME_TYPE),
        quoted(LibraryId::APP_FOLDER_PREFIX)
    )
}

/// The query that selects the live objects of one Library.
///
/// Trashed files are excluded here rather than filtered afterwards, so a page
/// Drive calls full really is a page of live objects.
pub fn live_files_query(folder_id: &str) -> String {
    format!("{} in parents and trashed = false", quoted(folder_id))
}

/// The same query, narrowed to the live objects whose names contain any of
/// `prefixes`.
///
/// What asking a folder for objects by how their names start comes to on
/// Drive, which has no listing by prefix. Drive's `contains` on a name is
/// Drive's own matching of terms rather than a test of how the whole name
/// starts, so this narrows a listing without deciding it: a caller still reads
/// each name that comes back for what it is.
pub fn name_prefixes_query(folder_id: &str, prefixes: &[&str]) -> String {
    let names = prefixes
        .iter()
        .map(|prefix| format!("name contains {}", quoted(prefix)))
        .collect::<Vec<_>>()
        .join(" or ");
    format!("{} and ({names})", live_files_query(folder_id))
}

/// The same query, narrowed to the live objects called exactly `name`.
///
/// Drive's `=` on a name compares the whole of it, so this asks for the name
/// itself rather than for names like it. Names are not unique on Drive, so
/// what answers it can still be more than one file.
pub fn name_query(folder_id: &str, name: &str) -> String {
    format!(
        "{} and name = {}",
        live_files_query(folder_id),
        quoted(name)
    )
}

/// A value as Drive's query language spells one.
fn quoted(value: &str) -> String {
    // Drive's query language quotes with single quotes and escapes with a
    // backslash. Folder ids do not contain either and the names coffret writes
    // are a Container id or a generation, but both come from outside this
    // function, so they are escaped rather than trusted.
    let escaped = value.replace('\\', "\\\\").replace('\'', "\\'");
    format!("'{escaped}'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_asks_only_for_live_objects_of_one_folder() {
        assert_eq!(
            live_files_query("folder-1"),
            "'folder-1' in parents and trashed = false"
        );
    }

    #[test]
    fn a_folder_id_cannot_break_out_of_the_query_it_sits_in() {
        assert_eq!(
            live_files_query("a' or name = 'b"),
            "'a\\' or name = \\'b' in parents and trashed = false"
        );
    }

    // The narrowed one is the same query with one clause on it, so a folder
    // that is not this one's cannot answer it however the prefixes are spelled.
    #[test]
    fn prefixes_are_asked_for_inside_that_same_folder() {
        assert_eq!(
            name_prefixes_query("folder-1", &["head-", "idx-"]),
            "'folder-1' in parents and trashed = false \
             and (name contains 'head-' or name contains 'idx-')"
        );
    }

    #[test]
    fn a_prefix_cannot_break_out_of_the_query_it_sits_in() {
        assert_eq!(
            name_prefixes_query("folder-1", &["a' or name = 'b"]),
            "'folder-1' in parents and trashed = false and (name contains 'a\\' or name = \\'b')"
        );
    }

    #[test]
    fn a_name_is_asked_for_whole_inside_that_same_folder() {
        assert_eq!(
            name_query("folder-1", "head-1.cfrt"),
            "'folder-1' in parents and trashed = false and name = 'head-1.cfrt'"
        );
    }

    #[test]
    fn a_name_cannot_break_out_of_the_query_it_sits_in() {
        assert_eq!(
            name_query("folder-1", "a' or name contains 'b"),
            "'folder-1' in parents and trashed = false and name = 'a\\' or name contains \\'b'"
        );
    }
}
