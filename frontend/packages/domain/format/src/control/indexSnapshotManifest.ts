/**
 * The manifest of an Index Snapshot, ordinary and epoch-activating
 * (spec: FM-16): the checkpoint it stands at — with the live Keyring segments
 * in place of one Keyring tuple — the Library name, and the list of the pieces
 * that together hold every current Entry, each by the Entry Path its range
 * starts at, the generation and digest its name is spelled from, and its Entry
 * count. The pieces are in path order and their ranges do not overlap.
 *
 * {@link decodeCheckpoint} reads an object of the two Snapshot kinds, and
 * refuses the whole-Library Snapshot of schema 4 and 5 — one object carrying
 * every Entry — as a form this package no longer reads.
 */

import { comparePaths, requireStrictlyIncreasing } from './canonicalOrder.js';
import { MAX_INDEX_SNAPSHOT_MANIFEST_LENGTH } from './ceiling.js';
import { CONTROL_HEADER_LENGTH } from './header.js';
import { compareSegments, decodeKeyringSegment, encodeKeyringSegment } from './keyringSegment.js';
import { indexSnapshotPieceName, type ControlObjectName } from './objectName.js';
import { encodeControlPayload, type ControlPayload } from './payload.js';
import { readActivation, writeActivation, type SnapshotActivation } from './snapshotParts.js';
import type { SnapshotPiece } from './snapshotPiece.js';
import {
  asCborMap,
  decodeCborExact,
  encodeCbor,
  optionalText,
  optionalUint,
  requiredArray,
  requiredText,
  requiredUint,
} from '../internal/cbor.js';
import { storedPath } from '../internal/entryFields.js';
import { fail } from '../errors.js';
import { Generation } from '../model/generation.js';
import type { KeyringCommitment } from '../model/indexCheckpoint.js';
import type { ControlObjectKind } from '../model/kinds.js';
import type { MasterKeyEpoch } from '../model/masterKeyEpoch.js';
import { requireLibraryName } from '../model/libraryName.js';
import { INDEX_SNAPSHOT, fromWire, toWire } from '../internal/fieldNumbers.js';
import { TAG_LENGTH } from '../internal/aead.js';

/** The schema this package writes for a manifest, and the one it implements. */
export const INDEX_SNAPSHOT_MANIFEST_SCHEMA = 6n;

/**
 * The lowest schema a reader accepts (spec: FM-16): 6, the first whose
 * Snapshots are manifests. A payload of an earlier schema is a whole-Library
 * Snapshot — or, below 4, one without deposit times — and is refused as a
 * schema this package does not read.
 */
export const INDEX_SNAPSHOT_LOWEST_READ_SCHEMA = 6n;

/** What every manifest names in `required_schema` (spec: FM-9, FM-16). */
export const INDEX_SNAPSHOT_MANIFEST_REQUIRED_SCHEMA_WRITTEN = 6n;

/** What a field of the wrong shape in this schema is reported as. */
const MALFORMED = 'malformed_index_snapshot';

/** One element of a manifest's `pieces` (spec: FM-16). */
export interface PieceReference {
  /** The Entry Path the piece's range starts at: the path of its first Entry. */
  firstPath: string;
  /** The generation of the checkpoint that first wrote the piece. */
  generation: Generation;
  /** The keyed digest of the piece's content, 64 lowercase hex characters. */
  digest: string;
  /** How many Entries the piece holds; never 0. */
  entryCount: bigint;
}

/** The checkpoint a manifest stands at, with the live Keyring segments. */
export interface ManifestCheckpoint {
  masterKeyEpoch: MasterKeyEpoch;
  headGeneration: Generation;
  journalGeneration: Generation;
  nextCommitSlot?: string;
  /** The live Keyring segments, in generation order (spec: FM-16, FM-17). */
  keyringSegments: KeyringCommitment[];
}

/** An Index Snapshot manifest (spec: FM-16). */
export interface IndexSnapshotManifest {
  checkpoint: ManifestCheckpoint;
  /** The pieces, in the order of the Entry Path each starts at. */
  pieces: PieceReference[];
  libraryName?: string;
  /** Set on an activation Snapshot, absent on an ordinary one (spec: MR-2). */
  activation?: SnapshotActivation;
}

/** The name a piece the manifest lists is stored under (spec: FM-12). */
export function pieceObjectName(reference: PieceReference): ControlObjectName {
  return indexSnapshotPieceName(reference.generation, reference.digest);
}

/** Which control-object kind a manifest has to be framed as (spec: FM-11). */
export function manifestKind(manifest: IndexSnapshotManifest): ControlObjectKind {
  return manifest.activation === undefined ? 'index-snapshot' : 'activation-snapshot';
}

/**
 * Serializes a manifest to the payload a control object of kind `0x03` or
 * `0x04` carries (spec: FM-16), the segments in generation order and the
 * pieces in path order, whatever order they were handed over in.
 *
 * The manifest is held to its own ceiling here (`control_object_too_long`),
 * which is lower than the kind's (spec: FM-11): a writer holds a manifest to
 * the lower one, so that a reader that lowers the kind's ceiling to it still
 * takes every manifest written.
 */
export function encodeIndexSnapshotManifest(manifest: IndexSnapshotManifest): ControlPayload {
  const { checkpoint } = manifest;
  const segments = [...checkpoint.keyringSegments].sort(compareSegments);
  const pieces = [...manifest.pieces].sort((left, right) =>
    comparePaths(left.firstPath, right.firstPath),
  );
  requirePieces(pieces, checkpoint.headGeneration, manifest.activation !== undefined);
  const map = new Map<string, unknown>([
    ['schema', INDEX_SNAPSHOT_MANIFEST_SCHEMA],
    ['head_generation', checkpoint.headGeneration.value],
    ['journal_generation', checkpoint.journalGeneration.value],
  ]);
  if (checkpoint.nextCommitSlot !== undefined) {
    map.set('next_commit_slot', checkpoint.nextCommitSlot);
  }
  map.set('keyring_segments', segments.map(encodeKeyringSegment));
  map.set(
    'pieces',
    pieces.map(
      (piece) =>
        new Map<string, unknown>([
          ['first_path', piece.firstPath],
          ['generation', piece.generation.value],
          ['digest', piece.digest],
          ['entry_count', piece.entryCount],
        ]),
    ),
  );
  if (manifest.libraryName !== undefined) {
    map.set(
      'library_name',
      requireLibraryName(manifest.libraryName, 'control_payload_encode_failed'),
    );
  }
  map.set('required_schema', INDEX_SNAPSHOT_MANIFEST_REQUIRED_SCHEMA_WRITTEN);
  writeActivation(map, manifest.activation);
  const payload: ControlPayload = {
    masterKeyEpoch: checkpoint.masterKeyEpoch,
    body: encodeCbor(
      toWire(map, INDEX_SNAPSHOT, 'control_payload_encode_failed'),
      'control_payload_encode_failed',
    ),
  };
  const length = CONTROL_HEADER_LENGTH + encodeControlPayload(payload).length + TAG_LENGTH;
  if (length > MAX_INDEX_SNAPSHOT_MANIFEST_LENGTH) {
    fail(
      'control_object_too_long',
      `a manifest of ${length} bytes exceeds the ${MAX_INDEX_SNAPSHOT_MANIFEST_LENGTH} bytes a manifest may be`,
    );
  }
  return payload;
}

/**
 * Parses an Index Snapshot manifest out of the payload a control object of kind
 * `kind` carried (spec: FM-16).
 *
 * A payload of a schema below 6 is a whole-Library Snapshot, which carried the
 * whole catalog in one object, and is a form this package no longer reads: it
 * is refused as `unsupported_index_snapshot_schema` before anything else it
 * holds is read.
 */
export function decodeCheckpoint(
  payload: ControlPayload,
  kind: ControlObjectKind,
): IndexSnapshotManifest {
  if (kind !== 'index-snapshot' && kind !== 'activation-snapshot') {
    fail('not_an_index_snapshot_kind', `a control object of kind ${kind} is no Index Snapshot`);
  }
  const map = asCborMap(
    fromWire(decodeCborExact(payload.body, MALFORMED), INDEX_SNAPSHOT),
    MALFORMED,
    'an Index Snapshot payload',
  );
  const schema = requiredUint(map, 'schema', MALFORMED);
  if (schema < INDEX_SNAPSHOT_LOWEST_READ_SCHEMA) {
    fail(
      'unsupported_index_snapshot_schema',
      `unsupported Index Snapshot payload schema ${schema}: a form this build no longer reads`,
    );
  }
  const required = optionalUint(map, 'required_schema', MALFORMED);
  if (required !== undefined && required > INDEX_SNAPSHOT_MANIFEST_SCHEMA) {
    fail(
      'index_snapshot_needs_newer_build',
      `the Index Snapshot needs a reader of schema ${required}, and this build implements ${INDEX_SNAPSHOT_MANIFEST_SCHEMA}`,
    );
  }
  if (required === undefined || required < INDEX_SNAPSHOT_MANIFEST_REQUIRED_SCHEMA_WRITTEN) {
    fail(
      MALFORMED,
      `a manifest names ${INDEX_SNAPSHOT_MANIFEST_REQUIRED_SCHEMA_WRITTEN} or above as its required_schema, found ${required ?? 'none'}`,
    );
  }

  const keyringSegments = requiredArray(map, 'keyring_segments', MALFORMED).map(
    (segment, index) =>
      decodeKeyringSegment(asCborMap(segment, MALFORMED, `segment ${index}`), MALFORMED),
  );
  requireStrictlyIncreasing('keyring_segments', keyringSegments, compareSegments);
  const headGeneration = Generation.of(requiredUint(map, 'head_generation', MALFORMED));
  const checkpoint: ManifestCheckpoint = {
    masterKeyEpoch: payload.masterKeyEpoch,
    headGeneration,
    journalGeneration: Generation.of(requiredUint(map, 'journal_generation', MALFORMED)),
    keyringSegments,
  };
  const nextCommitSlot = optionalText(map, 'next_commit_slot', MALFORMED);
  if (nextCommitSlot !== undefined) {
    checkpoint.nextCommitSlot = nextCommitSlot;
  }
  const pieces = requiredArray(map, 'pieces', MALFORMED).map((value, index) => {
    const piece = asCborMap(value, MALFORMED, `piece ${index}`);
    const reference: PieceReference = {
      firstPath: storedPath(piece, 'first_path', MALFORMED, 'first_path'),
      generation: Generation.of(requiredUint(piece, 'generation', MALFORMED)),
      digest: requiredText(piece, 'digest', MALFORMED),
      entryCount: requiredUint(piece, 'entry_count', MALFORMED),
    };
    // The name is spelled from the generation and the digest, so a digest of
    // any other spelling is refused as the name would refuse it.
    pieceObjectName(reference);
    return reference;
  });
  requirePieces(pieces, headGeneration, kind === 'activation-snapshot');

  const manifest: IndexSnapshotManifest = { checkpoint, pieces };
  const libraryName = optionalText(map, 'library_name', MALFORMED);
  if (libraryName !== undefined) {
    manifest.libraryName = requireLibraryName(libraryName, MALFORMED);
  }
  const activation = readActivation(map, kind === 'activation-snapshot', MALFORMED);
  if (activation !== undefined) {
    manifest.activation = activation;
  }
  return manifest;
}

/**
 * Holds a piece to the range its manifest gives it: the reference's Entry
 * count, its first Entry at the path the range starts at, and every Entry
 * before `next`, the path the next piece starts at (spec: FM-16).
 */
export function requirePieceRange(
  piece: SnapshotPiece,
  reference: PieceReference,
  next: string | undefined,
): void {
  if (BigInt(piece.entries.length) !== reference.entryCount) {
    fail(
      'piece_entry_count_mismatch',
      `the piece holds ${piece.entries.length} Entries, and its manifest says ${reference.entryCount}`,
    );
  }
  if (piece.entries[0].entry.path !== reference.firstPath) {
    fail('piece_entry_outside_range', 'entry 0 of the piece lies outside the range its manifest gives it');
  }
  const last = piece.entries.length - 1;
  if (next !== undefined && comparePaths(piece.entries[last].entry.path, next) >= 0) {
    fail(
      'piece_entry_outside_range',
      `entry ${last} of the piece lies outside the range its manifest gives it`,
    );
  }
}

/**
 * The pieces in path order, strictly, none empty and none newer than the head,
 * and, in an activation, none older either: a rotation writes every piece of
 * the new epoch for the activation Snapshot (spec: FM-13).
 */
function requirePieces(
  pieces: readonly PieceReference[],
  headGeneration: Generation,
  activating: boolean,
): void {
  requireStrictlyIncreasing('pieces', pieces, (left, right) =>
    comparePaths(left.firstPath, right.firstPath),
  );
  pieces.forEach((piece, index) => {
    if (piece.entryCount === 0n) {
      fail('piece_without_entries', `piece ${index} of the manifest holds no Entries`);
    }
    if (piece.generation.value > headGeneration.value) {
      fail(
        'piece_newer_than_checkpoint',
        `piece ${index} was first written at generation ${piece.generation}, after the head ${headGeneration} its manifest stands at`,
      );
    }
    if (activating && piece.generation.value < headGeneration.value) {
      fail(
        'activation_lists_earlier_piece',
        `piece ${index} of an activation was first written at generation ${piece.generation}, before the head ${headGeneration} the activation takes`,
      );
    }
  });
}
