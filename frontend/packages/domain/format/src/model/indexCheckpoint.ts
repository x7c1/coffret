import { fail } from '../errors.js';
import type { Generation } from './generation.js';

/**
 * The exact Keyring replica set a commit selected (spec: CP-10, KL-3).
 *
 * A replica set becomes committed only when a Journal commit or an epoch
 * activation names its whole tuple, and a candidate carrying any other
 * commitment is not selected even at the same generation. The tuple therefore
 * travels as one value; the Master Key epoch belongs to it too and is held once
 * by the record or the manifest this is part of (spec: CK-3). It is the adoption
 * tuple of one Keyring segment (spec: FM-15, FM-16).
 */
export interface KeyringCommitment {
  /** Which generation of the Keyring the committed set belongs to. */
  generation: Generation;
  /** How many replicas that generation declares (spec: KL-2). */
  replicaCount: number;
  /** The digest binding the canonical complete key table (spec: KL-1, CP-10). */
  setDigest: string;
}

/**
 * Checks a commitment crossing this package's boundary, in either direction.
 *
 * The digest is a non-empty lowercase hex token, the same spelling a replica's
 * object name carries it in (spec: FM-12) — two spellings of one digest would
 * name one replica set twice, while a commit selects a set by its exact tuple. A
 * count of zero declares no replica and so can never be complete (spec: KL-2).
 *
 * An encoder calls it too, unlike the readers of the fields around it: the
 * commitment is a plain interface here rather than a value that cannot be built
 * wrong, so a caller can hand an encoder one that every decoder — this package's
 * and the Rust implementation's — would refuse. Catching it on the way out
 * raises the same code the way in raises, at the device that could still fix it.
 */
export function requireKeyringCommitment(commitment: KeyringCommitment): KeyringCommitment {
  if (commitment.replicaCount <= 0 || !Number.isSafeInteger(commitment.replicaCount)) {
    fail('invalid_replica_count', 'a Keyring replica set declares at least one replica');
  }
  if (!/^[0-9a-f]+$/.test(commitment.setDigest)) {
    fail(
      'invalid_set_digest',
      `${JSON.stringify(commitment.setDigest)} is not a lowercase hex Keyring digest`,
    );
  }
  return commitment;
}
