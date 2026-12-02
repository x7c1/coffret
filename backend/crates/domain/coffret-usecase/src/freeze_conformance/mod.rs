//! The freeze's contract, as tests.
//!
//! [`sync_conformance`](mod@crate::sync_conformance) holds a store, a catalog,
//! and a folder to what carrying that folder into the Library one Container per
//! file means. This is the suite over the operation that groups those files
//! instead, and it is a suite of its own because what it can get wrong is not
//! what a sync can. A sync that is idempotent, verified, and recoverable still
//! leaves open whether the Packs come out in path order, whether the target is
//! respected and respected as late as it could be, whether an indivisible Entry
//! larger than the target is split, whether a second run quietly rewrites what
//! the first built, and whether a folder held in Packs can be read back at all.
//!
//! Every case runs a **tiny size target**, which is the whole trick that keeps
//! the suite cheap: the boundary the segmentation rule is about is crossed
//! several times over by a handful of short files, so nothing here has to write
//! a gigabyte to reach the behavior a gigabyte would (spec: PK-5).
//!
//! What a case asserts is deliberately not what the run returned. The Packs are
//! fetched back off Storage, opened through the envelope the committed Keyring
//! maps them to under a purpose key derived from the Master Key, and decoded —
//! because packing is worth exactly what another enrolled device can open
//! afterwards. The round-trip case goes further and drives a real
//! [`fetch`](crate::fetch) from a **second device** with an empty catalog, so
//! the claim is about files on that device's disk rather than about bytes in a
//! bucket.
//!
//! Four things have to be arranged that no flow produces. A store that records
//! which objects a run touched, because "an existing Pack was left alone" is a
//! claim about an absence that nothing the flow returns can carry. A committed
//! Keyring recording a key as lost, which is written by hand for the reason a
//! commit refuses to invent one — losing a key is not something a commit does
//! (spec: KL-7). A catalog that watches every spool announcement against the
//! disk and can refuse to mark one `Spooled`, which is how the ordering
//! inside a spool step is checked and how a run is stopped where it leaves a
//! Pack spool behind that no row calls whole. And a catalog that shortens a local
//! file as a Pack is announced, because the window in which a file can stop being
//! the file the scan measured opens after the scan and closes when the encoder
//! reads it — inside one call, where nothing planted beforehand reaches. Two of
//! the four are borrowed — from the fetch suite and from the sync suite — rather
//! than written a second time.
//!
//! The module lives in the domain crate, next to the flow it is the contract
//! for. It reads and writes files, as the sync and fetch suites do — a freeze
//! starts at a folder — but every one of them is in the in-memory disk the
//! fixture makes rather than on a directory the backend hands it. It is behind
//! the `conformance` feature so that only test targets pay for it.

mod absorption;
pub use absorption::{
    a_repeated_freeze_selects_nothing_and_leaves_packs_untouched,
    previously_synced_containers_are_absorbed,
};

mod counting_store;

mod file_and_folder;
pub use file_and_folder::{
    a_freeze_is_refused_whole_where_a_file_would_make_a_path_both_a_file_and_a_folder,
    a_reservation_is_kept_through_a_refused_freeze_and_packed_once_the_clash_is_gone,
};

mod fixtures;

mod freeze_under_test;
pub use freeze_under_test::FreezeUnderTest;

mod import;
pub use import::{
    a_file_larger_than_the_target_forms_a_singleton_pack, a_folder_freezes_into_path_ordered_packs,
    a_prefix_narrows_the_run_to_one_folder, a_selection_narrows_the_run_to_the_paths_it_names,
    a_walked_files_birth_time_reaches_the_pack,
};

mod interruption;
pub use interruption::{
    a_row_precedes_the_first_byte_of_a_pack_spool,
    a_spooling_pack_row_is_never_uploaded_or_committed,
    an_unfinished_pack_spool_is_disposed_with_its_row,
};

// Cases about what a freeze reads of the committed Keyring, which count the
// replicas a run fetched. They rest on a provider that lists a digest for each
// object, so a backend declares them apart from the suite (spec: KL-11).
mod keyring_reads;
pub use keyring_reads::{
    a_freeze_over_a_complete_keyring_reads_no_replica,
    a_freeze_reports_a_short_keyring_without_reading_it,
    a_freeze_that_reads_no_replica_still_surfaces_a_key_lost_pack,
};

mod progress;
pub use progress::a_pack_on_its_way_up_is_seen_part_way;

mod recovery;
pub use recovery::{
    a_key_lost_one_file_entry_freezes_to_the_local_bytes,
    a_modified_one_file_entry_freezes_to_the_local_bytes,
};

mod reservations;
pub use reservations::{
    a_freeze_beside_a_drop_still_landing_leaves_its_reservation,
    a_freeze_settles_an_interrupted_spool_before_it_builds,
    a_reservation_cut_off_by_a_restart_waits_and_a_received_one_is_packed,
    a_reservation_is_released_whether_or_not_its_files_remain,
    a_reservation_naming_no_path_is_released_only_by_its_own_run,
    a_sync_leaves_reserved_files_for_their_pack,
};

mod roots;
pub use roots::{
    a_missing_mapped_root_is_reported_unavailable_by_a_freeze,
    an_empty_root_on_another_filesystem_is_reported_unavailable_by_a_freeze,
};

mod round_trip;
pub use round_trip::a_second_device_fetches_a_frozen_folder;

mod slow_store;

mod source_change;
pub use source_change::a_file_that_shrinks_under_the_run_stops_its_pack;

mod stale_removal;
pub use stale_removal::a_pack_absorbing_a_removed_container_is_refused;

mod surfacing;
pub use surfacing::{
    a_key_lost_pack_entry_is_surfaced_and_untouched,
    a_modified_pack_resident_entry_is_surfaced_and_untouched,
    a_touched_pack_resident_entry_is_not_a_finding,
};

mod truncating_index;

mod unmapped;
pub use unmapped::a_device_that_maps_nothing_is_told_apart_from_a_folder_already_packed;

/// Creates the Library a case runs in, in the empty store the backend handed
/// over: its first head, written as creating a Library on a device writes it
/// (spec: CP-2, FM-13). Public only for the macro, which calls it before each
/// case.
#[doc(hidden)]
pub async fn create_library(fixture: &FreezeUnderTest) {
    let keys = fixtures::keys();
    crate::commit_conformance::create_library_in(
        fixture.store(),
        keys.control(),
        &fixtures::policy(),
    )
    .await;
}

/// Declares the whole freeze conformance suite as tests of the calling crate.
///
/// The argument is an expression, evaluated afresh inside each generated test,
/// that awaits an `Option<`[`FreezeUnderTest`]`>`: `Some` with an empty store,
/// two empty catalogs, and two empty folders to run the case against, or
/// `None` to skip it because this backend is not configured in this environment.
///
/// The calling crate needs `tokio` with its `macros` and `rt` features among its
/// dev-dependencies, since the cases are async.
///
/// ```ignore
/// coffret_usecase::freeze_conformance!(my_fixture().await);
/// ```
#[macro_export]
macro_rules! freeze_conformance {
    ($setup:expr) => {
        $crate::freeze_conformance!(@cases $setup =>
            a_folder_freezes_into_path_ordered_packs,
            a_walked_files_birth_time_reaches_the_pack,
            a_file_larger_than_the_target_forms_a_singleton_pack,
            a_prefix_narrows_the_run_to_one_folder,
            a_selection_narrows_the_run_to_the_paths_it_names,
            previously_synced_containers_are_absorbed,
            a_pack_absorbing_a_removed_container_is_refused,
            a_repeated_freeze_selects_nothing_and_leaves_packs_untouched,
            a_modified_one_file_entry_freezes_to_the_local_bytes,
            a_key_lost_one_file_entry_freezes_to_the_local_bytes,
            a_modified_pack_resident_entry_is_surfaced_and_untouched,
            a_freeze_is_refused_whole_where_a_file_would_make_a_path_both_a_file_and_a_folder,
            a_reservation_is_kept_through_a_refused_freeze_and_packed_once_the_clash_is_gone,
            a_touched_pack_resident_entry_is_not_a_finding,
            a_key_lost_pack_entry_is_surfaced_and_untouched,
            a_missing_mapped_root_is_reported_unavailable_by_a_freeze,
            an_empty_root_on_another_filesystem_is_reported_unavailable_by_a_freeze,
            a_row_precedes_the_first_byte_of_a_pack_spool,
            an_unfinished_pack_spool_is_disposed_with_its_row,
            a_spooling_pack_row_is_never_uploaded_or_committed,
            a_freeze_settles_an_interrupted_spool_before_it_builds,
            a_sync_leaves_reserved_files_for_their_pack,
            a_reservation_is_released_whether_or_not_its_files_remain,
            a_reservation_naming_no_path_is_released_only_by_its_own_run,
            a_freeze_beside_a_drop_still_landing_leaves_its_reservation,
            a_reservation_cut_off_by_a_restart_waits_and_a_received_one_is_packed,
            a_file_that_shrinks_under_the_run_stops_its_pack,
            a_device_that_maps_nothing_is_told_apart_from_a_folder_already_packed,
            a_second_device_fetches_a_frozen_folder,
            a_pack_on_its_way_up_is_seen_part_way,
        );
    };
    (@cases $setup:expr => $($case:ident),+ $(,)?) => {
        $(
            #[tokio::test]
            async fn $case() {
                match $setup {
                    Some(fixture) => {
                        $crate::freeze_conformance::create_library(&fixture).await;
                        $crate::freeze_conformance::$case(&fixture).await
                    }
                    None => eprintln!(
                        concat!(
                            "skipping ",
                            stringify!($case),
                            ": no Library is configured in this environment",
                        ),
                    ),
                }
            }
        )+
    };
}
