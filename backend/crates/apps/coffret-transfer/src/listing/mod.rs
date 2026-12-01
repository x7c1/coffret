//! A listing of the bucket, as Storage gives it, and what was written between
//! two of them.
//!
//! The listing is the AWS CLI's text form of `list-objects-v2` with the query
//! `Contents[].[Key,Size,ETag]`: one object a line, its key, its size in bytes
//! and its ETag, separated by tabs. An empty bucket is the one line `None`.
//! What is counted is what Storage holds, not what the code under test says
//! it wrote, so the numbers are the ones a provider bills and sees.

mod checkpoint_generation;
pub use checkpoint_generation::checkpoint_generation;

mod keyring_segment;
pub use keyring_segment::keyring_segment;

mod object;
pub use object::Object;

mod role;
pub use role::Role;

mod tally;
pub use tally::{by_role, Tally};

#[cfg(test)]
pub(crate) mod testing;

use anyhow::{bail, Context, Result};
use std::collections::HashMap;

/// Every object a listing named, by key.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    objects: HashMap<String, Object>,
}

impl Listing {
    /// Reads the AWS CLI's text form.
    pub fn parse(text: &str) -> Result<Self> {
        let mut objects = HashMap::new();
        for (number, line) in text.lines().enumerate() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line == "None" {
                continue;
            }
            let mut fields = line.split('\t');
            let (Some(key), Some(size), Some(etag), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                bail!(
                    "line {} of the listing is not a key, a size and an ETag separated by tabs: {line:?}",
                    number + 1
                );
            };
            let size = size.parse().with_context(|| {
                format!(
                    "line {} of the listing gives {size:?} as a size",
                    number + 1
                )
            })?;
            let object = Object {
                key: key.to_owned(),
                size,
                etag: etag.to_owned(),
            };
            if objects.insert(key.to_owned(), object).is_some() {
                bail!("the listing names {key} twice");
            }
        }
        Ok(Self { objects })
    }

    /// Every object, in no particular order.
    pub fn objects(&self) -> impl Iterator<Item = &Object> {
        self.objects.values()
    }

    /// The object stored under `name` past the Library's prefix, outside the
    /// trash.
    pub fn named(&self, name: &str) -> Option<&Object> {
        self.objects
            .values()
            .find(|object| object.role() != Role::Trash && object.name() == name)
    }

    /// What `self` holds that `before` did not: every object under a key
    /// `before` did not list, or under one it listed with another size or
    /// another ETag, which is an object written over.
    pub fn written_since<'a>(&'a self, before: &'a Listing) -> Vec<&'a Object> {
        let mut written: Vec<&Object> = self
            .objects
            .values()
            .filter(|object| match before.objects.get(&object.key) {
                Some(was) => was.size != object.size || was.etag != object.etag,
                None => true,
            })
            .collect();
        written.sort_by(|a, b| a.key.cmp(&b.key));
        written
    }
}

#[cfg(test)]
mod tests {
    use super::testing::line;
    use super::*;

    #[test]
    fn reads_the_aws_cli_text_form() {
        let text = [
            line("head-3.cfrt", 100, "a"),
            line("0123456789abcdef0123456789abcdef.cfrt", 2_000, "b"),
        ]
        .concat();
        let listing = Listing::parse(&text).expect("a listing");
        assert_eq!(listing.objects().count(), 2);
        let record = listing.named("head-3.cfrt").expect("the record");
        assert_eq!((record.size, record.etag.as_str()), (100, "\"a\""));
    }

    #[test]
    fn an_empty_bucket_is_an_empty_listing() {
        assert_eq!(
            Listing::parse("None\n")
                .expect("a listing")
                .objects()
                .count(),
            0
        );
        assert_eq!(Listing::parse("").expect("a listing").objects().count(), 0);
    }

    #[test]
    fn refuses_a_line_that_is_not_three_fields() {
        assert!(Listing::parse("key\t12\n").is_err());
        assert!(Listing::parse("key\ttwelve\t\"e\"\n").is_err());
        assert!(Listing::parse(&line("a", 1, "e").repeat(2)).is_err());
    }

    #[test]
    fn what_was_written_is_what_is_new_or_written_over() {
        let before = Listing::parse(
            &[
                line("head-1.cfrt", 10, "a"),
                line("idx-1.cfrt", 20, "b"),
                line("key-1-ab-r1-of-3.cfrt", 30, "c"),
            ]
            .concat(),
        )
        .expect("before");
        let after = Listing::parse(
            &[
                // Unchanged.
                line("head-1.cfrt", 10, "a"),
                // Written over, with the same size.
                line("idx-1.cfrt", 20, "z"),
                // New.
                line("head-2.cfrt", 15, "d"),
                line("key-2-cd-r1-of-3.cfrt", 40, "e"),
                line("key-2-cd-r2-of-3.cfrt", 40, "f"),
                // `key-1-…` is gone, which is no write.
            ]
            .concat(),
        )
        .expect("after");
        let written = after.written_since(&before);
        let names: Vec<&str> = written.iter().map(|object| object.name()).collect();
        assert_eq!(
            names,
            [
                "head-2.cfrt",
                "idx-1.cfrt",
                "key-2-cd-r1-of-3.cfrt",
                "key-2-cd-r2-of-3.cfrt"
            ]
        );
        assert_eq!(
            by_role(written.iter().copied()),
            [
                (
                    Role::Record,
                    Tally {
                        objects: 1,
                        bytes: 15
                    }
                ),
                (
                    Role::Checkpoint,
                    Tally {
                        objects: 1,
                        bytes: 20
                    }
                ),
                (
                    Role::Keyring,
                    Tally {
                        objects: 2,
                        bytes: 80
                    }
                ),
            ]
        );
        assert_eq!(
            Tally::of(written.iter().copied()),
            Tally {
                objects: 4,
                bytes: 115
            }
        );
    }

    #[test]
    fn a_trashed_object_is_not_found_by_its_live_name() {
        let listing = Listing::parse(&line("trash/head-1.cfrt", 10, "a")).expect("a listing");
        assert!(listing.named("head-1.cfrt").is_none());
    }
}
