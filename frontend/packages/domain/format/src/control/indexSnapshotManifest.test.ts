import { describe, expect, it } from 'vitest';

import { errorCode } from '../errors.testing.js';
import { INDEX_SNAPSHOT } from '../internal/fieldNumbers.js';
import {
  INDEX_SNAPSHOT_LOWEST_READ_SCHEMA,
  INDEX_SNAPSHOT_MANIFEST_SCHEMA,
  decodeCheckpoint,
  encodeIndexSnapshotManifest,
  manifestKind,
  type IndexSnapshotManifest,
} from './indexSnapshotManifest.js';
import type { ControlPayload } from './payload.js';
import {
  EPOCH,
  GENERATION,
  activating,
  arrayField,
  bodyMap,
  canonicalManifest,
  manifest,
  mapAt,
  spelledByName,
  withBodyMap,
} from './payloadSchemas.testing.js';

/** A manifest payload with one field changed by hand. */
function tampered(
  change: (map: Map<unknown, unknown>) => void,
  source: IndexSnapshotManifest = manifest(),
): ControlPayload {
  const payload = encodeIndexSnapshotManifest(source);
  const map = bodyMap(payload, INDEX_SNAPSHOT);
  change(map);
  return withBodyMap(payload.masterKeyEpoch, map, INDEX_SNAPSHOT);
}

function readOrdinary(payload: ControlPayload): IndexSnapshotManifest {
  return decodeCheckpoint(payload, 'index-snapshot');
}

describe('Index Snapshot manifest payload (spec: FM-16)', () => {
  // CK-1, CK-2, CK-3: the checkpoint with its live Keyring segments and the
  // pieces come back as they went in, in the order the encoder put them in.
  it('round-trips an ordinary manifest', () => {
    expect(readOrdinary(encodeIndexSnapshotManifest(manifest()))).toEqual(
      canonicalManifest(manifest()),
    );
  });

  // FM-16: a checkpoint carries the Library's name the records it checkpoints
  // left, and leaves the field out where they named nothing.
  it('carries the Library name', () => {
    const named = { ...manifest(), libraryName: 'books' };
    expect(readOrdinary(encodeIndexSnapshotManifest(named)).libraryName).toBe('books');
    expect([...bodyMap(encodeIndexSnapshotManifest(manifest()), INDEX_SNAPSHOT).keys()]).not.toContain(
      'library_name',
    );
  });

  // MR-2: an activation manifest carries, beyond the checkpoint, which head it
  // fenced and the slot it won.
  it('round-trips an activation manifest', () => {
    const decoded = decodeCheckpoint(
      encodeIndexSnapshotManifest(activating()),
      'activation-snapshot',
    );
    expect(decoded).toEqual(canonicalManifest(activating()));
  });

  // CP-2, CP-15: a name-keyed Storage persists no token, so an activation from
  // one carries a base head generation and no slot.
  it('round-trips an activation manifest without a minted slot', () => {
    const source = activating();
    delete source.activation?.activationSlot;
    const decoded = decodeCheckpoint(encodeIndexSnapshotManifest(source), 'activation-snapshot');
    expect(decoded.activation?.activationSlot).toBeUndefined();
    expect(decoded.activation?.baseHeadGeneration.value).toBe(GENERATION.value - 1n);
  });

  // The kind an object is framed as follows from the payload rather than from a
  // flag beside it.
  it('says which kind it has to be framed as', () => {
    expect(manifestKind(manifest())).toBe('index-snapshot');
    expect(manifestKind(activating())).toBe('activation-snapshot');
  });

  // CK-7: a Snapshot carries no device state, so nothing records which
  // checkpoint an Index adopted.
  it('carries no field naming what an Index adopted', () => {
    const map = bodyMap(encodeIndexSnapshotManifest(manifest()), INDEX_SNAPSHOT);
    for (const key of map.keys()) {
      expect(String(key)).not.toContain('adopted');
    }
  });

  // FM-16: a manifest carries the live Keyring segments in place of one tuple,
  // and names schema 6 in `schema` and `required_schema`.
  it('carries the live segments and names the schema they need', () => {
    const map = bodyMap(encodeIndexSnapshotManifest(manifest()), INDEX_SNAPSHOT);
    for (const absent of ['keyring_generation', 'keyring_replica_count', 'keyring_set_digest']) {
      expect([...map.keys()]).not.toContain(absent);
    }
    const segments = arrayField(map, 'keyring_segments');
    expect(segments.map((_, index) => Number(mapAt(segments, index).get('generation')))).toEqual([
      3, 5,
    ]);
    expect(BigInt(map.get('schema') as number)).toBe(INDEX_SNAPSHOT_MANIFEST_SCHEMA);
    expect(BigInt(map.get('required_schema') as number)).toBe(INDEX_SNAPSHOT_MANIFEST_SCHEMA);
  });
});

describe('Index Snapshot manifest payloads a reader refuses (spec: FM-16)', () => {
  // FM-16: a Snapshot of schema 4 or 5 is a whole-Library Snapshot — one object
  // carrying every Entry and one Keyring tuple — which is a form this package
  // no longer reads, under either Snapshot kind; and no schema below it reads
  // either.
  it('refuses a whole-Library Snapshot', () => {
    for (const schema of [0n, 2n, 4n, 5n, INDEX_SNAPSHOT_LOWEST_READ_SCHEMA - 1n]) {
      const whole = withBodyMap(
        EPOCH,
        new Map<unknown, unknown>([
          ['schema', schema],
          ['head_generation', GENERATION.value],
          ['journal_generation', GENERATION.value],
          ['keyring_generation', 3n],
          ['keyring_replica_count', 3n],
          ['keyring_set_digest', 'beef'],
          ['containers', []],
          ['entries', []],
        ]),
        INDEX_SNAPSHOT,
      );
      for (const kind of ['index-snapshot', 'activation-snapshot'] as const) {
        expect(errorCode(() => decodeCheckpoint(whole, kind)), `${schema} ${kind}`).toBe(
          'unsupported_index_snapshot_schema',
        );
      }
      expect(() => readOrdinary(whole)).toThrow(/no longer reads/);
    }
  });

  // FM-9, FM-16: one naming a newer schema needs a newer build; one naming a
  // lower one, or none, is malformed.
  it('refuses a required schema it does not implement', () => {
    const newer = tampered((map) => map.set('required_schema', INDEX_SNAPSHOT_MANIFEST_SCHEMA + 1n));
    expect(errorCode(() => readOrdinary(newer))).toBe('index_snapshot_needs_newer_build');
    for (const lower of [4n, 5n]) {
      const payload = tampered((map) => map.set('required_schema', lower));
      expect(errorCode(() => readOrdinary(payload)), `${lower}`).toBe('malformed_index_snapshot');
    }
    const bare = tampered((map) => map.delete('required_schema'));
    expect(errorCode(() => readOrdinary(bare))).toBe('malformed_index_snapshot');
  });

  it('refuses segments and pieces out of order', () => {
    for (const list of ['keyring_segments', 'pieces']) {
      const payload = tampered((map) => map.set(list, arrayField(map, list).reverse()));
      expect(errorCode(() => readOrdinary(payload)), list).toBe('control_payload_out_of_order');
    }
  });

  // A segment is a plain interface here, so an encoder that took one on trust
  // would write a manifest every reader refuses.
  it('refuses to write a Keyring segment no reader would take', () => {
    const source = manifest();
    source.checkpoint.keyringSegments[0] = {
      ...source.checkpoint.keyringSegments[0],
      setDigest: 'BEEF',
    };
    expect(errorCode(() => encodeIndexSnapshotManifest(source))).toBe('invalid_set_digest');
  });

  // MR-2: the activation fields are the activation kind's alone.
  it('refuses an ordinary manifest carrying activation fields', () => {
    for (const field of ['base_head_generation', 'activation_slot']) {
      const payload = tampered((map) =>
        map.set(field, field === 'activation_slot' ? 'minted-head-7' : 6n),
      );
      expect(errorCode(() => readOrdinary(payload)), field).toBe(
        'activation_field_on_ordinary_snapshot',
      );
    }
  });

  // The other direction: an activation has to say which head it fenced.
  it('refuses an activation without the head it fenced', () => {
    const payload = tampered((map) => map.delete('base_head_generation'), activating());
    expect(errorCode(() => decodeCheckpoint(payload, 'activation-snapshot'))).toBe(
      'activation_snapshot_field_missing',
    );
    const ordinary = encodeIndexSnapshotManifest(activating());
    expect(errorCode(() => decodeCheckpoint(
      encodeIndexSnapshotManifest({ ...manifest(), pieces: activating().pieces }),
      'activation-snapshot',
    ))).toBe('activation_snapshot_field_missing');
    expect(errorCode(() => readOrdinary(ordinary))).toBe('activation_field_on_ordinary_snapshot');
  });

  // FM-11: only two of the control-object kinds are Index Snapshots.
  it('refuses a kind that is no Index Snapshot', () => {
    const payload = encodeIndexSnapshotManifest(manifest());
    for (const kind of ['journal', 'keyring'] as const) {
      expect(errorCode(() => decodeCheckpoint(payload, kind)), kind).toBe(
        'not_an_index_snapshot_kind',
      );
    }
  });

  it('refuses a missing checkpoint field', () => {
    const payload = tampered((map) => map.delete('journal_generation'));
    expect(errorCode(() => readOrdinary(payload))).toBe('malformed_index_snapshot');
  });

  // Every field travels under its field number, so a map carrying its fields
  // only under their names is missing them, by the name of the first one asked
  // for (spec: FM-9).
  it('refuses a manifest keyed by field name', () => {
    const read = (): unknown =>
      readOrdinary(spelledByName(encodeIndexSnapshotManifest(manifest()), INDEX_SNAPSHOT));
    expect(errorCode(read)).toBe('malformed_index_snapshot');
    expect(read).toThrow(/schema/);
  });
});
