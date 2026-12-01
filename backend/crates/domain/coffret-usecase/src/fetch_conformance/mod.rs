//! The fetch's contract, as tests.
//!
//! [`sync_conformance`](mod@crate::sync_conformance) holds a store, a catalog,
//! and a folder to what carrying that folder into the Library means. This is the
//! suite over the journey back, and it is a suite of its own because what it can
//! get wrong is not what a sync can. A sync that is idempotent, verified, and
//! recoverable still leaves open whether a *second* device can rebuild the
//! catalog from Storage alone, whether the file that lands is the file that left,
//! whether a fetch overwrites something the user never synced, and whether a
//! second fetch of an untouched folder pulls every Container down again.
//!
//! Every case runs **two devices** against one store, which is the whole shape of
//! the suite. One carries a folder into the Library and the other fetches it, and
//! the two catalogs share nothing — no mappings, no materialization records, no
//! checkpoint — so the fetching device's catch-up is a real restore-and-replay
//! rather than a no-op (spec: CK-9, RV-1). It carries it with a `sync` in most
//! cases and with a `freeze` in the ones about reading part of a Container: one
//! file per Container is the whole of what a sync makes, and only a `freeze`
//! produces a Pack several Entries deep (spec: PK-15). Nothing a run returns is
//! taken as evidence about the
//! files: the cases read what is on the target device's disk, because a fetch is
//! worth exactly what is in the folder afterwards.
//!
//! Three things have to be arranged that no flow produces. A store that damages
//! one object between the bucket and the device, because bytes lost in transit
//! cannot be reached by driving the flow and writing damage into the bucket would
//! ask a different question. A store that counts what a run asks of it, because
//! "this Entry was skipped" and "this Container was not fetched" are different
//! claims, and because one case is about a write that must not happen:
//! a fetch over a degraded Keyring repairs nothing, which only the absence of a
//! write shows (spec: KL-13, RV-2). And a committed Keyring that records a key
//! as lost, which is written by hand for the reason a commit refuses to invent
//! one: losing a key is not something a commit does (spec: KL-7). The two stores
//! wrap whatever the backend handed the suite, so the same fault and the same
//! count happen against a real provider and in memory.
//!
//! A fourth is written straight into the bucket: a Container whose plaintext
//! header declares a meta section no Container could carry. Storage is outside
//! the trust boundary, so a length in a header is an adversary's number until the
//! AEAD has spoken — and the AEAD speaks *after* whatever the number cost. Those
//! cases are about the cost, and the count they check is what the run asked
//! Storage for before refusing.
//!
//! The module lives in the domain crate, next to the flow it is the contract for.
//! It reads and writes files, as the sync and freeze suites do — a fetch ends at
//! a folder — but every one of them is in the in-memory disk the fixture makes
//! rather than on a directory the backend hands it. It is behind the
//! `conformance` feature so that only test targets pay for it.

mod adversarial_store;
pub use adversarial_store::{
    a_container_declaring_an_impossible_meta_section_is_refused,
    a_partial_fetch_of_an_impossible_meta_section_asks_for_nothing_more,
};

mod conflicts;
pub use conflicts::{
    a_foreign_file_is_surfaced_and_left_untouched,
    a_locally_changed_file_is_surfaced_and_left_untouched,
    a_place_in_a_desktop_trash_folder_is_surfaced_and_nothing_is_placed,
    a_reserved_component_is_surfaced_and_nothing_is_placed,
    a_witnessed_deletion_is_surfaced_and_not_refetched,
};

// Not a case of the backend suite: a page fetch and a read ahead at once,
// over the in-memory store alone.
#[cfg(test)]
mod coalescing;

// Not a case of the backend suite either: a Container whose recorded handle
// no longer opens, over the in-memory store that mints identifiers.
#[cfg(test)]
mod stale_handle;

mod counting_store;

mod control_walks;
pub use control_walks::the_control_walks_list_no_container;

mod entry_numbers;
pub use entry_numbers::{
    a_fetch_relocates_the_files_of_renamed_entries_before_it_places,
    a_renamed_entry_is_fetched_whole_at_its_current_path,
    a_renamed_entry_is_read_by_its_parcels_at_its_current_path,
    an_entry_number_its_container_does_not_reach_is_refused,
    entries_of_no_bytes_are_each_fetched_whole_after_a_rename,
    entries_of_no_bytes_are_each_read_by_their_parcel_after_a_rename,
};

mod fetch_under_test;
pub use fetch_under_test::FetchUnderTest;

// Also reached by the freeze suite, which needs the one Library state no flow
// produces: a committed Keyring recording a key as lost (spec: KL-7, RV-8).
// That state is handed out too, for a shell's own cases about what its routes
// make of it.
pub(crate) mod fixtures;
pub use fixtures::lose_key;

mod integrity;
pub use integrity::{
    a_container_that_does_not_decode_is_refused, a_container_whose_ciphertext_differs_is_refused,
    a_container_whose_content_is_not_what_the_catalog_names_is_refused,
};

mod kept_envelopes;
pub use kept_envelopes::{
    a_commit_keeps_the_envelopes_of_the_generation_it_selected,
    a_fetch_after_a_catch_up_reads_no_keyring_replica,
    a_fetch_that_reads_the_keyring_reports_what_it_found_and_the_next_does_not,
    a_fetch_where_no_envelope_is_kept_reads_the_keyring_and_keeps_it,
    a_restore_keeps_the_envelopes_of_the_generation_it_reached,
};

mod keyring;
pub use keyring::{
    a_key_lost_container_is_reported_and_the_rest_is_fetched,
    a_mangled_first_keyring_replica_falls_back, an_entry_fetch_over_a_short_keyring_says_so,
};

pub(crate) mod mangling_store;

mod partial;
pub use partial::{
    a_header_placing_chunks_past_its_object_is_not_asked_again,
    a_mangled_chunk_in_a_partial_fetch_is_refused,
    a_partial_fetch_of_content_the_catalog_does_not_name_is_refused,
    a_short_ranged_read_of_the_chunks_is_asked_again,
    one_entry_is_read_out_of_a_pack_without_reading_the_pack,
};

mod parcels;
pub use parcels::{
    a_kept_parcel_that_is_gone_or_damaged_is_read_again_with_a_finding,
    a_parcel_file_no_row_names_is_discarded_at_open,
    a_parcel_is_let_go_once_every_entry_it_covers_is_present,
    a_parcel_is_let_go_once_the_entries_it_waits_for_are_witnessed_absent,
    a_parcel_is_not_kept_for_an_entry_this_device_does_not_map,
    a_parcel_of_a_container_that_left_the_current_set_is_let_go,
    a_parcel_read_is_not_held_to_the_ciphertext_hash_and_a_whole_read_is,
    a_revisit_of_a_held_parcel_reads_nothing_from_storage,
    an_entry_across_a_parcel_boundary_reads_both_parcels,
    an_entry_of_no_bytes_is_placed_by_its_parcel,
    every_read_of_a_containers_chunks_is_a_whole_parcel_or_the_whole_object,
    letting_go_after_a_catch_up_drops_the_parcels_of_a_departed_container,
    one_page_reads_its_parcels_and_places_what_they_cover,
    the_page_asked_for_is_published_before_its_parcel_has_arrived,
};

mod progress;
pub use progress::{
    a_device_that_maps_nothing_is_told_apart_from_an_empty_prefix,
    a_partial_fetch_says_how_far_through_its_container_it_is,
    a_run_says_how_far_through_the_containers_it_is,
};

mod round_trip;
pub use round_trip::{
    a_repeated_fetch_skips_everything_and_reads_no_container,
    a_second_device_fetches_a_synced_folder,
};

mod scope;
pub use scope::{
    a_mapped_prefix_decides_where_a_fetched_file_lands, a_prefix_narrows_the_fetch_to_one_subtree,
};

mod shortening_store;

/// Creates the Library a case runs in, in the empty store the backend handed
/// over: its first head, written as creating a Library on a device writes it
/// (spec: CP-2, FM-13). Public only for the macro, which calls it before each
/// case.
#[doc(hidden)]
pub async fn create_library(fixture: &FetchUnderTest) {
    let keys = fixtures::keys();
    crate::commit_conformance::create_library_in(
        fixture.store(),
        keys.control(),
        &fixtures::policy(),
    )
    .await;
}

/// Declares the whole fetch conformance suite as tests of the calling crate.
///
/// The argument is an expression, evaluated afresh inside each generated test,
/// that awaits an `Option<`[`FetchUnderTest`]`>`: `Some` with an empty store, two
/// empty catalogs, and two empty folders to run the case against, or `None`
/// to skip it because this backend is not configured in this environment.
///
/// The calling crate needs `tokio` with its `macros` and `rt` features among its
/// dev-dependencies, since the cases are async.
///
/// ```ignore
/// coffret_usecase::fetch_conformance!(my_fixture().await);
/// ```
#[macro_export]
macro_rules! fetch_conformance {
    ($setup:expr) => {
        $crate::fetch_conformance!(@cases $setup =>
            a_second_device_fetches_a_synced_folder,
            a_repeated_fetch_skips_everything_and_reads_no_container,
            a_prefix_narrows_the_fetch_to_one_subtree,
            a_device_that_maps_nothing_is_told_apart_from_an_empty_prefix,
            a_run_says_how_far_through_the_containers_it_is,
            a_partial_fetch_says_how_far_through_its_container_it_is,
            a_mapped_prefix_decides_where_a_fetched_file_lands,
            a_foreign_file_is_surfaced_and_left_untouched,
            a_locally_changed_file_is_surfaced_and_left_untouched,
            a_witnessed_deletion_is_surfaced_and_not_refetched,
            a_reserved_component_is_surfaced_and_nothing_is_placed,
            a_place_in_a_desktop_trash_folder_is_surfaced_and_nothing_is_placed,
            a_container_that_does_not_decode_is_refused,
            a_container_declaring_an_impossible_meta_section_is_refused,
            a_partial_fetch_of_an_impossible_meta_section_asks_for_nothing_more,
            a_container_whose_ciphertext_differs_is_refused,
            a_container_whose_content_is_not_what_the_catalog_names_is_refused,
            a_key_lost_container_is_reported_and_the_rest_is_fetched,
            a_mangled_first_keyring_replica_falls_back,
            an_entry_fetch_over_a_short_keyring_says_so,
            a_fetch_after_a_catch_up_reads_no_keyring_replica,
            a_fetch_that_reads_the_keyring_reports_what_it_found_and_the_next_does_not,
            a_fetch_where_no_envelope_is_kept_reads_the_keyring_and_keeps_it,
            a_commit_keeps_the_envelopes_of_the_generation_it_selected,
            a_restore_keeps_the_envelopes_of_the_generation_it_reached,
            one_entry_is_read_out_of_a_pack_without_reading_the_pack,
            a_mangled_chunk_in_a_partial_fetch_is_refused,
            a_partial_fetch_of_content_the_catalog_does_not_name_is_refused,
            a_short_ranged_read_of_the_chunks_is_asked_again,
            a_header_placing_chunks_past_its_object_is_not_asked_again,
            every_read_of_a_containers_chunks_is_a_whole_parcel_or_the_whole_object,
            one_page_reads_its_parcels_and_places_what_they_cover,
            the_page_asked_for_is_published_before_its_parcel_has_arrived,
            an_entry_across_a_parcel_boundary_reads_both_parcels,
            a_revisit_of_a_held_parcel_reads_nothing_from_storage,
            a_parcel_is_let_go_once_every_entry_it_covers_is_present,
            a_parcel_is_not_kept_for_an_entry_this_device_does_not_map,
            a_parcel_of_a_container_that_left_the_current_set_is_let_go,
            a_parcel_is_let_go_once_the_entries_it_waits_for_are_witnessed_absent,
            letting_go_after_a_catch_up_drops_the_parcels_of_a_departed_container,
            a_kept_parcel_that_is_gone_or_damaged_is_read_again_with_a_finding,
            a_parcel_file_no_row_names_is_discarded_at_open,
            a_parcel_read_is_not_held_to_the_ciphertext_hash_and_a_whole_read_is,
            an_entry_of_no_bytes_is_placed_by_its_parcel,
            a_renamed_entry_is_fetched_whole_at_its_current_path,
            a_fetch_relocates_the_files_of_renamed_entries_before_it_places,
            a_renamed_entry_is_read_by_its_parcels_at_its_current_path,
            entries_of_no_bytes_are_each_fetched_whole_after_a_rename,
            entries_of_no_bytes_are_each_read_by_their_parcel_after_a_rename,
            an_entry_number_its_container_does_not_reach_is_refused,
            the_control_walks_list_no_container,
        );
    };
    (@cases $setup:expr => $($case:ident),+ $(,)?) => {
        $(
            #[tokio::test]
            async fn $case() {
                match $setup {
                    Some(fixture) => {
                        $crate::fetch_conformance::create_library(&fixture).await;
                        $crate::fetch_conformance::$case(&fixture).await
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
