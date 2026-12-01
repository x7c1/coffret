import { describe, expect, it } from 'vitest';

import { errorCode } from '../errors.testing.js';
import { MAX_FORMAT_INTEGER } from '../internal/bytes.js';
import { INDEX_SNAPSHOT_PIECE } from '../internal/fieldNumbers.js';
import { SNAPSHOT_PIECE_SCHEMA, decodeSnapshotPiece, encodeSnapshotPiece, type SnapshotPiece } from './snapshotPiece.js';
import type { ControlPayload } from './payload.js';
import {
  BORN,
  CAPTURED_PATH,
  EPOCH,
  arrayField,
  bodyMap,
  canonical,
  located,
  mapAt,
  piece,
  spelledByName,
  summary,
  withBodyMap,
} from './payloadSchemas.testing.js';

/** A piece payload with one field changed by hand. */
function tampered(change: (map: Map<unknown, unknown>) => void): ControlPayload {
  const payload = encodeSnapshotPiece(piece(), EPOCH);
  const map = bodyMap(payload, INDEX_SNAPSHOT_PIECE);
  change(map);
  return withBodyMap(payload.masterKeyEpoch, map, INDEX_SNAPSHOT_PIECE);
}

function read(payload: ControlPayload): SnapshotPiece {
  return decodeSnapshotPiece(payload);
}

describe('Index Snapshot piece payload (spec: FM-16)', () => {
  // The Containers and the Entries come back as they went in, in the order the
  // encoder put them in.
  it('round-trips a piece', () => {
    expect(read(encodeSnapshotPiece(piece(), EPOCH))).toEqual(canonical(piece()));
  });

  // FM-9, FM-16: each Entry carries its entry number in its Container, which the
  // piece's path order would otherwise lose.
  it('carries each entry number', () => {
    const payload = encodeSnapshotPiece(piece(), EPOCH);
    const entries = arrayField(bodyMap(payload, INDEX_SNAPSHOT_PIECE), 'entries');
    expect(entries.map((entry) => Number((entry as Map<unknown, unknown>).get('entry')))).toEqual(
      canonical(piece()).entries.map((location) => location.entryNumber),
    );
    expect(read(payload).entries.map((location) => location.entryNumber)).toContain(1);
  });

  // One range has one encoding, whatever order the Index reported it in.
  it('encodes the same piece identically whatever order it was reported in', () => {
    const reordered = piece();
    reordered.containers.reverse();
    reordered.entries.reverse();
    expect(encodeSnapshotPiece(reordered, EPOCH).body).toEqual(
      encodeSnapshotPiece(piece(), EPOCH).body,
    );
  });

  // An Entry names its Container by index, so the 16-byte ID appears once per
  // Container rather than once per Entry.
  it('names an Entry’s Container by index', () => {
    const map = bodyMap(encodeSnapshotPiece(piece(), EPOCH), INDEX_SNAPSHOT_PIECE);
    const containers = canonical(piece()).containers;
    const expected = canonical(piece()).entries.map((location) =>
      containers.findIndex((container) => container.id.toHex() === location.containerId.toHex()),
    );
    const entries = arrayField(map, 'entries');
    expect(entries.map((_, index) => Number(mapAt(entries, index).get('container')))).toEqual(
      expected,
    );
    for (let index = 0; index < entries.length; index += 1) {
      expect(mapAt(entries, index).has('id')).toBe(false);
    }
  });

  // A piece's entry map is the catalog's spelling, plus the `container` index
  // that is the piece's own — and `btime` for the Entries that have one.
  // `albums/spring/a.jpg` sorts first (spec: EP-3), and it is the one with a
  // birth time and a captured path of its own.
  it('carries the catalog spelling, an optional birth time and a captured path', () => {
    const payload = encodeSnapshotPiece(piece(), EPOCH);
    const entries = arrayField(bodyMap(payload, INDEX_SNAPSHOT_PIECE), 'entries');
    expect([...mapAt(entries, 0).keys()].sort()).toEqual(
      [
        'path',
        'captured_path',
        'offset',
        'size',
        'mtime',
        'btime',
        'hash',
        'deposited_at',
        'container',
        'entry',
      ].sort(),
    );
    expect(mapAt(entries, 0).get('captured_path')).toBe(CAPTURED_PATH);
    for (let index = 1; index < entries.length; index += 1) {
      expect([...mapAt(entries, index).keys()]).not.toContain('btime');
      expect([...mapAt(entries, index).keys()]).not.toContain('captured_path');
    }

    const decoded = read(payload);
    expect(decoded.entries[0].entry.btimeSeconds).toBe(BORN);
    expect(decoded.entries[0].entry.capturedPath).toBe(CAPTURED_PATH);
    expect(decoded.entries[1].entry.btimeSeconds).toBeUndefined();
    expect(decoded.entries[1].entry.capturedPath).toBe(decoded.entries[1].entry.path);
  });

  // FM-16: each Entry carries the deposit time of its content, its own and no
  // other Entry's.
  it('carries each Entry\'s deposit time', () => {
    const times = (entries: { depositedAtSeconds: bigint }[]) =>
      entries.map((location) => location.depositedAtSeconds);
    const decoded = read(encodeSnapshotPiece(piece(), EPOCH));
    expect(times(decoded.entries)).toEqual(times(canonical(piece()).entries));
    expect(new Set(times(decoded.entries)).size).toBe(decoded.entries.length);
  });

  // EP-3: the order is over the canonical UTF-8 bytes, which is not the order
  // JavaScript's `<` gives two strings — a character above U+FFFF sorts below
  // U+E000 there and above it in UTF-8.
  it('orders Entries by their UTF-8 bytes rather than by UTF-16 code units', () => {
    const paths = ['albums/\u{1f4f7}.jpg', 'albums/.jpg'];
    const source: SnapshotPiece = {
      containers: [summary(0x21, 'one-file')],
      entries: paths.map((path, index) => located(0x21, index, path, 0n, 10n)),
    };
    const utf8 = new TextEncoder();
    const expected = [...paths].sort((left, right) => {
      const one = utf8.encode(left);
      const other = utf8.encode(right);
      for (let index = 0; index < Math.min(one.length, other.length); index += 1) {
        if (one[index] !== other[index]) {
          return one[index] - other[index];
        }
      }
      return one.length - other.length;
    });
    expect(read(encodeSnapshotPiece(source, EPOCH)).entries.map((location) => location.entry.path)).toEqual(
      expected,
    );
  });

  // FM-9: the maps are forward-open at every level.
  it('ignores fields it does not know', () => {
    const payload = tampered((map) => {
      map.set(23, 'whatever');
      for (const name of ['containers', 'entries']) {
        for (const item of arrayField(map, name)) {
          (item as Map<unknown, unknown>).set(24, 1n);
        }
      }
      map.set('schema', SNAPSHOT_PIECE_SCHEMA + 1n);
    });
    expect(read(payload)).toEqual(canonical(piece()));
  });
});

describe('Index Snapshot piece payloads a reader refuses (spec: FM-16)', () => {
  it('refuses Containers out of ID order', () => {
    const payload = tampered((map) =>
      map.set('containers', arrayField(map, 'containers').reverse()),
    );
    expect(errorCode(() => read(payload))).toBe('control_payload_out_of_order');
  });

  it('refuses Entries out of Entry Path order', () => {
    const payload = tampered((map) => map.set('entries', arrayField(map, 'entries').reverse()));
    expect(errorCode(() => read(payload))).toBe('control_payload_out_of_order');
  });

  // EP-5: one Entry Path holds at most one current Entry.
  it('refuses one Entry Path listed twice', () => {
    const payload = tampered((map) => {
      const entries = arrayField(map, 'entries');
      entries[1] = entries[0];
      map.set('entries', entries);
    });
    expect(errorCode(() => read(payload))).toBe('control_payload_out_of_order');
  });

  // FM-9, FM-16, FM-19: a row whose `offset` and `size` end past the last
  // plaintext stream position the format admits places nothing.
  it('refuses an entry whose extent lies past the end of the address space', () => {
    const payload = tampered((map) => {
      mapAt(arrayField(map, 'entries'), 0).set('offset', MAX_FORMAT_INTEGER);
    });
    expect(errorCode(() => read(payload))).toBe('stream_too_long');
  });

  // An index past the end of `containers` names no Container at all.
  it('refuses an Entry naming a Container past the end', () => {
    const payload = tampered((map) => {
      mapAt(arrayField(map, 'entries'), 0).set('container', 9n);
    });
    expect(errorCode(() => read(payload))).toBe('dangling_container_index');
  });

  // The same, on the way out: an Entry held by a Container the piece does not
  // list has no index to write.
  it('refuses to write an Entry whose Container is not listed', () => {
    const source = piece();
    source.entries.push(located(0x77, 0, 'zzz/orphan.jpg', 0n, 10n));
    expect(errorCode(() => encodeSnapshotPiece(source, EPOCH))).toBe(
      'snapshot_entry_without_container',
    );
  });

  // `captured_path` is written only where it differs from `path`, so one state
  // has one encoding; a map carrying it equal to `path` is refused.
  it('refuses a captured path equal to the path', () => {
    const payload = tampered((map) => {
      const entries = arrayField(map, 'entries');
      mapAt(entries, 0).set('captured_path', mapAt(entries, 0).get('path'));
    });
    expect(errorCode(() => read(payload))).toBe('malformed_snapshot_piece');
  });

  // FM-16: every entry carries `deposited_at` and `entry`.
  it('refuses an entry without its deposit time or its entry number', () => {
    for (const field of ['deposited_at', 'entry']) {
      const payload = tampered((map) => {
        mapAt(arrayField(map, 'entries'), 1).delete(field);
      });
      expect(errorCode(() => read(payload)), field).toBe('malformed_snapshot_piece');
    }
  });

  // FM-9: a Container and an entry number name one Entry.
  it('refuses two entries naming one Entry', () => {
    const payload = tampered((map) => {
      const entries = arrayField(map, 'entries');
      const first = mapAt(entries, 0);
      const twin = entries
        .slice(1)
        .find((entry) => (entry as Map<unknown, unknown>).get('container') === first.get('container'));
      if (!(twin instanceof Map)) {
        throw new Error('the sample holds two Entries of one Pack');
      }
      twin.set('entry', first.get('entry'));
    });
    expect(errorCode(() => read(payload))).toBe('snapshot_names_one_entry_twice');
  });

  it('refuses a Container of an unknown kind', () => {
    const payload = tampered((map) => {
      mapAt(arrayField(map, 'containers'), 0).set('kind', 'archive');
    });
    expect(errorCode(() => read(payload))).toBe('malformed_snapshot_piece');
  });

  // Every field travels under its field number, and a text key is no field's
  // spelling, so a map carrying its fields only under their names is missing
  // them (spec: FM-9).
  it('refuses a piece keyed by field name', () => {
    const named = spelledByName(encodeSnapshotPiece(piece(), EPOCH), INDEX_SNAPSHOT_PIECE);
    expect(errorCode(() => read(named))).toBe('malformed_snapshot_piece');
  });
});
