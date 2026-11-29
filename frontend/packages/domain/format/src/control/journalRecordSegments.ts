/**
 * The segment form of a Journal record (schema 6): the Keyring segments the
 * commit added and the ones it removed, in place of one Keyring tuple
 * (spec: FM-15).
 *
 * `keyring_added` carries each added segment's adoption tuple, in generation
 * order; `keyring_removed` the generations of the segments it removed, in
 * order. A record may add and remove in one commit, which is how a segment is
 * replaced. The reader here takes both forms: a record of the whole-Keyring form reads as
 * the one Keyring tuple it names, "the live segments are this one".
 */

import { requireStrictlyIncreasing } from './canonicalOrder.js';
import type { ControlPayload } from './payload.js';
import {
  MALFORMED,
  readKeyringTuple,
  readRecord,
  sealRecord,
  writeRecordBody,
  type JournalRecordBody,
} from './journalRecord.js';
import { asCborMap, asUint, requiredArray, requiredText, requiredUint, type CborMap } from '../internal/cbor.js';
import { fail, type CoffretErrorCode } from '../errors.js';
import { Generation } from '../model/generation.js';
import { requireKeyringCommitment, type KeyringCommitment } from '../model/indexCheckpoint.js';

/**
 * The schema this package writes for a record of the segment form, and the one
 * this reader implements (spec: FM-15).
 */
export const SEGMENTED_JOURNAL_RECORD_SCHEMA = 6n;

/**
 * What every record of the segment form names in `required_schema`: 6. The
 * segments are must-understand (spec: FM-9, FM-15).
 */
export const SEGMENTED_JOURNAL_RECORD_REQUIRED_SCHEMA_WRITTEN = 6n;

/** What one commit did to the live Keyring segments (spec: FM-15). */
export interface KeyringSegmentChange {
  /** The segments the commit added, in generation order. */
  added: KeyringCommitment[];
  /** The generations of the segments the commit removed, in order. */
  removed: Generation[];
}

/** What one Journal record says about the Keyring, whichever form it is. */
export type KeyringSelection =
  | { form: 'whole'; commitment: KeyringCommitment }
  | { form: 'segments'; change: KeyringSegmentChange };

/** A Journal record of the segment form. */
export type SegmentedJournalRecord = JournalRecordBody & { keyring: KeyringSegmentChange };

/** A Journal record of either form. */
export type AnyJournalRecord = JournalRecordBody & { keyring: KeyringSelection };

/** One segment's adoption tuple as the map a record and a manifest carry it in. */
export function encodeKeyringSegment(segment: KeyringCommitment): Map<string, unknown> {
  const checked = requireKeyringCommitment(segment);
  return new Map<string, unknown>([
    ['generation', checked.generation.value],
    ['replica_count', BigInt(checked.replicaCount)],
    ['set_digest', checked.setDigest],
  ]);
}

/** One segment's adoption tuple read back. */
export function decodeKeyringSegment(map: CborMap, code: CoffretErrorCode): KeyringCommitment {
  return requireKeyringCommitment({
    generation: Generation.of(requiredUint(map, 'generation', code)),
    replicaCount: Number(requiredUint(map, 'replica_count', code)),
    setDigest: requiredText(map, 'set_digest', code),
  });
}

/** The order of a segment list: by generation, strictly. */
export function compareSegments(left: KeyringCommitment, right: KeyringCommitment): number {
  return left.generation.value < right.generation.value
    ? -1
    : left.generation.value > right.generation.value
      ? 1
      : 0;
}

/**
 * Serializes a record of the segment form to the payload a control object
 * carries (spec: FM-15). Both segment lists are written, empty where the
 * commit added or removed none.
 */
export function encodeSegmentedJournalRecord(record: SegmentedJournalRecord): ControlPayload {
  const map = new Map<string, unknown>([['schema', SEGMENTED_JOURNAL_RECORD_SCHEMA]]);
  const added = [...record.keyring.added].sort(compareSegments);
  requireStrictlyIncreasing('keyring_added', added, compareSegments);
  const removed = [...record.keyring.removed].sort((left, right) =>
    left.value < right.value ? -1 : left.value > right.value ? 1 : 0,
  );
  map.set('keyring_added', added.map(encodeKeyringSegment));
  map.set(
    'keyring_removed',
    removed.map((generation) => generation.value),
  );
  writeRecordBody(map, record);
  map.set('required_schema', SEGMENTED_JOURNAL_RECORD_REQUIRED_SCHEMA_WRITTEN);
  return sealRecord(map, record);
}

/**
 * Parses a Journal record of either form (spec: FM-15). Schema 6 or above is
 * the segment form, naming 6 or above as its required schema; schema 4 and 5
 * are the whole-Keyring form, read as the one tuple they name.
 */
export function decodeSegmentedJournalRecord(
  payload: ControlPayload,
  generation: Generation,
): AnyJournalRecord {
  return readRecord(
    payload,
    generation,
    SEGMENTED_JOURNAL_RECORD_SCHEMA,
    (map, schema, required): KeyringSelection => {
      if (schema < SEGMENTED_JOURNAL_RECORD_SCHEMA) {
        return { form: 'whole', commitment: readKeyringTuple(map) };
      }
      if (required < SEGMENTED_JOURNAL_RECORD_REQUIRED_SCHEMA_WRITTEN) {
        fail(
          MALFORMED,
          `a record of schema ${schema} names ${SEGMENTED_JOURNAL_RECORD_REQUIRED_SCHEMA_WRITTEN} or above as its required_schema, found ${required}`,
        );
      }
      const added = requiredArray(map, 'keyring_added', MALFORMED).map((segment, index) =>
        decodeKeyringSegment(asCborMap(segment, MALFORMED, `added segment ${index}`), MALFORMED),
      );
      requireStrictlyIncreasing('keyring_added', added, compareSegments);
      const removed = requiredArray(map, 'keyring_removed', MALFORMED).map((value) =>
        Generation.of(asUint(value, 'a removed Keyring segment', MALFORMED)),
      );
      requireStrictlyIncreasing('keyring_removed', removed, (left, right) =>
        left.value < right.value ? -1 : left.value > right.value ? 1 : 0,
      );
      return { form: 'segments', change: { added, removed } };
    },
  );
}
