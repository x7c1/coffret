//! The ceiling a writer holds an Index Snapshot manifest to (spec: FM-11,
//! FM-16).

use coffret_model::ControlObjectKind;

use super::testing::{checkpoint, segments, HEAD};
use super::{encode, IndexSnapshotManifest};
use crate::control::PieceReference;
use crate::entry_paths::entry_path;
use crate::error::Error;
use crate::generations::generation;

// FM-11, FM-16: a writer holds a manifest to the manifest's own 16 MiB, below
// the 512 MiB its kinds take while the whole form is read, so every manifest it
// writes is one a reader of manifests alone still takes. The pieces below are
// named by long paths so that some eighty thousand of them pass the ceiling.
#[test]
fn a_manifest_past_its_ceiling_is_not_written() {
    let digest = "a".repeat(64);
    let directory = "d".repeat(200);
    let pieces = (0..80_000u32)
        .map(|index| {
            PieceReference::new(
                entry_path(format!("{directory}/{index:08}")),
                generation(HEAD),
                &digest,
                1,
            )
            .expect("a fixture names a piece")
        })
        .collect();
    let manifest = IndexSnapshotManifest::new(checkpoint(segments()), pieces, None)
        .expect("the pieces are in path order");
    let result = encode(&manifest);
    assert!(
        matches!(
            result,
            Err(Error::ControlObjectTooLong {
                kind: ControlObjectKind::IndexSnapshot,
                ceiling,
                ..
            }) if ceiling == 16 * 1024 * 1024
        ),
        "{result:?}"
    );
}
