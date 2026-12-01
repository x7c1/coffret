//! The [`Index`](crate::Index) contract, as tests.
//!
//! The Index caches the shared Catalog beside device-local records that
//! Storage cannot reconstruct. Every implementation must preserve that
//! boundary. Its cached state answers "which Container holds this",
//! and two devices whose catalogs disagree write Snapshots that disagree — so
//! the contract is one suite every implementation runs rather than one suite
//! per implementation.
//!
//! Each case takes an [`IndexUnderTest`] and asserts one piece of the contract;
//! [`index_conformance!`](crate::index_conformance!) turns the whole set into
//! ordinary `#[tokio::test]` functions in an adapter's test target.
//!
//! What the cases are really checking is one property in several shapes: the
//! cached Catalog is a pure function of the control state
//! applied to it, and the device-local half is untouched by that control state.
//! Replay against restore, this device's commit against another's replay of it,
//! and device state across both are the three faces of it.
//!
//! The module lives in the domain crate, next to the trait it is the contract
//! for, and touches no file of its own: it drives whatever catalog an adapter
//! hands it. It is behind the `conformance` feature so that only test targets
//! pay for it.

mod beside;
pub use beside::the_children_beside_a_bound_are_looked_up_in_order;

mod commit;
pub use commit::{
    a_refresh_another_process_got_to_first_is_completed,
    a_refresh_lands_where_a_replay_of_its_record_does,
    a_refresh_marks_its_files_present_and_clears_its_spools,
};

mod containers;
pub use containers::the_containers_named_are_looked_up_by_id;

mod envelopes;
pub use envelopes::{
    a_new_epoch_replaces_every_kept_envelope,
    a_record_removing_a_segment_that_is_not_live_is_refused,
    the_envelopes_of_every_live_segment_are_kept_side_by_side,
    the_envelopes_of_the_generation_the_checkpoint_names_are_kept,
    the_next_generation_replaces_every_kept_envelope,
    the_verified_replicas_are_kept_in_place_of_the_ones_before,
};

mod counts;
pub use counts::the_current_entries_are_counted;

mod device_state;
pub use device_state::{
    a_batch_is_marked_attempted_together,
    a_batch_keeps_every_slot_it_attempted_until_its_last_row_goes,
    a_file_left_behind_by_the_library_is_reported,
    a_folder_is_whole_where_nothing_directly_in_it_is_remote,
    a_forgotten_row_is_gone_and_forgetting_twice_succeeds,
    a_held_parcel_is_recorded_until_it_is_let_go, a_mapping_is_kept_once_per_prefix,
    a_mapping_round_trips_its_root_identity, a_materialization_keeps_the_hash_it_was_recorded_with,
    a_refresh_releases_the_reservations_its_batch_packs, a_replay_leaves_device_state_alone,
    a_reservation_is_in_progress_until_it_is_marked_received,
    a_reservation_is_kept_in_order_until_it_is_released, a_restore_leaves_device_state_alone,
    a_spool_is_recorded_until_its_row_is_cleared,
    a_spooling_row_becomes_spooled_when_its_file_completes,
    a_spooling_row_that_names_an_object_is_refused,
    one_containers_held_parcels_are_looked_up_by_id, only_a_file_this_device_had_can_go_absent,
    the_entries_absent_under_a_prefix_are_the_ones_not_on_disk,
    the_present_rows_in_a_folder_are_the_ones_directly_in_it,
    the_present_rows_outside_some_folders_are_the_remainder,
};

mod filter;
pub use filter::{
    the_filter_answers_as_the_full_scan_does, the_filter_keeps_its_names_until_the_catalog_changes,
};

mod fixtures;

mod folder_figures;
pub use folder_figures::{
    assert_folder_figures_recount, the_folder_figures_add_up_to_what_lies_below,
};

mod identity;
pub use identity::{
    a_departed_file_is_forgotten_where_a_rename_brings_another_entry,
    a_record_of_an_entry_standing_elsewhere_waits_for_it, a_relocated_record_follows_its_file,
    a_restore_carries_a_record_over_to_a_replacement,
    a_restore_past_a_swap_and_a_removal_claims_neither_entry,
    an_addition_after_a_removal_is_not_the_departed_files_entry,
};

mod index_under_test;
pub use index_under_test::IndexUnderTest;

mod paths;
pub use paths::{
    a_prefix_covers_a_subtree_and_stops_at_the_separator,
    a_prefix_reports_only_what_this_device_materialized, case_distinguishes_two_entry_paths,
    the_containers_under_a_prefix_are_reported_once, width_variants_are_two_entry_paths,
};

mod pieces;
pub use pieces::{
    a_recut_reaches_the_pieces_a_cut_from_scratch_does, a_replay_marks_the_ranges_it_changes,
    a_restore_marks_only_the_ranges_it_changes,
    an_adopted_checkpoint_leaves_the_pieces_it_is_made_of,
    no_pieces_are_kept_until_a_list_of_the_checkpoint_is,
    the_entries_between_two_paths_are_listed_in_order,
};

mod refusals;
pub use refusals::{
    a_record_already_applied_is_refused_and_the_checkpoint_stands,
    a_refresh_of_a_record_already_applied_records_nothing,
    a_refused_operation_leaves_the_whole_catalog_as_it_was, one_container_added_twice_is_refused,
    two_entries_at_one_path_are_refused,
};

mod renames;
pub use renames::{
    a_containers_entries_are_listed_by_number_at_their_current_paths,
    a_deposit_time_survives_a_replay_a_rename_and_a_restore,
    a_folders_worth_of_renames_lands_in_one_record,
    a_record_below_the_checkpoint_is_refused_and_changes_nothing,
    a_rename_changes_one_files_current_path,
    a_rename_in_a_container_that_is_not_current_is_refused,
    a_rename_in_a_container_the_record_removes_is_refused,
    a_rename_inside_a_pack_leaves_its_neighbours, a_rename_of_a_derived_entry_is_refused,
    a_rename_onto_a_standing_entry_is_refused, a_rename_onto_the_records_own_addition_is_refused,
    a_rename_past_the_entry_table_is_refused, a_rename_that_changes_nothing_is_refused,
    a_replay_with_renames_reaches_what_a_restore_and_the_rest_would,
    a_restore_past_a_rename_marks_the_file_to_follow_it,
    a_restore_past_the_removal_forgets_the_file_under_a_renamed_entry,
    the_captured_path_stands_apart_exactly_where_a_rename_leaves_it,
    the_file_of_a_removed_entry_is_forgotten_under_a_renamed_one,
    the_file_of_a_removed_entry_stops_waiting_for_it,
    the_file_of_a_renamed_entry_waits_to_follow_it, two_entries_swap_their_names_in_one_record,
    two_renames_onto_one_path_are_refused,
};

mod replay;
pub use replay::{
    a_birth_time_survives_a_replay_and_a_query, a_captured_path_survives_a_replay_and_a_restore,
    a_fresh_index_stands_at_no_committed_state, a_replay_reaches_what_a_restore_of_the_head_would,
    a_restore_replaces_the_whole_catalog, a_restore_round_trips_through_a_checkpoint,
    an_entry_number_survives_a_replay_and_a_restore,
    removing_a_container_removes_the_entries_it_held,
    the_library_name_is_the_latest_one_a_record_carried,
};

mod stored_form;
pub use stored_form::StoredForm;

/// Declares the whole Index conformance suite as tests of the calling crate.
///
/// The argument is an expression, evaluated afresh inside each generated test,
/// that awaits an `Option<`[`IndexUnderTest`]`>`: `Some` with two empty,
/// independent catalogs to run the case against, or `None` to skip it because
/// this implementation cannot be reached in this environment.
///
/// The calling crate needs `tokio` with its `macros` and `rt` features among
/// its dev-dependencies, since the cases are async.
///
/// ```ignore
/// coffret_usecase::index_conformance!(my_fixture().await);
/// ```
#[macro_export]
macro_rules! index_conformance {
    ($setup:expr) => {
        $crate::index_conformance!(@cases $setup =>
            a_fresh_index_stands_at_no_committed_state,
            the_envelopes_of_the_generation_the_checkpoint_names_are_kept,
            the_next_generation_replaces_every_kept_envelope,
            a_new_epoch_replaces_every_kept_envelope,
            the_envelopes_of_every_live_segment_are_kept_side_by_side,
            a_record_removing_a_segment_that_is_not_live_is_refused,
            the_verified_replicas_are_kept_in_place_of_the_ones_before,
            no_pieces_are_kept_until_a_list_of_the_checkpoint_is,
            a_replay_marks_the_ranges_it_changes,
            a_restore_marks_only_the_ranges_it_changes,
            an_adopted_checkpoint_leaves_the_pieces_it_is_made_of,
            the_entries_between_two_paths_are_listed_in_order,
            a_recut_reaches_the_pieces_a_cut_from_scratch_does,
            a_restore_round_trips_through_a_checkpoint,
            a_restore_replaces_the_whole_catalog,
            a_replay_reaches_what_a_restore_of_the_head_would,
            a_birth_time_survives_a_replay_and_a_query,
            a_captured_path_survives_a_replay_and_a_restore,
            an_entry_number_survives_a_replay_and_a_restore,
            a_deposit_time_survives_a_replay_a_rename_and_a_restore,
            removing_a_container_removes_the_entries_it_held,
            the_library_name_is_the_latest_one_a_record_carried,
            a_refresh_lands_where_a_replay_of_its_record_does,
            a_refresh_another_process_got_to_first_is_completed,
            a_refresh_marks_its_files_present_and_clears_its_spools,
            a_restore_leaves_device_state_alone,
            a_replay_leaves_device_state_alone,
            a_file_left_behind_by_the_library_is_reported,
            only_a_file_this_device_had_can_go_absent,
            the_entries_absent_under_a_prefix_are_the_ones_not_on_disk,
            a_folder_is_whole_where_nothing_directly_in_it_is_remote,
            the_present_rows_outside_some_folders_are_the_remainder,
            the_present_rows_in_a_folder_are_the_ones_directly_in_it,
            a_materialization_keeps_the_hash_it_was_recorded_with,
            a_forgotten_row_is_gone_and_forgetting_twice_succeeds,
            a_mapping_is_kept_once_per_prefix,
            a_mapping_round_trips_its_root_identity,
            a_spool_is_recorded_until_its_row_is_cleared,
            a_spooling_row_becomes_spooled_when_its_file_completes,
            a_spooling_row_that_names_an_object_is_refused,
            a_batch_is_marked_attempted_together,
            a_batch_keeps_every_slot_it_attempted_until_its_last_row_goes,
            a_held_parcel_is_recorded_until_it_is_let_go,
            one_containers_held_parcels_are_looked_up_by_id,
            a_reservation_is_kept_in_order_until_it_is_released,
            a_reservation_is_in_progress_until_it_is_marked_received,
            a_refresh_releases_the_reservations_its_batch_packs,
            case_distinguishes_two_entry_paths,
            width_variants_are_two_entry_paths,
            a_prefix_covers_a_subtree_and_stops_at_the_separator,
            the_containers_under_a_prefix_are_reported_once,
            the_containers_named_are_looked_up_by_id,
            the_children_beside_a_bound_are_looked_up_in_order,
            the_current_entries_are_counted,
            a_prefix_reports_only_what_this_device_materialized,
            two_entries_at_one_path_are_refused,
            one_container_added_twice_is_refused,
            a_record_already_applied_is_refused_and_the_checkpoint_stands,
            a_refresh_of_a_record_already_applied_records_nothing,
            a_record_below_the_checkpoint_is_refused_and_changes_nothing,
            a_refused_operation_leaves_the_whole_catalog_as_it_was,
            a_rename_changes_one_files_current_path,
            a_rename_inside_a_pack_leaves_its_neighbours,
            a_folders_worth_of_renames_lands_in_one_record,
            two_entries_swap_their_names_in_one_record,
            a_containers_entries_are_listed_by_number_at_their_current_paths,
            the_captured_path_stands_apart_exactly_where_a_rename_leaves_it,
            a_replay_with_renames_reaches_what_a_restore_and_the_rest_would,
            the_file_of_a_renamed_entry_waits_to_follow_it,
            the_file_of_a_removed_entry_stops_waiting_for_it,
            the_file_of_a_removed_entry_is_forgotten_under_a_renamed_one,
            a_restore_past_a_rename_marks_the_file_to_follow_it,
            a_restore_past_the_removal_forgets_the_file_under_a_renamed_entry,
            a_rename_in_a_container_that_is_not_current_is_refused,
            a_rename_in_a_container_the_record_removes_is_refused,
            a_rename_past_the_entry_table_is_refused,
            a_rename_that_changes_nothing_is_refused,
            a_rename_of_a_derived_entry_is_refused,
            a_rename_onto_a_standing_entry_is_refused,
            two_renames_onto_one_path_are_refused,
            a_rename_onto_the_records_own_addition_is_refused,
            a_departed_file_is_forgotten_where_a_rename_brings_another_entry,
            an_addition_after_a_removal_is_not_the_departed_files_entry,
            a_restore_past_a_swap_and_a_removal_claims_neither_entry,
            a_restore_carries_a_record_over_to_a_replacement,
            a_record_of_an_entry_standing_elsewhere_waits_for_it,
            a_relocated_record_follows_its_file,
            the_folder_figures_add_up_to_what_lies_below,
            the_filter_answers_as_the_full_scan_does,
            the_filter_keeps_its_names_until_the_catalog_changes,
        );
    };
    (@cases $setup:expr => $($case:ident),+ $(,)?) => {
        $(
            #[tokio::test]
            async fn $case() {
                match $setup {
                    Some(fixture) => $crate::index_conformance::$case(&fixture).await,
                    None => eprintln!(
                        concat!(
                            "skipping ",
                            stringify!($case),
                            ": no Index is configured in this environment",
                        ),
                    ),
                }
            }
        )+
    };
}
