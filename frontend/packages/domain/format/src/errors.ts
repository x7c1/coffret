/**
 * Everything that can go wrong writing or reading a coffret object.
 *
 * The codes are the stable part: a caller branches on `code`, never on the
 * message. The header-shape codes are raised before any key is touched, so an
 * object that is not a Container v1 — or not a control object v1 — at all stays
 * distinguishable from one that is but fails to open.
 */
export type CoffretErrorCode =
  // Domain values
  | 'invalid_byte_length'
  | 'invalid_hex_digit'
  | 'invalid_hex_length'
  | 'epoch_out_of_range'
  | 'generation_out_of_range'
  | 'invalid_replica_position'
  | 'invalid_replica_count'
  | 'invalid_set_digest'
  | 'invalid_piece_digest'
  | 'value_out_of_range'
  // Container framing
  | 'header_too_short'
  | 'unknown_magic'
  | 'unsupported_version'
  | 'reserved_not_zero'
  | 'invalid_chunk_size'
  | 'truncated'
  | 'missing_chunks'
  | 'authentication_failed'
  | 'malformed_meta'
  | 'meta_encode_failed'
  | 'unsupported_meta_schema'
  // A meta section is longer than a Container may carry (MAX_META_LENGTH). Both
  // ends raise it: the encoder refuses to lay out a Container whose entry table
  // would need more, and the decoder refuses a header that declares more,
  // before anything is sized by the declaration (spec: FM-2).
  | 'meta_section_too_long'
  | 'empty_entry_table'
  | 'entry_table_not_contiguous'
  // An Entry Path in a decoded entry table is not NFC (spec: EP-1).
  | 'unnormalized_entry_path'
  // An Entry Path a decoded object carries is not in the shape EP-2 spells.
  | 'malformed_entry_path'
  | 'stream_too_long'
  | 'plaintext_length_mismatch'
  | 'non_zero_padding'
  | 'non_zero_meta_padding'
  | 'meta_padding_length_mismatch'
  | 'content_hash_mismatch'
  // Control objects
  | 'control_header_too_short'
  | 'unknown_control_magic'
  | 'unsupported_control_version'
  | 'unknown_control_object_kind'
  | 'missing_control_payload'
  // A control object is longer than one of its kind may be
  // (maxControlObjectLength). Both ends raise it: the encoder refuses to lay
  // out an object past its kind's ceiling, and the decoder refuses one it is
  // handed, before its payload is opened (spec: FM-11).
  | 'control_object_too_long'
  | 'wrong_purpose_key'
  | 'malformed_object_name'
  | 'control_object_kind_not_admitted'
  | 'object_name_mismatch'
  | 'malformed_control_payload'
  | 'control_payload_not_a_map'
  | 'non_zero_control_padding'
  | 'control_padding_length_mismatch'
  | 'missing_master_key_epoch'
  | 'control_payload_encode_failed'
  | 'control_payload_too_long'
  // Control-object payload schemas
  | 'malformed_journal_record'
  | 'unsupported_journal_record_schema'
  | 'journal_record_needs_newer_build'
  | 'journal_record_prev_mismatch'
  | 'malformed_index_snapshot'
  | 'unsupported_index_snapshot_schema'
  | 'index_snapshot_needs_newer_build'
  | 'malformed_snapshot_piece'
  | 'unsupported_snapshot_piece_schema'
  | 'piece_digest_mismatch'
  | 'piece_entry_count_mismatch'
  | 'piece_entry_outside_range'
  | 'piece_container_unreferenced'
  | 'pieces_disagree_on_container'
  | 'pieces_do_not_match_manifest'
  | 'piece_without_entries'
  | 'piece_newer_than_checkpoint'
  | 'activation_lists_earlier_piece'
  | 'keyring_segment_not_live'
  | 'keyring_segment_not_newer'
  | 'malformed_keyring_replica'
  | 'unsupported_keyring_replica_schema'
  | 'keyring_element_marker_not_true'
  | 'keyring_element_without_envelope_or_marker'
  | 'keyring_element_with_envelope_and_marker'
  | 'control_payload_out_of_order'
  | 'snapshot_entry_without_container'
  | 'dangling_container_index'
  | 'activation_field_on_ordinary_snapshot'
  | 'activation_snapshot_field_missing'
  | 'not_an_index_snapshot_kind'
  // Two Snapshot entries name one Container and entry number (spec: FM-16).
  | 'snapshot_names_one_entry_twice'
  // A rename gives an Entry a path in the derived namespace (spec: FM-15).
  | 'rename_into_reserved_namespace'
  // Stored Master Key
  | 'unknown_stored_master_key_magic'
  | 'unsupported_stored_master_key_version'
  | 'stored_master_key_length_mismatch'
  | 'invalid_argon2_params'
  // A stored Master Key records, or a writer asks for, an Argon2id cost above
  // ARGON2_PARAMS_CEILING. Raised before any derivation, so the Passphrase was
  // never checked: never read it as 'authentication_failed' (spec: KD-9).
  | 'argon2_cost_above_ceiling'
  | 'passphrase_derivation_failed'
  // Recovery Code
  | 'recovery_code_missing_separator'
  | 'recovery_code_empty_prefix'
  | 'recovery_code_invalid_prefix_character'
  | 'recovery_code_invalid_character'
  | 'recovery_code_mixed_case'
  | 'recovery_code_checksum_failed'
  | 'unknown_recovery_code_prefix'
  | 'recovery_code_length_mismatch'
  | 'non_zero_recovery_code_padding'
  | 'unsupported_recovery_code_version'
  // Environment
  | 'entropy_unavailable';

/** The one error type this package throws. */
export class CoffretFormatError extends Error {
  /** Which failure this is, for callers to branch on. */
  readonly code: CoffretErrorCode;

  constructor(code: CoffretErrorCode, message: string, options?: ErrorOptions) {
    super(message, options);
    this.name = 'CoffretFormatError';
    this.code = code;
  }
}

/** Raises a [`CoffretFormatError`], for use where an expression is wanted. */
export function fail(code: CoffretErrorCode, message: string, options?: ErrorOptions): never {
  throw new CoffretFormatError(code, message, options);
}
