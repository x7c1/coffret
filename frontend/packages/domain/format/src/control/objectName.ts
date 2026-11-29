/**
 * The names control objects are stored under (spec: FM-12).
 *
 * ```text
 * head-<generation>.cfrt                                 a link in the control-head chain
 * idx-<generation>.cfrt                                  an ordinary Index Snapshot
 * key-<generation>-<set_digest>-r<index>-of-<count>.cfrt  a Keyring replica
 * ```
 *
 * Control objects carry recognizable names because recovery discovers them by
 * name before any index exists.
 *
 * A name says what an object is **for**, not what it **is**: the head chain, an
 * ordinary checkpoint, a Keyring replica. Which kind an object is rides in its
 * authenticated header (spec: FM-11), because one head position admits two kinds
 * — the ordinary Journal record and the Index Snapshot that activates a new
 * Master Key epoch both compete for the same successor slot, so naming them
 * differently would leave two keys where the commit protocol needs one
 * (spec: CP-2, CP-3). {@link nameAdmitsKind} is the whole of that relation, and
 * parsing a name therefore yields no kind at all.
 *
 * A link in the head chain and an Index Snapshot are written once each, so their
 * names carry no replica position and they report replica index 0, count 1.
 *
 * Numbers are spelled in decimal without leading zeros, so one object has
 * exactly one name: a reader that accepted `head-007.cfrt` as generation 7 would
 * let two names claim the same object.
 */

import { MAX_FORMAT_INTEGER, U16_MAX } from '../internal/bytes.js';
import { fail } from '../errors.js';
import { Generation } from '../model/generation.js';
import { ReplicaPosition } from '../model/replicaPosition.js';
import { STORAGE_EXTENSION } from '../model/containerId.js';
import type { ControlObjectKind } from '../model/kinds.js';

/** The name prefix of a link in the control-head chain. */
const HEAD_PREFIX = 'head-';
/** The name prefix of an ordinary Index Snapshot. */
const INDEX_SNAPSHOT_PREFIX = 'idx-';
/** The name prefix of a Keyring replica. */
const KEYRING_PREFIX = 'key-';
/** The name prefix of a piece of an Index Snapshot. */
const PIECE_PREFIX = 'piece-';

/** What an object's name says it is stored for. */
export type ControlObjectRole =
  | 'head'
  | 'index-snapshot'
  | 'keyring-replica'
  | 'index-snapshot-piece';

/** The name a control object is stored under. */
export interface ControlObjectName {
  /** What this name says the object is stored for. */
  role: ControlObjectRole;
  /** The generation the name encodes. */
  generation: Generation;
  /** The replica position the name encodes. */
  replica: ReplicaPosition;
  /**
   * The digest of the key table the replica set carries, on a Keyring replica.
   *
   * Its contents are the Keyring's business; a name only needs it to be a
   * lowercase hex token, so that it cannot swallow the separators the rest of
   * the name is parsed on.
   */
  setDigest?: string;
  /**
   * The keyed digest of a piece's content, on a piece of an Index Snapshot:
   * 64 lowercase hex characters (spec: FM-12, FM-16).
   */
  pieceDigest?: string;
}

/** The name of one generation of the control-head chain. */
export function headName(generation: Generation): ControlObjectName {
  return { role: 'head', generation, replica: ReplicaPosition.SINGLE };
}

/**
 * The name the successor of the head at `generation` is created under.
 *
 * Both successor kinds derive the same name from the same head, which is what
 * makes the conditional create that decides a commit a race between them rather
 * than two uncontested writes (spec: CP-2, CP-3, FM-13).
 */
export function successorName(generation: Generation): ControlObjectName {
  return headName(generation.next());
}

/** The name of the ordinary Index Snapshot checkpointing one head. */
export function indexSnapshotName(generation: Generation): ControlObjectName {
  return { role: 'index-snapshot', generation, replica: ReplicaPosition.SINGLE };
}

/** The name of one replica of one generation of the Keyring. */
export function keyringReplicaName(
  generation: Generation,
  setDigest: string,
  replica: ReplicaPosition,
): ControlObjectName {
  return {
    role: 'keyring-replica',
    generation,
    replica,
    setDigest: requireSetDigest(setDigest),
  };
}

/**
 * The name of one piece of an Index Snapshot: the generation of the checkpoint
 * that first wrote it, and the keyed digest of its content (spec: FM-12, FM-16).
 */
export function indexSnapshotPieceName(
  generation: Generation,
  pieceDigest: string,
): ControlObjectName {
  return {
    role: 'index-snapshot-piece',
    generation,
    replica: ReplicaPosition.SINGLE,
    pieceDigest: requirePieceDigest(pieceDigest),
  };
}

/** Which kinds each name form may carry (spec: FM-12). */
const ADMITTED: Readonly<Record<ControlObjectRole, readonly ControlObjectKind[]>> = {
  head: ['journal', 'activation-snapshot'],
  'index-snapshot': ['index-snapshot'],
  'keyring-replica': ['keyring'],
  'index-snapshot-piece': ['index-snapshot-piece'],
};

/**
 * Whether an object of `kind` may be stored under `name` (spec: FM-12).
 *
 * Every pairing outside this table is refused before decryption.
 */
export function nameAdmitsKind(name: ControlObjectName, kind: ControlObjectKind): boolean {
  return ADMITTED[name.role].includes(kind);
}

/** Spells a name as the string the object is stored under. */
export function formatControlObjectName(name: ControlObjectName): string {
  switch (name.role) {
    case 'head':
      return `${HEAD_PREFIX}${name.generation}${STORAGE_EXTENSION}`;
    case 'index-snapshot':
      return `${INDEX_SNAPSHOT_PREFIX}${name.generation}${STORAGE_EXTENSION}`;
    case 'keyring-replica': {
      const digest = requireSetDigest(name.setDigest);
      const position = `r${name.replica.index}-of-${name.replica.count}`;
      return `${KEYRING_PREFIX}${name.generation}-${digest}-${position}${STORAGE_EXTENSION}`;
    }
    case 'index-snapshot-piece':
      return `${PIECE_PREFIX}${name.generation}-${requirePieceDigest(name.pieceDigest)}${STORAGE_EXTENSION}`;
  }
}

/**
 * Reads a name back into the values it encodes.
 *
 * A name shaped like a Keyring replica's whose `set_digest` field is not the
 * lowercase hex token FM-12 spells it as is reported as `invalid_set_digest`
 * rather than as a malformed name: a reader scanning Storage can then tell a
 * replica whose digest field is corrupt from an object that is no control
 * object at all, which are two different findings about the Library.
 */
export function parseControlObjectName(name: string): ControlObjectName {
  const malformed: () => never = () =>
    fail('malformed_object_name', `${JSON.stringify(name)} is not a control-object name`);

  if (!name.endsWith(STORAGE_EXTENSION)) {
    malformed();
  }
  const body = name.slice(0, -STORAGE_EXTENSION.length);

  if (body.startsWith(HEAD_PREFIX)) {
    return headName(parseGeneration(body.slice(HEAD_PREFIX.length), malformed));
  }
  if (body.startsWith(INDEX_SNAPSHOT_PREFIX)) {
    return indexSnapshotName(parseGeneration(body.slice(INDEX_SNAPSHOT_PREFIX.length), malformed));
  }
  if (body.startsWith(PIECE_PREFIX)) {
    // The digest is hex, so it holds no `-` and the two fields always land in
    // the same places; a digest refused here is a corrupt field of a piece's
    // name, and that refusal stands.
    const rest = body.slice(PIECE_PREFIX.length);
    const separator = rest.indexOf('-');
    if (separator < 0) {
      malformed();
    }
    return indexSnapshotPieceName(
      parseGeneration(rest.slice(0, separator), malformed),
      rest.slice(separator + 1),
    );
  }
  if (!body.startsWith(KEYRING_PREFIX)) {
    malformed();
  }

  // The digest is hex, so it holds none of the `-` this splits on and the five
  // fields always land in the same places.
  const fields = body.slice(KEYRING_PREFIX.length).split('-');
  if (fields.length !== 5) {
    malformed();
  }
  const [generation, setDigest, index, of, count] = fields;
  if (of !== 'of' || !index.startsWith('r')) {
    malformed();
  }
  // The shape is a Keyring replica's by now, so a digest refused here is a
  // corrupt field of a replica name and not a name of another form:
  // `keyringReplicaName` refuses it for the digest, and that refusal stands.
  return keyringReplicaName(
    parseGeneration(generation, malformed),
    setDigest,
    ReplicaPosition.of(parseCount(index.slice(1), malformed), parseCount(count, malformed)),
  );
}

/** Whether two names name the same object. */
export function controlObjectNamesEqual(left: ControlObjectName, right: ControlObjectName): boolean {
  return (
    left.role === right.role &&
    left.generation.equals(right.generation) &&
    left.replica.equals(right.replica) &&
    left.setDigest === right.setDigest &&
    left.pieceDigest === right.pieceDigest
  );
}

function requireSetDigest(setDigest: string | undefined): string {
  // Lowercase only, as every hex spelling in coffret is: two spellings of one
  // digest would be two names for one object. What is refused is the digest and
  // not a whole name, so the refusal names the digest — which is what lets a
  // caller tell a corrupt replica name from a name of no form this build knows.
  if (setDigest === undefined || setDigest === '' || !isLowercaseHex(setDigest)) {
    fail(
      'invalid_set_digest',
      `a Keyring replica name carries a lowercase hex digest, found ${JSON.stringify(setDigest)}`,
    );
  }
  return setDigest;
}

function requirePieceDigest(pieceDigest: string | undefined): string {
  // A BLAKE3-256 output, so exactly 64 lowercase hex characters: one piece has
  // one spelling of its digest, and so one name.
  if (pieceDigest === undefined || pieceDigest.length !== 64 || !isLowercaseHex(pieceDigest)) {
    fail(
      'invalid_piece_digest',
      `a piece's name carries 64 lowercase hex characters, found ${JSON.stringify(pieceDigest)}`,
    );
  }
  return pieceDigest;
}

function isLowercaseHex(text: string): boolean {
  return /^[0-9a-f]+$/.test(text);
}

/** Reads a decimal number that carries no leading zeros and no sign. */
function parseDigits(digits: string, malformed: () => never): bigint {
  if (!/^(0|[1-9][0-9]*)$/.test(digits)) {
    malformed();
  }
  return BigInt(digits);
}

/**
 * The generation a name spells, or the verdict FM-12 gives digits that spell
 * none.
 *
 * A number the format does not admit (spec: FM-19) is one of those ways: a
 * name spelling a generation this format cannot carry names no object, and
 * it is refused as a name with a leading zero is rather than as a generation
 * error passed through.
 */
function parseGeneration(digits: string, malformed: () => never): Generation {
  const value = parseDigits(digits, malformed);
  if (value > MAX_FORMAT_INTEGER) {
    malformed();
  }
  return Generation.of(value);
}

function parseCount(digits: string, malformed: () => never): number {
  const value = parseDigits(digits, malformed);
  if (value > BigInt(U16_MAX)) {
    malformed();
  }
  return Number(value);
}
