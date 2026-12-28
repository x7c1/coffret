use coffret_model::LibraryId;

use crate::error::{Error, Result};

/// The Library the app folder called `name` holds (spec: FM-18).
pub(super) fn library_of_folder_name(name: &str) -> Result<LibraryId> {
    library_in(name).map_err(|cause| Error::NotALibraryFolder {
        location: name.to_owned(),
        cause,
    })
}

/// The Library a folder name spells, or why it spells none.
///
/// The cause without the location, so that the caller reporting a prefix and
/// the caller reporting a folder name each name what was actually handed over.
/// Apart from them rather than unwrapped from a refusal afterwards: a name is
/// refused as one thing and one thing only, and a `match` over that would carry
/// an arm nothing can ever reach.
fn library_in(name: &str) -> std::result::Result<LibraryId, Option<coffret_model::Error>> {
    let hex = name
        .strip_prefix(LibraryId::APP_FOLDER_PREFIX)
        .ok_or(None)?;
    LibraryId::from_hex(hex).map_err(Some)
}

/// The Library the key prefix `prefix` holds (spec: FM-18).
///
/// The prefix is the app folder's name as a key prefix, so it is the folder name
/// with a `/` after it — and the `/` is required rather than forgiven: a prefix
/// without it names keys starting with the folder's name rather than keys inside
/// it, which is a different place and one nothing else would look in.
pub(super) fn library_of_prefix(prefix: &str) -> Result<LibraryId> {
    let not_one = |cause| Error::NotALibraryFolder {
        location: prefix.to_owned(),
        cause,
    };

    let folder = prefix.strip_suffix('/').ok_or_else(|| not_one(None))?;
    let name = folder.rsplit('/').next().unwrap_or(folder);
    // Reported against what was typed rather than against the tail of it: the
    // person handed over a prefix, and that is what has to be corrected.
    library_in(name).map_err(not_one)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::every_link;

    // The same rule the prefix is held to, on the one thing Drive has instead of a
    // prefix: the folder's name is what says which Library it holds, so a folder
    // called anything else is refused rather than recorded under an ID invented
    // here (spec: FM-18).
    #[test]
    fn only_a_folder_named_after_a_library_names_one() {
        let named = library_of_folder_name("coffret-0123456789abcdef")
            .expect("a folder named after a Library names it");
        assert_eq!(named.to_hex(), "0123456789abcdef");

        for name in [
            "photos",
            "coffret",
            // The prefix and too few characters after it.
            "coffret-0123456789abcde",
            // Uppercase is a second spelling of one ID, which would name one folder
            // twice.
            "coffret-0123456789ABCDEF",
        ] {
            assert!(
                matches!(
                    library_of_folder_name(name),
                    Err(Error::NotALibraryFolder { .. })
                ),
                "{name:?} must not name a Library"
            );
        }
    }

    // A prefix is that same name as a key prefix, under whatever base the person
    // chose — including no base at all.
    #[test]
    fn a_prefix_names_the_library_its_last_component_does() {
        for prefix in [
            "coffret-0123456789abcdef/",
            "archive/coffret-0123456789abcdef/",
            "photos/2026/coffret-0123456789abcdef/",
        ] {
            assert_eq!(
                library_of_prefix(prefix)
                    .unwrap_or_else(|error| {
                        panic!("{prefix:?} names a Library: {}", every_link(&error))
                    })
                    .to_hex(),
                "0123456789abcdef"
            );
        }
    }
}
