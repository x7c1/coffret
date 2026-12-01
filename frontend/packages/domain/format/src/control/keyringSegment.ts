/**
 * The map one Keyring segment's adoption tuple is recorded with, which a
 * Journal record's `keyring_added` and an Index Snapshot manifest's
 * `keyring_segments` spell identically (spec: FM-15, FM-16): generation,
 * replica count, and set digest, as a Keyring generation is named by
 * (spec: FM-17).
 */

import { requiredText, requiredUint, type CborMap } from '../internal/cbor.js';
import type { CoffretErrorCode } from '../errors.js';
import { Generation } from '../model/generation.js';
import { requireKeyringCommitment, type KeyringCommitment } from '../model/indexCheckpoint.js';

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
  return compareGenerations(left.generation, right.generation);
}

/** The order of a list of generations. */
export function compareGenerations(left: Generation, right: Generation): number {
  return left.value < right.value ? -1 : left.value > right.value ? 1 : 0;
}
