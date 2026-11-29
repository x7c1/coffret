/**
 * The whole form of an Index Snapshot, ordinary and epoch-activating: the
 * payload of schema 4 and 5, which carries the whole catalog in one object
 * (spec: FM-16). The manifest and its pieces replace it
 * (`indexSnapshotManifest.ts`, `snapshotPiece.ts`); a reader still takes it, and
 * every writer still writes it until checkpoints write manifests.
 *
 * A Snapshot is the Index of the whole Library at one committed state: the
 * checkpoint it stands at (spec: CK-1, CK-2, CK-3), every current Container, and
 * every current Entry with the Container that holds it. Both Snapshot kinds
 * carry that same content, and the activation kind carries beyond it the two
 * fields that say which head it fenced (spec: MR-2) — so one schema serves both,
 * and which of them an object is stays where FM-11 put it: in the authenticated
 * header.
 *
 * An Entry names its Container by index into `containers` rather than by ID,
 * because a Library holds far more Entries than Containers and the 16-byte ID
 * would otherwise be repeated once per Entry. That index is the one thing a
 * reader has to check beyond the field shapes: an index past the end of
 * `containers` is a Snapshot that cannot be read back into an Index at all.
 *
 * Beside it each Entry carries `entry`, its entry number in that Container's
 * table (spec: FM-9). The Snapshot's own order is the Entry Path order, so the
 * position would otherwise be lost. And each carries `deposited_at`, when the
 * content now at its path was deposited into the Library, which a catalog
 * rebuilt from the Snapshot holds exactly as the records left it (spec: FM-16).
 *
 * What a Snapshot never carries is device state (spec: CK-7) — including which
 * checkpoint object an Index adopted, which is that Index's own provenance
 * rather than Library content, and has no field here to be written into.
 */

import type { ControlPayload } from './payload.js';
import { decodeCatalog, encodeCatalog, readActivation, writeActivation } from './snapshotParts.js';
import {
  asCborMap,
  decodeCborExact,
  encodeCbor,
  optionalText,
  optionalUint,
  requiredText,
  requiredUint,
  type CborMap,
} from '../internal/cbor.js';
import { fail } from '../errors.js';
import { Generation } from '../model/generation.js';
import { requireKeyringCommitment } from '../model/indexCheckpoint.js';
import type { ControlObjectKind } from '../model/kinds.js';
import type { SnapshotContent } from '../model/snapshotContent.js';
import { requireLibraryName } from '../model/libraryName.js';
import { INDEX_SNAPSHOT, fromWire, toWire } from '../internal/fieldNumbers.js';

/**
 * The schema this package writes for an Index Snapshot payload (spec: FM-16):
 * 5, the first whose Snapshots may carry `library_name`.
 *
 * Not what a reader refuses below: that is
 * {@link INDEX_SNAPSHOT_LOWEST_READ_SCHEMA}, so that a later build writing a
 * new field under a higher schema goes on reading the Snapshots written before
 * it.
 */
export const INDEX_SNAPSHOT_SCHEMA = 5n;

/**
 * The lowest schema a reader accepts: 4, the first whose Entries carry
 * `deposited_at` (spec: FM-16).
 *
 * A Snapshot of an earlier schema lacks the deposit time of every Entry it
 * lists, and the records it checkpoints lack it too, so nothing could supply
 * one: it is refused as a schema this package does not read. A Snapshot of
 * schema 4 was written before a checkpoint could carry a name, and reads as one
 * that carries none.
 */
export const INDEX_SNAPSHOT_LOWEST_READ_SCHEMA = 4n;

/** What a field of the wrong shape in this schema is reported as. */
const MALFORMED = 'malformed_index_snapshot';


/**
 * What an activation Index Snapshot carries beyond the checkpoint (spec: MR-2).
 *
 * An activation Snapshot wins a head's commit slot instead of a Journal record,
 * which is what atomically fences the writers still on the old epoch
 * (spec: CP-3). These two fields record that act: which head was fenced, and
 * the slot the fence was won at.
 */
export interface SnapshotActivation {
  /**
   * The generation of the head whose commit slot this activation consumed.
   *
   * It is one less than the Snapshot's own generation, which the header carries
   * (spec: FM-13); it is stated here because the payload has to be able to
   * disagree with the header for a reader to catch a Snapshot that was moved.
   */
  baseHeadGeneration: Generation;
  /**
   * The Storage's own opaque token for that slot, absent where the provider
   * mints none (spec: CP-2, CP-15).
   *
   * A name-keyed Storage persists no token at all, so this being absent says
   * nothing about which kind of Snapshot this is; `baseHeadGeneration` is what
   * must agree with the header's kind.
   */
  activationSlot?: string;
}

/** One Index Snapshot payload: the Library-wide content, activation or not. */
export interface IndexSnapshotPayload {
  /** The Library-wide content this Snapshot holds (spec: CK-7). */
  content: SnapshotContent;
  /** Set on an activation Snapshot, absent on an ordinary one (spec: MR-2). */
  activation?: SnapshotActivation;
}

/**
 * Which control-object kind a payload has to be framed as (spec: FM-11).
 *
 * The two kinds share this schema, so the kind follows from whether the
 * activation fields are there rather than from a flag a caller could set against
 * them.
 */
export function indexSnapshotKind(payload: IndexSnapshotPayload): ControlObjectKind {
  return payload.activation === undefined ? 'index-snapshot' : 'activation-snapshot';
}

/**
 * Serializes an Index Snapshot to the payload a control object carries
 * (spec: FM-16).
 *
 * The epoch comes off the checkpoint, so the payload the framing seals and the
 * content it was made from cannot name two different Master Keys
 * (spec: CK-3, FM-13).
 *
 * Putting `containers` in Container ID order and `entries` in Entry Path order
 * happens here, whatever order the Index that produced this content reported
 * them in.
 */
export function encodeIndexSnapshot(payload: IndexSnapshotPayload): ControlPayload {
  const { checkpoint } = payload.content;
  const keyring = requireKeyringCommitment(checkpoint.keyring);

  const map = new Map<string, unknown>([
    ['schema', INDEX_SNAPSHOT_SCHEMA],
    ['head_generation', checkpoint.headGeneration.value],
    ['journal_generation', checkpoint.journalGeneration.value],
  ]);
  if (checkpoint.nextCommitSlot !== undefined) {
    map.set('next_commit_slot', checkpoint.nextCommitSlot);
  }
  map.set('keyring_generation', keyring.generation.value);
  map.set('keyring_replica_count', BigInt(keyring.replicaCount));
  map.set('keyring_set_digest', keyring.setDigest);
  encodeCatalog(map, payload.content.containers, payload.content.entries);
  // Where the records it checkpoints named the Library, so that pruning them
  // does not lose the name (spec: FM-16).
  if (payload.content.libraryName !== undefined) {
    map.set(
      'library_name',
      requireLibraryName(payload.content.libraryName, 'control_payload_encode_failed'),
    );
  }

  writeActivation(map, payload.activation);

  return {
    masterKeyEpoch: checkpoint.masterKeyEpoch,
    body: encodeCbor(
      toWire(map, INDEX_SNAPSHOT, 'control_payload_encode_failed'),
      'control_payload_encode_failed',
    ),
  };
}

/**
 * Parses an Index Snapshot out of the payload a control object carried
 * (spec: FM-16).
 *
 * `kind` is what the object's authenticated header declared, and it decides
 * which payload this may be: the activation fields belong to `0x04` alone, so an
 * ordinary Snapshot carrying them and an activation Snapshot without them are
 * both rejected. That is the whole of the cross-check between the header and the
 * payload, and it is why a misfiled Snapshot cannot be read as the other kind.
 *
 * The array orders and every `container` index are verified rather than
 * repaired, for the reason FM-16 gives.
 *
 * A Snapshot of a schema below this package's is refused with
 * `unsupported_index_snapshot_schema`: its Entries carry no deposit time
 * (spec: FM-16).
 */
export function decodeIndexSnapshot(
  payload: ControlPayload,
  kind: ControlObjectKind,
): IndexSnapshotPayload {
  if (kind !== 'index-snapshot' && kind !== 'activation-snapshot') {
    fail('not_an_index_snapshot_kind', `a control object of kind ${kind} is no Index Snapshot`);
  }
  const map = asCborMap(
    fromWire(decodeCborExact(payload.body, MALFORMED), INDEX_SNAPSHOT),
    MALFORMED,
    'an Index Snapshot payload',
  );
  return decodeWholeSnapshot(map, payload, kind);
}

/**
 * {@link decodeIndexSnapshot} over a body already read: for the reader of both
 * forms, which reads the body once to learn which form it holds.
 *
 * A body naming a `required_schema` above the schema this form implements is a
 * manifest, or something newer still, and is refused as needing a newer build
 * rather than read as a whole Snapshot with its catalog missing (spec: FM-9,
 * FM-16).
 */
export function decodeWholeSnapshot(
  map: CborMap,
  payload: ControlPayload,
  kind: ControlObjectKind,
): IndexSnapshotPayload {
  const activating = kind === 'activation-snapshot';
  const schema = requiredUint(map, 'schema', MALFORMED);
  if (schema < INDEX_SNAPSHOT_LOWEST_READ_SCHEMA) {
    fail('unsupported_index_snapshot_schema', `unsupported Index Snapshot payload schema ${schema}`);
  }
  const required = optionalUint(map, 'required_schema', MALFORMED);
  if (required !== undefined && required > INDEX_SNAPSHOT_SCHEMA) {
    fail(
      'index_snapshot_needs_newer_build',
      `the Index Snapshot needs a reader of schema ${required}, and this build implements ${INDEX_SNAPSHOT_SCHEMA}`,
    );
  }
  const { containers, entries } = decodeCatalog(map, MALFORMED);

  const content: SnapshotContent = {
    checkpoint: {
      masterKeyEpoch: payload.masterKeyEpoch,
      headGeneration: Generation.of(requiredUint(map, 'head_generation', MALFORMED)),
      journalGeneration: Generation.of(requiredUint(map, 'journal_generation', MALFORMED)),
      keyring: requireKeyringCommitment({
        generation: Generation.of(requiredUint(map, 'keyring_generation', MALFORMED)),
        replicaCount: Number(requiredUint(map, 'keyring_replica_count', MALFORMED)),
        setDigest: requiredText(map, 'keyring_set_digest', MALFORMED),
      }),
    },
    containers,
    entries,
  };
  const nextCommitSlot = optionalText(map, 'next_commit_slot', MALFORMED);
  if (nextCommitSlot !== undefined) {
    content.checkpoint.nextCommitSlot = nextCommitSlot;
  }
  const libraryName = optionalText(map, 'library_name', MALFORMED);
  if (libraryName !== undefined) {
    content.libraryName = requireLibraryName(libraryName, MALFORMED);
  }

  const activation = readActivation(map, activating, MALFORMED);
  return activation === undefined ? { content } : { content, activation };
}
