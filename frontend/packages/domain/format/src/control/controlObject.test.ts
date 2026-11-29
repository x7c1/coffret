import { readFileSync } from 'node:fs';

import { encode as encodeCborValue } from 'cborg';
import { describe, expect, it } from 'vitest';

import { errorCode } from '../errors.testing.js';
import { seal, TAG_LENGTH } from '../internal/aead.js';
import {
  asciiBytes,
  concatBytes,
  isAllZero,
  MAX_FORMAT_INTEGER,
} from '../internal/bytes.js';
import { decodeCborFirst } from '../internal/cbor.js';
import { paddedLength } from '../padme.js';
import { randomNonce } from '../internal/nonce.js';
import { Generation } from '../model/generation.js';
import { MasterKey } from '../model/masterKey.js';
import { MasterKeyEpoch } from '../model/masterKeyEpoch.js';
import { ReplicaPosition } from '../model/replicaPosition.js';
import { CONTROL_OBJECT_KINDS, type ControlObjectKind } from '../model/kinds.js';
import { PurposeKey, purposeKeyBytes, purposeOfControlObject } from '../purposeKey.js';
import {
  MAX_INDEX_SNAPSHOT_LENGTH,
  MAX_INDEX_SNAPSHOT_MANIFEST_LENGTH,
  MAX_INDEX_SNAPSHOT_PIECE_LENGTH,
  MAX_JOURNAL_RECORD_LENGTH,
  MAX_KEYRING_LENGTH,
  maxControlObjectLength,
  maxControlObjectLengthAt,
  requireControlObjectLength,
} from './ceiling.js';
import { decodeControlObject } from './decode.js';
import { encodeControlObject } from './encode.js';
import { encodeIndexSnapshotManifest, type PieceReference } from './indexSnapshotManifest.js';
import {
  CONTROL_HEADER_LENGTH,
  encodeControlHeader,
  parseControlHeader,
} from './header.js';
import {
  formatControlObjectName,
  headName,
  indexSnapshotName,
  indexSnapshotPieceName,
  keyringReplicaName,
  nameAdmitsKind,
  type ControlObjectName,
} from './objectName.js';
import {
  decodeControlPayload,
  emptyPayloadBody,
  encodeControlPayload,
  type ControlPayload,
} from './payload.js';
import { MASTER_KEY_EPOCH_FIELD } from '../internal/fieldNumbers.js';

const MASTER_KEY = MasterKey.fromBytes(new Uint8Array(32).fill(0x7c));
const SET_DIGEST = '9f0c';
const GENERATION = Generation.of(6n);

function key(kind: ControlObjectKind): PurposeKey {
  return PurposeKey.derive(MASTER_KEY, purposeOfControlObject(kind));
}

/**
 * The name a control object of `kind` is stored under in these tests.
 *
 * One generation throughout, so a test that swaps two names is swapping the
 * name form and nothing else. Both head-chain kinds land on the same name,
 * which is the point of FM-12's admission table.
 */
function name(kind: ControlObjectKind): ControlObjectName {
  switch (kind) {
    case 'journal':
    case 'activation-snapshot':
      return headName(GENERATION);
    case 'index-snapshot':
      return indexSnapshotName(GENERATION);
    case 'keyring':
      return keyringReplicaName(GENERATION, SET_DIGEST, ReplicaPosition.of(1, 3));
    case 'index-snapshot-piece':
      return indexSnapshotPieceName(GENERATION, PIECE_DIGEST);
  }
}

/** A piece digest: 64 lowercase hex characters (spec: FM-12). */
const PIECE_DIGEST = 'c0ffee00'.repeat(8);

/** Every name form FM-12 defines, all at the generation above. */
function allNameForms(): ControlObjectName[] {
  return [name('journal'), name('index-snapshot'), name('keyring'), name('index-snapshot-piece')];
}

/** A payload body standing in for the fields a kind will carry later. */
function body(): Uint8Array {
  return encodeCborValue(new Map<string, unknown>([['placeholder', 1]]));
}

function payload(): ControlPayload {
  return { masterKeyEpoch: MasterKeyEpoch.of(2n), body: body() };
}

function encoded(kind: ControlObjectKind) {
  return encodeControlObject({ name: name(kind), kind, key: key(kind), payload: payload() });
}

/**
 * Where the CBOR map inside a payload plaintext ends.
 *
 * Read the way a decoder reads it, since CBOR is self-delimiting and nothing in
 * the plaintext records it: take one item and see how much of it that took.
 */
function mapLength(plaintext: Uint8Array): number {
  const [, padding] = decodeCborFirst(plaintext, 'malformed_control_payload');
  return plaintext.length - padding.length;
}

/**
 * A payload map as the framing encrypts it: padded to its Padmé bucket
 * (spec: FM-11).
 *
 * Spelled out here rather than taken from the encoder, so a test that hands
 * [`sealPayload`] a hand-built map is padding it the way the rule says and not
 * the way this package happens to.
 */
function padded(map: Uint8Array): Uint8Array {
  const plaintext = new Uint8Array(Number(paddedLength(BigInt(map.length))));
  plaintext.set(map, 0);
  return plaintext;
}

/**
 * A payload whose map does not land on a Padmé bucket boundary, so the padding
 * the framing adds is there to be examined.
 *
 * Which body that takes is not written down here: a field grows until the map
 * needs padding, so the helper still hands back a padded payload when the fields
 * around it change length.
 */
function unalignedPayload(): ControlPayload {
  for (let filler = 0; filler < 64; filler++) {
    const candidate: ControlPayload = {
      masterKeyEpoch: MasterKeyEpoch.of(2n),
      body: encodeCborValue(new Map<string, unknown>([['filler', 'f'.repeat(filler)]])),
    };
    const plaintext = encodeControlPayload(candidate);
    if (mapLength(plaintext) < plaintext.length) {
      return candidate;
    }
  }
  throw new Error('no payload body of this shape needed padding');
}

/**
 * Frames `plaintext` as the payload of a `kind` object called `name`, whatever
 * it holds.
 *
 * The encoder builds and pads its payload plaintext itself, so a test that needs
 * a payload the encoder would not write — one missing a field it always adds, or
 * one that was never padded — has to seal the bytes here instead.
 */
function sealPayload(
  objectName: ControlObjectName,
  kind: ControlObjectKind,
  plaintext: Uint8Array,
): Uint8Array {
  const nonce = randomNonce();
  const header = encodeControlHeader({
    kind,
    generation: objectName.generation,
    replica: objectName.replica,
    nonce,
  });
  const keyBytes = purposeKeyBytes(key(kind), purposeOfControlObject(kind));
  return concatBytes(header, seal(keyBytes, nonce, header, plaintext));
}

describe('control objects', () => {
  // FM-11: the header is magic "CFCTL", format version 0x01, the kind byte, a
  // reserved byte, the generation, the replica index and count, and the nonce,
  // at those exact offsets, with multi-byte integers big-endian.
  it('lays the header out as the field table says', () => {
    const object = encoded('keyring').bytes;
    expect(Array.from(object.subarray(0, 5))).toEqual(Array.from(asciiBytes('CFCTL')));
    expect(object[5]).toBe(0x01);
    expect(object[6]).toBe(0x02);
    expect(object[7]).toBe(0x00);
    expect(Array.from(object.subarray(8, 16))).toEqual([0, 0, 0, 0, 0, 0, 0, 6]);
    expect(Array.from(object.subarray(16, 18))).toEqual([0, 1]);
    expect(Array.from(object.subarray(18, 20))).toEqual([0, 3]);
    expect(object.length).toBeGreaterThan(CONTROL_HEADER_LENGTH);
  });

  // FM-11: the kind byte is 0x01 for a Journal record, 0x02 for a Keyring
  // replica, 0x03 for an ordinary Index Snapshot, and 0x04 for the Index
  // Snapshot that activates an epoch.
  it('writes the kind byte the rule assigns', () => {
    expect(encoded('journal').bytes[6]).toBe(0x01);
    expect(encoded('keyring').bytes[6]).toBe(0x02);
    expect(encoded('index-snapshot').bytes[6]).toBe(0x03);
    expect(encoded('activation-snapshot').bytes[6]).toBe(0x04);
  });

  // FM-12: every row of the admission table round-trips under the name form it
  // lists — including both head-chain kinds, which share one name.
  it('stores each kind under the name form its role takes', () => {
    expect(encoded('journal').objectName).toBe('head-6.cfrt');
    expect(encoded('activation-snapshot').objectName).toBe('head-6.cfrt');
    expect(encoded('index-snapshot').objectName).toBe('idx-6.cfrt');
    expect(encoded('keyring').objectName).toBe(`key-6-${SET_DIGEST}-r1-of-3.cfrt`);
  });

  // FM-12: a `head-` name says which position in the chain an object occupies
  // and nothing about which kind fills it, so the kind an object opens as is the
  // one its header carries.
  it('opens one head name as either chain kind', () => {
    for (const kind of ['journal', 'activation-snapshot'] as const) {
      const object = encoded(kind);
      expect(object.objectName).toBe('head-6.cfrt');
      expect(decodeControlObject(object.bytes, 'head-6.cfrt', key(kind)).kind).toBe(kind);
    }
  });

  // FM-11, FM-13: every kind round-trips through the framing, payload and epoch
  // intact.
  it('round-trips every kind', () => {
    for (const kind of CONTROL_OBJECT_KINDS) {
      const object = encoded(kind);
      const decoded = decodeControlObject(object.bytes, object.objectName, key(kind));
      expect(decoded.kind).toBe(kind);
      expect(decoded.generation.equals(GENERATION)).toBe(true);
      expect(decoded.payload.masterKeyEpoch.equals(MasterKeyEpoch.of(2n))).toBe(true);
      expect(Array.from(decoded.payload.body)).toEqual(Array.from(body()));
    }
  });

  // FM-12: Journal records and Index Snapshots use replica index 0, count 1, and
  // a Keyring replica carries the position its name spells.
  it('carries the replica position of its kind', () => {
    for (const kind of ['journal', 'activation-snapshot', 'index-snapshot'] as const) {
      const object = encoded(kind);
      const decoded = decodeControlObject(object.bytes, object.objectName, key(kind));
      expect(decoded.replica.index).toBe(0);
      expect(decoded.replica.count).toBe(1);
    }
    const keyring = encoded('keyring');
    const decoded = decodeControlObject(keyring.bytes, keyring.objectName, key('keyring'));
    expect(decoded.replica.index).toBe(1);
    expect(decoded.replica.count).toBe(3);
  });

  // FM-11: the associated data is the full 44-byte header, so editing any field
  // of it fails — by authentication where the field is not read back, and by the
  // name check where it is.
  it('refuses an object whose header was edited', () => {
    const object = encoded('keyring');
    const refusals = [
      'authentication_failed',
      'object_name_mismatch',
      'control_object_kind_not_admitted',
      'unknown_control_magic',
      'unsupported_control_version',
      'unknown_control_object_kind',
      'reserved_not_zero',
      'invalid_replica_position',
      'wrong_purpose_key',
    ];
    for (let index = 0; index < CONTROL_HEADER_LENGTH; index++) {
      const tampered = Uint8Array.from(object.bytes);
      tampered[index] ^= 0x01;
      expect(refusals, `byte ${index} of the header was not covered`).toContain(
        errorCode(() => decodeControlObject(tampered, object.objectName, key('keyring'))),
      );
    }
    // The nonce is not read back anywhere, so it is authentication alone that
    // catches an edit to it.
    for (let index = 20; index < CONTROL_HEADER_LENGTH; index++) {
      const tampered = Uint8Array.from(object.bytes);
      tampered[index] ^= 0x01;
      expect(
        errorCode(() => decodeControlObject(tampered, object.objectName, key('keyring'))),
        `nonce byte ${index}`,
      ).toBe('authentication_failed');
    }
  });

  // FM-1: a payload that fails authentication is rejected whole.
  it('refuses an object whose payload was edited', () => {
    const object = encoded('journal');
    for (let index = CONTROL_HEADER_LENGTH; index < object.bytes.length; index++) {
      const tampered = Uint8Array.from(object.bytes);
      tampered[index] ^= 0x01;
      expect(
        errorCode(() => decodeControlObject(tampered, object.objectName, key('journal'))),
        `byte ${index}`,
      ).toBe('authentication_failed');
    }
  });

  // FM-12: an object whose name-encoded generation or replica position
  // disagrees with its header is rejected.
  it('refuses a name that disagrees with the header', () => {
    const object = encoded('keyring');
    const disagreements = [
      formatControlObjectName(keyringReplicaName(Generation.of(7n), SET_DIGEST, ReplicaPosition.of(1, 3))),
      formatControlObjectName(keyringReplicaName(GENERATION, SET_DIGEST, ReplicaPosition.of(2, 3))),
    ];
    for (const objectName of disagreements) {
      expect(
        errorCode(() => decodeControlObject(object.bytes, objectName, key('keyring'))),
        objectName,
      ).toBe('object_name_mismatch');
    }
  });

  // FM-12: the admission table decides which kind each name form may carry, and
  // every pairing outside it is refused. Each of the twelve pairings of a name
  // form with a kind is visited: the four the table lists open, the other eight
  // are refused before the payload is touched.
  it('refuses every pairing outside the admission table', () => {
    for (const kind of CONTROL_OBJECT_KINDS) {
      const object = encoded(kind);
      for (const objectName of allNameForms()) {
        const presented = formatControlObjectName(objectName);
        const where = `${presented} and ${kind}`;
        if (nameAdmitsKind(objectName, kind)) {
          expect(decodeControlObject(object.bytes, presented, key(kind)).kind, where).toBe(kind);
          continue;
        }
        expect(
          errorCode(() => decodeControlObject(object.bytes, presented, key(kind))),
          where,
        ).toBe('control_object_kind_not_admitted');
      }
    }
  });

  // FM-12: the encoder is held to the same table as the decoder, so nothing is
  // ever written under a name that would refuse it on the way back in.
  it('refuses to encode a kind under a name that does not admit it', () => {
    expect(
      errorCode(() =>
        encodeControlObject({
          name: indexSnapshotName(GENERATION),
          kind: 'journal',
          key: key('journal'),
          payload: payload(),
        }),
      ),
    ).toBe('control_object_kind_not_admitted');
  });

  // FM-11, FM-12: the two head-chain kinds share a name, so nothing about the
  // name separates them — the kind byte is authenticated and each kind has its
  // own purpose key (spec: KD-4), and a Journal record passed off as an epoch
  // activation fails on both counts without its name changing at all.
  it('refuses a Journal record refiled as an activation', () => {
    const object = encoded('journal');
    const refiled = Uint8Array.from(object.bytes);
    refiled[6] = 0x04;
    expect(
      errorCode(() => decodeControlObject(refiled, 'head-6.cfrt', key('activation-snapshot'))),
    ).toBe('authentication_failed');
  });

  // FM-11: the payload is encrypted with the purpose key of the header's kind,
  // so another kind's key opens nothing.
  it('opens only under the purpose key of its kind', () => {
    const object = encoded('journal');
    expect(
      errorCode(() => decodeControlObject(object.bytes, object.objectName, key('keyring'))),
    ).toBe('wrong_purpose_key');
    expect(
      errorCode(() =>
        encodeControlObject({
          name: name('journal'),
          kind: 'journal',
          key: key('keyring'),
          payload: payload(),
        }),
      ),
    ).toBe('wrong_purpose_key');
  });

  // FM-13: every control-object payload carries `master_key_epoch`, and one that
  // does not is rejected.
  it('refuses a payload that does not name the Master Key epoch', () => {
    const objectName = headName(GENERATION);
    const object = sealPayload(
      objectName,
      'journal',
      padded(encodeCborValue(new Map([['records', 2]]))),
    );
    expect(
      errorCode(() =>
        decodeControlObject(object, formatControlObjectName(objectName), key('journal')),
      ),
    ).toBe('missing_master_key_epoch');
  });

  // FM-13: epoch numbering starts at 1, so a payload claiming epoch 0 names no
  // Master Key.
  it('refuses an epoch below one', () => {
    const objectName = headName(GENERATION);
    const object = sealPayload(
      objectName,
      'journal',
      padded(encodeCborValue(new Map<number, unknown>([[MASTER_KEY_EPOCH_FIELD, 0]]))),
    );
    expect(
      errorCode(() =>
        decodeControlObject(object, formatControlObjectName(objectName), key('journal')),
      ),
    ).toBe('epoch_out_of_range');
  });

  it('refuses a payload that is not a CBOR map', () => {
    const objectName = headName(GENERATION);
    const object = sealPayload(objectName, 'journal', padded(encodeCborValue('not a map')));
    expect(
      errorCode(() =>
        decodeControlObject(object, formatControlObjectName(objectName), key('journal')),
      ),
    ).toBe('control_payload_not_a_map');
  });

  // The framing owns `master_key_epoch`; a body that also carries one would
  // leave two answers to which epoch wrote the object.
  it('refuses a body that claims the epoch field', () => {
    expect(
      errorCode(() =>
        encodeControlObject({
          name: name('journal'),
          kind: 'journal',
          key: key('journal'),
          payload: {
            masterKeyEpoch: MasterKeyEpoch.FIRST,
            body: encodeCborValue(new Map<number, unknown>([[MASTER_KEY_EPOCH_FIELD, 9]])),
          },
        }),
      ),
    ).toBe('malformed_control_payload');
  });

  it('round-trips a payload with no fields of its own', () => {
    const objectName = headName(Generation.FIRST);
    const object = encodeControlObject({
      name: objectName,
      kind: 'journal',
      key: key('journal'),
      payload: { masterKeyEpoch: MasterKeyEpoch.FIRST, body: emptyPayloadBody() },
    });
    const decoded = decodeControlObject(object.bytes, object.objectName, key('journal'));
    expect(Array.from(decoded.payload.body)).toEqual(Array.from(emptyPayloadBody()));
    expect(decoded.payload.masterKeyEpoch.equals(MasterKeyEpoch.FIRST)).toBe(true);
  });

  // FM-11: whatever the kind, what is encrypted is the payload map padded to
  // its Padmé bucket, so an object's stored length gives a provider a bucket
  // rather than a count of the Entries or Containers its payload lists.
  it('pads the payload of every kind to a Padmé bucket', () => {
    const unaligned = unalignedPayload();
    const map = mapLength(encodeControlPayload(unaligned));
    for (const kind of CONTROL_OBJECT_KINDS) {
      const object = encodeControlObject({
        name: name(kind),
        kind,
        key: key(kind),
        payload: unaligned,
      });
      // The object is the header and one AEAD message, so what is left when
      // those are taken away is the plaintext that was encrypted.
      const plaintext = object.bytes.length - CONTROL_HEADER_LENGTH - TAG_LENGTH;
      expect(BigInt(plaintext), kind).toBe(paddedLength(BigInt(map)));
      expect(plaintext, kind).toBeGreaterThan(map);
    }
  });

  // FM-4, FM-11: the bucket is whatever Padmé gives the map — a map already on
  // a boundary grows by nothing, and every other one grows to the next one with
  // zeros.
  it('pads a payload of any size to its bucket', () => {
    let grewAcrossABoundary = false;
    for (let fields = 0; fields < 24; fields++) {
      const body = encodeCborValue(
        new Map<string, unknown>(
          Array.from({ length: fields }, (_, index) => [
            `field_${String(index).padStart(3, '0')}`,
            index,
          ]),
        ),
      );
      const plaintext = encodeControlPayload({ masterKeyEpoch: MasterKeyEpoch.FIRST, body });
      const map = mapLength(plaintext);

      expect(BigInt(plaintext.length), `a payload map of ${map} bytes`).toBe(
        paddedLength(BigInt(map)),
      );
      expect(isAllZero(plaintext.subarray(map)), `a payload map of ${map} bytes`).toBe(true);
      grewAcrossABoundary ||= plaintext.length > map;

      // Padding is not something the reader has to be told about: the payload
      // that comes back is the one that went in.
      expect(decodeControlPayload(plaintext).masterKeyEpoch.equals(MasterKeyEpoch.FIRST)).toBe(
        true,
      );
    }
    expect(grewAcrossABoundary, 'no payload size in this test actually needed padding').toBe(true);
  });

  // FM-11: the padding is not a place to ride bytes past a reader, so every
  // byte of it is checked.
  it('refuses a non-zero byte anywhere in the payload padding', () => {
    const objectName = headName(GENERATION);
    const plaintext = encodeControlPayload(unalignedPayload());
    const map = mapLength(plaintext);
    expect(map, 'this payload carries no padding').toBeLessThan(plaintext.length);

    for (let index = map; index < plaintext.length; index++) {
      const tampered = Uint8Array.from(plaintext);
      tampered[index] = 0x01;
      const object = sealPayload(objectName, 'journal', tampered);
      expect(
        errorCode(() =>
          decodeControlObject(object, formatControlObjectName(objectName), key('journal')),
        ),
        `byte ${index} of the padding`,
      ).toBe('non_zero_control_padding');
    }
  });

  // FM-11: an object whose payload was never padded hands its exact CBOR length
  // to the provider, which is what the padding exists to blur, so it is refused
  // rather than quietly read.
  it('refuses a payload that was never padded', () => {
    const objectName = headName(GENERATION);
    const plaintext = encodeControlPayload(unalignedPayload());
    const object = sealPayload(objectName, 'journal', plaintext.subarray(0, mapLength(plaintext)));
    expect(
      errorCode(() =>
        decodeControlObject(object, formatControlObjectName(objectName), key('journal')),
      ),
    ).toBe('control_padding_length_mismatch');
  });

  // FM-11: an object that is not a control object v1 is rejected on its
  // plaintext bytes, before a key is used at all.
  it('rejects an object that is not a control object v1', () => {
    const object = encoded('journal');
    const objectName = object.objectName;

    expect(
      errorCode(() =>
        decodeControlObject(object.bytes.subarray(0, 20), objectName, key('journal')),
      ),
    ).toBe('control_header_too_short');

    const wrongMagic = Uint8Array.from(object.bytes);
    wrongMagic[0] = 0x00;
    expect(errorCode(() => decodeControlObject(wrongMagic, objectName, key('journal')))).toBe(
      'unknown_control_magic',
    );

    const wrongVersion = Uint8Array.from(object.bytes);
    wrongVersion[5] = 0x02;
    expect(errorCode(() => decodeControlObject(wrongVersion, objectName, key('journal')))).toBe(
      'unsupported_control_version',
    );

    const unknownKind = Uint8Array.from(object.bytes);
    unknownKind[6] = 0x06;
    expect(errorCode(() => decodeControlObject(unknownKind, objectName, key('journal')))).toBe(
      'unknown_control_object_kind',
    );

    const reserved = Uint8Array.from(object.bytes);
    reserved[7] = 0x01;
    expect(errorCode(() => decodeControlObject(reserved, objectName, key('journal')))).toBe(
      'reserved_not_zero',
    );

    const headerOnly = object.bytes.subarray(0, CONTROL_HEADER_LENGTH);
    expect(errorCode(() => decodeControlObject(headerOnly, objectName, key('journal')))).toBe(
      'missing_control_payload',
    );
  });

  // FM-19: the eight generation bytes can spell any `u64`, and the format admits
  // only the numbers below 2^63 — so a header whose generation byte string
  // starts at 0x80 places its object in no control history, while the number one
  // below the bound is an ordinary generation.
  it('refuses a header generation past the integer range the format admits', () => {
    const object = encoded('journal');

    const past = Uint8Array.from(object.bytes);
    past.set([0x80, 0, 0, 0, 0, 0, 0, 0], 8);
    expect(errorCode(() => parseControlHeader(past))).toBe('generation_out_of_range');

    const atTheBound = Uint8Array.from(object.bytes);
    atTheBound.set([0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff], 8);
    expect(parseControlHeader(atTheBound).generation.value).toBe(MAX_FORMAT_INTEGER);
  });

  // FM-11: the nonce is drawn fresh for every object, so two writes of the same
  // payload never repeat one under the same key.
  it('gives every object its own nonce', () => {
    const first = encoded('journal').bytes.subarray(20, CONTROL_HEADER_LENGTH);
    const second = encoded('journal').bytes.subarray(20, CONTROL_HEADER_LENGTH);
    expect(Array.from(first)).not.toEqual(Array.from(second));
  });

  // The nonce may be supplied, so a fixture written by another implementation
  // can be reproduced byte for byte.
  it('encodes under a caller-supplied nonce', () => {
    const nonce = new Uint8Array(24).fill(0x5a);
    const request = {
      name: name('journal'),
      kind: 'journal' as const,
      key: key('journal'),
      payload: payload(),
      nonce,
    };
    const first = encodeControlObject(request).bytes;
    const second = encodeControlObject(request).bytes;
    expect(Array.from(first)).toEqual(Array.from(second));
    expect(Array.from(first.subarray(20, CONTROL_HEADER_LENGTH))).toEqual(Array.from(nonce));
  });
});

/**
 * A Keyring object of exactly `length` bytes: a header that parses, and zeros
 * where its AEAD message would be.
 *
 * The Keyring's is the lowest of the three ceilings, which is what makes it the
 * one an end-to-end case can reach at all: an object at the Snapshot's would
 * cost half a gigabyte of a test run to build, and the ceiling it stands for is
 * no truer for having been demonstrated on the largest of the three. The cases
 * that need every kind hold the check itself to them instead, which is the same
 * check both ends call and costs nothing.
 */
function keyringObjectOf(length: number): Uint8Array {
  const object = new Uint8Array(length);
  object.set(
    encodeControlHeader({
      kind: 'keyring',
      generation: GENERATION,
      replica: ReplicaPosition.of(1, 3),
      nonce: randomNonce(),
    }),
    0,
  );
  return object;
}

/** Where the other implementation of FM-11 states the same three ceilings. */
const RUST_CEILINGS = new URL(
  '../../../../../../backend/crates/domain/coffret-format/src/control/ceiling.rs',
  import.meta.url,
);

/** The number a `const NAME: u64 = 256 * 1024 * 1024;` line in Rust states. */
function rustConstant(source: string, name: string): number {
  const stated = new RegExp(`const ${name}: u64 = ([^;]+);`).exec(source);
  if (stated === null) {
    throw new Error(`${name} is no longer a constant of ${RUST_CEILINGS.pathname}`);
  }
  return stated[1].split('*').reduce((product, factor) => {
    const value = Number(factor.trim());
    if (!Number.isInteger(value)) {
      throw new Error(`${name} is spelled \`${stated[1].trim()}\`, which this case cannot read`);
    }
    return product * value;
  }, 1);
}

describe('control-object ceilings', () => {
  // FM-11: a length past a kind's ceiling is refused, and the refusal says what
  // the kind may be. No object is needed for any of it: the whole point is that
  // a claimed length is answered before anything is read or written for it.
  //
  // The ceiling itself is a length its kind may be — the refusal is for *past*
  // it — and this is where both ends are held to that, since it is the one
  // check the encoder and the decoder share.
  it('refuses a length past the ceiling of its kind and takes the ceiling itself', () => {
    for (const kind of CONTROL_OBJECT_KINDS) {
      const ceiling = maxControlObjectLength(kind);
      expect(requireControlObjectLength(kind, ceiling), kind).toBe(ceiling);
      expect(errorCode(() => requireControlObjectLength(kind, ceiling + 1)), kind).toBe(
        'control_object_too_long',
      );
    }
  });

  // FM-11, FM-12: a reader that has only the name holds its read against the
  // largest ceiling that name admits — the kind rides in the header, which is
  // inside the answer it is deciding whether to take. Anything smaller would
  // refuse a legitimate object of the other admitted kind.
  it('bounds a name by the largest kind it admits', () => {
    for (const kind of CONTROL_OBJECT_KINDS) {
      expect(maxControlObjectLengthAt(name(kind)), kind).toBeGreaterThanOrEqual(
        maxControlObjectLength(kind),
      );
    }
    // A head admits a Journal record and an activation Snapshot; the Snapshot is
    // the larger of the two.
    expect(maxControlObjectLengthAt(headName(GENERATION))).toBe(MAX_INDEX_SNAPSHOT_LENGTH);
    expect(maxControlObjectLengthAt(indexSnapshotName(GENERATION))).toBe(MAX_INDEX_SNAPSHOT_LENGTH);
    expect(
      maxControlObjectLengthAt(keyringReplicaName(GENERATION, SET_DIGEST, ReplicaPosition.of(1, 3))),
    ).toBe(MAX_KEYRING_LENGTH);
  });

  // FM-15, FM-16, FM-17: the three ceilings order the way the payloads do. A
  // Keyring grows with the Container count, a record with one batch's Entries,
  // and a Snapshot with every Entry the Library holds.
  it('orders the ceilings the way the payloads grow', () => {
    expect(MAX_KEYRING_LENGTH).toBeLessThan(MAX_JOURNAL_RECORD_LENGTH);
    expect(MAX_JOURNAL_RECORD_LENGTH).toBeLessThan(MAX_INDEX_SNAPSHOT_LENGTH);
    // An activation Snapshot is a Snapshot with two fields more (spec: FM-16).
    expect(maxControlObjectLength('activation-snapshot')).toBe(
      maxControlObjectLength('index-snapshot'),
    );
  });

  // The ceilings bound the absurd, not the ordinary: every object this package
  // writes is orders of magnitude inside the one for its kind. A ceiling a real
  // object came anywhere near would be a ceiling about to refuse one.
  it('admits the objects this package writes', () => {
    for (const kind of CONTROL_OBJECT_KINDS) {
      const object = encoded(kind);
      expect(object.bytes.length * 1000, kind).toBeLessThan(maxControlObjectLength(kind));
    }
  });

  // FM-11: the writer holds itself to the same ceilings, so an object this
  // package produces is one a conforming reader takes. The payload below reaches
  // the Keyring's ceiling through one absurd field rather than through the six
  // hundred thousand Containers it would otherwise take; what the payload is
  // made of is not what the ceiling is about.
  //
  // Building the 64 MiB payload is what makes this the heaviest file in the
  // package, at some 300 MB of peak memory against the 110 MB the rest need.
  // Nothing cheaper reaches this call site — tripping it means an object past
  // the lowest of the three ceilings — and no other case fails without it.
  it('refuses to lay out an object past the ceiling of its kind', () => {
    expect(
      errorCode(() =>
        encodeControlObject({
          name: name('keyring'),
          kind: 'keyring',
          key: key('keyring'),
          payload: {
            masterKeyEpoch: MasterKeyEpoch.of(2n),
            body: encodeCborValue(
              new Map<string, unknown>([['filler', new Uint8Array(MAX_KEYRING_LENGTH)]]),
            ),
          },
        }),
      ),
    ).toBe('control_object_too_long');
  });

  // FM-11, FM-16: a manifest is held to its own 16 MiB, below the ceiling its
  // kinds take while the whole form is read, so every manifest this package
  // writes is one a reader of manifests alone still takes. The pieces are named
  // by long paths so that some eighty thousand of them pass the ceiling.
  it('refuses to write a manifest past the ceiling of a manifest', () => {
    const directory = 'd'.repeat(200);
    const pieces: PieceReference[] = Array.from({ length: 80_000 }, (_, index) => ({
      firstPath: `${directory}/${String(index).padStart(8, '0')}`,
      generation: GENERATION,
      digest: 'a'.repeat(64),
      entryCount: 1n,
    }));
    expect(
      errorCode(() =>
        encodeIndexSnapshotManifest({
          checkpoint: {
            masterKeyEpoch: MasterKeyEpoch.of(2n),
            headGeneration: GENERATION,
            journalGeneration: GENERATION,
            keyringSegments: [
              { generation: Generation.of(3n), replicaCount: 3, setDigest: 'beef' },
            ],
          },
          pieces,
        }),
      ),
    ).toBe('control_object_too_long');
  });

  // FM-13, FM-16: a rotation writes every piece of the new epoch for the
  // activation Snapshot, so an activation lists no piece an earlier checkpoint
  // wrote, and an ordinary manifest lists one freely.
  it('refuses an activation manifest listing an earlier piece', () => {
    const manifest = {
      checkpoint: {
        masterKeyEpoch: MasterKeyEpoch.of(2n),
        headGeneration: GENERATION,
        journalGeneration: GENERATION,
        keyringSegments: [{ generation: Generation.of(3n), replicaCount: 3, setDigest: 'beef' }],
      },
      pieces: [
        {
          firstPath: 'albums/a.jpg',
          generation: Generation.of(GENERATION.value - 1n),
          digest: 'a'.repeat(64),
          entryCount: 1n,
        },
      ],
    };
    expect(() => encodeIndexSnapshotManifest(manifest)).not.toThrow();
    expect(
      errorCode(() =>
        encodeIndexSnapshotManifest({
          ...manifest,
          activation: { baseHeadGeneration: Generation.of(GENERATION.value - 1n) },
        }),
      ),
    ).toBe('activation_lists_earlier_piece');
  });

  // FM-11: and the reader refuses one it is handed. The refusal there is for
  // agreement rather than memory, for the reason decodeControlObject's
  // documentation gives.
  it('refuses an object past the ceiling of its kind', () => {
    const objectName = formatControlObjectName(
      keyringReplicaName(GENERATION, SET_DIGEST, ReplicaPosition.of(1, 3)),
    );
    const object = keyringObjectOf(MAX_KEYRING_LENGTH + 1);
    expect(errorCode(() => decodeControlObject(object, objectName, key('keyring')))).toBe(
      'control_object_too_long',
    );

    // One byte less is a length a Keyring may be, so the object gets as far as
    // its contents and is refused for those instead: the ceiling answers what is
    // past it and nothing else.
    expect(
      errorCode(() =>
        decodeControlObject(object.subarray(0, MAX_KEYRING_LENGTH), objectName, key('keyring')),
      ),
    ).toBe('authentication_failed');
  });

  // FM-11's three numbers are the format's, not this build's, and the other
  // implementation of them lives in this repository: one of them drifting on
  // either side would be two implementations disagreeing about what a valid
  // object is, which is the one thing a second implementation exists to catch.
  //
  // The interop exchange cannot catch this one and is not asked to: a fixture
  // set is byte forms of objects that actually cross, and no object that reaches
  // a ceiling can be put in one without spending the half gigabyte these cases
  // must not spend. So the agreement is pinned by reading the constants
  // themselves, which needs no Rust build and no fixtures.
  it('states the ceilings the other implementation states', () => {
    const source = readFileSync(RUST_CEILINGS, 'utf8');
    expect(rustConstant(source, 'MAX_INDEX_SNAPSHOT_MANIFEST_LEN')).toBe(
      MAX_INDEX_SNAPSHOT_MANIFEST_LENGTH,
    );
    expect(rustConstant(source, 'MAX_INDEX_SNAPSHOT_PIECE_LEN')).toBe(
      MAX_INDEX_SNAPSHOT_PIECE_LENGTH,
    );
    expect(rustConstant(source, 'MAX_JOURNAL_RECORD_LEN')).toBe(MAX_JOURNAL_RECORD_LENGTH);
    expect(rustConstant(source, 'MAX_INDEX_SNAPSHOT_LEN')).toBe(MAX_INDEX_SNAPSHOT_LENGTH);
    expect(rustConstant(source, 'MAX_KEYRING_LEN')).toBe(MAX_KEYRING_LENGTH);
  });
});
