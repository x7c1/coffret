/**
 * One piece of an Index Snapshot (spec: FM-11, FM-16): a contiguous range of
 * the Library's current Entries, in Entry Path order, with the Containers they
 * belong to — a control object of kind `0x05`, stored at
 * `piece-<generation>-<digest>.cfrt` (spec: FM-12) and never rewritten.
 *
 * Its payload carries `containers`, the Containers its Entries belong to and
 * no others, and `entries`, each Entry's `container` indexing the piece's own
 * `containers`, so a piece is read without any table but its own. Where its
 * range begins and ends is its manifest's to say.
 */

import { blake3 } from '@noble/hashes/blake3.js';

import type { ControlPayload } from './payload.js';
import { decodeCatalog, encodeCatalog } from './snapshotParts.js';
import { asCborMap, decodeCborExact, encodeCbor, requiredUint } from '../internal/cbor.js';
import { toHex } from '../internal/bytes.js';
import { fail } from '../errors.js';
import type { ContainerSummary } from '../model/containerSummary.js';
import type { EntryLocation } from '../model/entryLocation.js';
import type { MasterKeyEpoch } from '../model/masterKeyEpoch.js';
import { INDEX_SNAPSHOT_PIECE, fromWire, toWire } from '../internal/fieldNumbers.js';
import { purposeKeyBytes, type PurposeKey } from '../purposeKey.js';

/** The schema this package writes for a piece, and the lowest it reads. */
export const SNAPSHOT_PIECE_SCHEMA = 1n;

/** What a field of the wrong shape in this schema is reported as. */
const MALFORMED = 'malformed_snapshot_piece';

/** One piece of an Index Snapshot: a range of Entries and their Containers. */
export interface SnapshotPiece {
  /** The Containers the piece's Entries belong to, in Container ID order. */
  containers: ContainerSummary[];
  /** The piece's Entries, in Entry Path order; never empty. */
  entries: EntryLocation[];
}

/** Serializes a piece to the payload a control object of kind `0x05` carries. */
export function encodeSnapshotPiece(
  piece: SnapshotPiece,
  masterKeyEpoch: MasterKeyEpoch,
): ControlPayload {
  if (piece.entries.length === 0) {
    fail('piece_without_entries', 'a piece of an Index Snapshot holds no Entries');
  }
  const map = new Map<string, unknown>([['schema', SNAPSHOT_PIECE_SCHEMA]]);
  encodeCatalog(map, piece.containers, piece.entries);
  return {
    masterKeyEpoch,
    body: encodeCbor(
      toWire(map, INDEX_SNAPSHOT_PIECE, 'control_payload_encode_failed'),
      'control_payload_encode_failed',
    ),
  };
}

/**
 * Parses a piece out of the payload a control object of kind `0x05` carried:
 * the orders, every `container` index, at least one Entry, and every Container
 * holding one of them (spec: FM-16). The range its manifest gives it is held by
 * {@link requirePieceRange}.
 */
export function decodeSnapshotPiece(payload: ControlPayload): SnapshotPiece {
  const map = asCborMap(
    fromWire(decodeCborExact(payload.body, MALFORMED), INDEX_SNAPSHOT_PIECE),
    MALFORMED,
    'a piece payload',
  );
  const schema = requiredUint(map, 'schema', MALFORMED);
  if (schema < SNAPSHOT_PIECE_SCHEMA) {
    fail(
      'unsupported_snapshot_piece_schema',
      `unsupported Index Snapshot piece payload schema ${schema}`,
    );
  }
  const { containers, entries } = decodeCatalog(map, MALFORMED);
  if (entries.length === 0) {
    fail('piece_without_entries', 'a piece of an Index Snapshot holds no Entries');
  }
  const referenced = new Set(entries.map((location) => location.containerId.toHex()));
  containers.forEach((container, index) => {
    if (!referenced.has(container.id.toHex())) {
      fail('piece_container_unreferenced', `container ${index} of the piece holds none of its Entries`);
    }
  });
  return { containers, entries };
}

/**
 * The digest a piece's name carries and its manifest names it by
 * (spec: FM-12, FM-16): the BLAKE3-256 keyed hash, under the piece-name key,
 * of the piece's payload map without `master_key_epoch` in deterministic CBOR
 * (RFC 8949 §4.2.1), as 64 lowercase hex characters.
 *
 * The map is taken as the payload carries it and re-encoded with its keys
 * ordered, so two spellings of one content land on one digest.
 */
export function snapshotPieceDigest(nameKey: PurposeKey, payload: ControlPayload): string {
  const key = purposeKeyBytes(nameKey, 'index-snapshot-piece-name');
  const canonical = encodeCbor(
    decodeCborExact(payload.body, MALFORMED),
    'control_payload_encode_failed',
  );
  return toHex(blake3(canonical, { key }));
}
