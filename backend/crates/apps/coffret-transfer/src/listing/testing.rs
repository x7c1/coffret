use super::Listing;

/// The prefix the listings here put the Library's objects under.
const PREFIX: &str = "coffret-0123/";

/// One line of a listing: `name` under the Library's prefix, its size, and
/// `etag` quoted as the AWS CLI gives it.
pub(crate) fn line(name: &str, size: u64, etag: &str) -> String {
    format!("{PREFIX}{name}\t{size}\t\"{etag}\"\n")
}

/// A listing of `lines`, each a name and a size, all with one ETag.
pub(crate) fn listing_of(lines: &[(&str, u64)]) -> Listing {
    let text: String = lines
        .iter()
        .map(|(name, size)| line(name, *size, "e"))
        .collect();
    Listing::parse(&text).expect("a listing")
}
