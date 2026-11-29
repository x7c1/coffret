/**
 * The TypeScript half of the cross-implementation fixture exchange.
 *
 * coffret carries two independent implementations of the storage format: the
 * Rust crates under `backend/`, and this package. Each was written from the
 * published specification rather than from the other, so agreement between them
 * is evidence about the specification and not about a shared codebase.
 *
 * This suite is the middle step of `make interop`: the Rust `coffret-interop`
 * binary writes a fixture set, this suite opens every fixture in it and checks
 * it against the manifest, and then writes a set of its own for
 * `coffret-interop verify` to open in return.
 *
 * Without fixture directories the suite is skipped, so `pnpm -r test` stays
 * self-contained: the exchange needs a Rust build, which a package's own test
 * run has no business requiring.
 */

import { beforeAll, describe, expect, it } from 'vitest';

import {
  KeyEnvelope,
  PurposeKey,
  StoredMasterKey,
  decodeContainer,
  decodeCheckpoint,
  decodeControlObject,
  decodeIndexSnapshot,
  decodeJournalRecord,
  decodeKeyring,
  decodeRecoveryCode,
  decodeSegmentedJournalRecord,
  decodeSnapshotPiece,
  encodeContainer,
  encodeControlObject,
  encodeIndexSnapshot,
  encodeIndexSnapshotManifest,
  encodeJournalRecord,
  encodeKeyring,
  encodeSegmentedJournalRecord,
  encodeSnapshotPiece,
  formatControlObjectName,
  indexSnapshotPieceName,
  encodeRecoveryCode,
  generateContainerId,
  generateContainerKey,
  generateMasterKey,
  groupRecoveryCode,
  keyringSetDigest,
  parseControlObjectName,
  pieceObjectName,
  purposeOfControlObject,
  requirePieceRange,
  snapshotPieceDigest,
  unwrapContainerKey,
  wrapContainerKey,
  type ContainerId,
  type ContainerKey,
  type ControlPayload,
  type EntrySource,
  type IndexSnapshotManifest,
  type MasterKey,
  type SnapshotPiece,
} from './index.js';
import {
  BLOBS_DIR,
  FixtureReader,
  FixtureWriter,
  OBJECTS_DIR,
  REQUIRED_CONTAINERS,
  REQUIRED_CONTROL_OBJECTS,
  REQUIRED_KEY_ENVELOPES,
  REQUIRED_RECOVERY_CODES,
  REQUIRED_REFUSED_STORED_MASTER_KEYS,
  REQUIRED_STORED_MASTER_KEYS,
  decodeBodyFields,
  sortBodyFields,
  type BodyField,
  type BodyValue,
  type ContainerFixture,
  type ControlObjectFixture,
  type Manifest,
  type RecoveryCodeFixture,
  type RefusedStoredMasterKeyFixture,
  type StoredMasterKeyFixture,
} from './interop.testing.js';
import { errorCode } from './errors.testing.js';
import { concatBytes, writeU32BE } from './internal/bytes.js';
import {
  INDEX_SNAPSHOT,
  INDEX_SNAPSHOT_PIECE,
  JOURNAL_RECORD,
  KEYRING,
  type MapFields,
} from './internal/fieldNumbers.js';
import type { ControlObjectKind } from './model/kinds.js';

/** The fixture set to read, written by the other implementation. */
const INPUT = process.env.COFFRET_INTEROP_IN;

/** Where to write the set the other implementation reads back. */
const OUTPUT = process.env.COFFRET_INTEROP_OUT;

/**
 * The Passphrase the stored Master Key form this side writes is protected
 * under.
 *
 * Deliberately not ASCII: a Passphrase is the bytes a user typed, and the two
 * implementations have to agree that those bytes are its UTF-8 encoding.
 */
const PASSPHRASE = 'passe-partout ☕ 合言葉';

// Half a configuration is a misconfiguration, and a silently skipped exchange
// would look exactly like a passing one.
if ((INPUT === undefined) !== (OUTPUT === undefined)) {
  throw new Error(
    'the interop exchange needs both COFFRET_INTEROP_IN and COFFRET_INTEROP_OUT, or neither',
  );
}

describe.skipIf(INPUT === undefined || OUTPUT === undefined)('format interoperability', () => {
  let reader: FixtureReader;
  let manifest: Manifest;

  // Reading happens here rather than at collection time: a skipped suite still
  // has its body walked, and there are no fixtures to read then.
  beforeAll(() => {
    reader = new FixtureReader(required('COFFRET_INTEROP_IN', INPUT));
    manifest = reader.manifest;
  });

  it('carries every fixture kind the exchange requires', () => {
    expect(manifest.containers.map(named)).toEqual(expect.arrayContaining(REQUIRED_CONTAINERS));
    expect(manifest.controlObjects.map(named)).toEqual(
      expect.arrayContaining(REQUIRED_CONTROL_OBJECTS),
    );
    expect(manifest.keyEnvelopes.map(named)).toEqual(
      expect.arrayContaining(REQUIRED_KEY_ENVELOPES),
    );
    expect(manifest.storedMasterKeys.map(named)).toEqual(
      expect.arrayContaining(REQUIRED_STORED_MASTER_KEYS),
    );
    expect(manifest.refusedStoredMasterKeys.map(named)).toEqual(
      expect.arrayContaining(REQUIRED_REFUSED_STORED_MASTER_KEYS),
    );
    expect(manifest.recoveryCodes.map(named)).toEqual(
      expect.arrayContaining(REQUIRED_RECOVERY_CODES),
    );
  });

  it('opens every Container to the entries the manifest states', () => {
    for (const fixture of manifest.containers) {
      const where = `${manifest.producer}/${fixture.fixture}`;
      expect(fixture.objectName, where).toBe(fixture.containerId.objectName());

      const opened = decodeContainer(reader.read(fixture.file), fixture.containerKey);
      expect(opened.containerId.toHex(), where).toBe(fixture.containerId.toHex());
      expect(opened.kind, where).toBe(fixture.kind);
      expect(opened.chunkSize, where).toBe(fixture.chunkSize);
      expect(opened.entries.length, where).toBe(fixture.entries.length);

      // The stream layout is the one expectation the manifest does not state,
      // so it is derived here from the contents the manifest does state.
      let offset = 0n;
      for (const [index, entry] of opened.entries.entries()) {
        const stated = fixture.entries[index];
        const at = `${where} entry ${index}`;
        expect(entry.metadata.path, at).toBe(stated.path);
        expect(entry.metadata.mtimeSeconds, at).toBe(stated.mtimeSeconds);
        expect(entry.metadata.btimeSeconds, at).toBe(stated.btimeSeconds);
        expect(entry.content, at).toEqual(stated.content);
        expect(entry.metadata.mime, at).toBe(stated.mime);
        expect(entry.metadata.derivedFrom?.path, at).toBe(stated.derivedFrom?.path);
        expect(entry.metadata.derivedFrom?.containerId.toHex(), at).toBe(
          stated.derivedFrom?.containerId.toHex(),
        );
        expect(entry.metadata.offset, at).toBe(offset);
        expect(entry.metadata.size, at).toBe(BigInt(stated.content.length));
        offset += BigInt(stated.content.length);
      }
    }
  });

  it('opens every control object to the payload the manifest states', () => {
    for (const fixture of manifest.controlObjects) {
      const where = `${manifest.producer}/${fixture.fixture}`;
      const key = PurposeKey.derive(manifest.masterKey, purposeOfControlObject(fixture.kind));
      // Opening is where FM-11's payload padding is checked too: the plaintext
      // has to be the CBOR map carried to its Padmé bucket with zeros. A set
      // written by an implementation that skipped the padding fails here rather
      // than travelling on with the size it leaks.
      //
      // The manifest states no length for the payload, and could not usefully:
      // the two encoders order and spell map entries as they please (which is
      // why the body below is compared as fields), so the map length a writer
      // landed on is the writer's own and not something this side derives from
      // the fields the manifest states.
      const opened = decodeControlObject(reader.read(fixture.file), fixture.objectName, key);

      expect(opened.kind, where).toBe(fixture.kind);
      expect(opened.generation.value, where).toBe(fixture.generation.value);
      expect(opened.replica.index, where).toBe(fixture.replica.index);
      expect(opened.replica.count, where).toBe(fixture.replica.count);
      expect(opened.payload.masterKeyEpoch.value, where).toBe(fixture.masterKeyEpoch.value);
      // Bodies are compared as decoded CBOR fields, never as bytes: the two
      // encoders order and spell map entries as they please.
      expect(decodeBodyFields(opened.payload.body, payloadMap(fixture.kind)), where).toEqual(
        sortBodyFields(fixture.body),
      );

      // And the body is read again through the schema its kind owns, which the
      // field-by-field check above cannot stand in for: the canonical orders,
      // the `container` indexes, and the activation fields' agreement with the
      // header are what make a map an Index Snapshot rather than a map with the
      // right field names in it (spec: FM-15, FM-16).
      expect(() => readPayloadSchema(manifest, fixture, opened.payload), where).not.toThrow();
    }
  });

  // FM-16: a piece is held to the range its manifest gives it, and two pieces
  // sharing a Container record it identically — which no one piece shows alone.
  it('reads every manifest\'s pieces against the ranges it gives them', () => {
    for (const fixture of manifest.controlObjects) {
      if (fixture.kind !== 'index-snapshot' && fixture.kind !== 'activation-snapshot') {
        continue;
      }
      const where = `${manifest.producer}/${fixture.fixture}`;
      const opened = openControlObject(reader, manifest.masterKey, fixture);
      const decoded = decodeCheckpoint(opened.payload, fixture.kind);
      if (decoded.form !== 'manifest') {
        continue;
      }
      expect(() => readPieces(reader, manifest, decoded.manifest), where).not.toThrow();
    }
  });

  it('unwraps every Key Envelope to the Container Key the manifest states', () => {
    const key = PurposeKey.derive(manifest.masterKey, 'container-wrap');
    for (const fixture of manifest.keyEnvelopes) {
      const envelope = KeyEnvelope.fromBytes(reader.read(fixture.file));
      const unwrapped = unwrapContainerKey(key, fixture.containerId, envelope);
      expect(unwrapped.bytes(), `${manifest.producer}/${fixture.fixture}`).toEqual(
        fixture.containerKey.bytes(),
      );
    }
  });

  it('unlocks every stored Master Key form to the key the manifest states', async () => {
    const passphrase = utf8(manifest.passphrase);
    for (const fixture of manifest.storedMasterKeys) {
      const where = `${manifest.producer}/${fixture.fixture}`;
      const stored = StoredMasterKey.fromBytes(reader.read(fixture.file));
      // A reader follows the cost the form records rather than its own policy,
      // so the recorded cost is itself an expectation the manifest states.
      expect(stored.params, where).toEqual(fixture.argon2);

      const unlocked = await stored.unlock(passphrase);
      expect(unlocked.masterKey.bytes(), where).toEqual(fixture.masterKey.bytes());
      expect(unlocked.epoch.value, where).toBe(fixture.epoch.value);
    }
  });

  // KD-9: a form with several faults is refused for the first of them in
  // KD-9's order, so this reader and the one that wrote the set refuse it with
  // the same kind.
  it('refuses every malformed stored Master Key form as the manifest states', () => {
    for (const fixture of manifest.refusedStoredMasterKeys) {
      const where = `${manifest.producer}/${fixture.fixture}`;
      const bytes = reader.read(fixture.file);
      expect(errorCode(() => StoredMasterKey.fromBytes(bytes)), where).toBe(fixture.refusal);
    }
  });

  it('reads every Recovery Code to the pair the manifest states', () => {
    for (const fixture of manifest.recoveryCodes) {
      const where = `${manifest.producer}/${fixture.fixture}`;
      // The characters of the file, spacing and case included: both are part of
      // what a reader has to take, and the file is where the other side put
      // them (spec: KD-11).
      const decoded = decodeRecoveryCode(text(reader.read(fixture.file)));

      expect(decoded.masterKey.bytes(), where).toEqual(fixture.masterKey.bytes());
      expect(decoded.epoch.value, where).toBe(fixture.epoch.value);
    }
  });

  it('writes the same fixtures back for the other implementation to open', async () => {
    await writeReverseSet(reader, required('COFFRET_INTEROP_OUT', OUTPUT));
  });
});

function required(name: string, value: string | undefined): string {
  if (value === undefined) {
    throw new Error(`${name} is not set`);
  }
  return value;
}

/**
 * Writes the set this side hands back, with fresh key material.
 *
 * The fixtures are the ones the incoming manifest states, re-encoded here: the
 * exchange is about the byte forms, so the same logical content travelling back
 * under keys this side drew is exactly the reverse direction of the same test.
 * Every key, identifier, and Passphrase is drawn or chosen here rather than
 * copied, so an object that opens says something about this side's encoder and
 * nothing about the other side's. What travels back unchanged is only what the
 * manifest states as content — an Entry's plaintext, a payload field — because
 * a value surviving both encoders is exactly what the exchange checks.
 */
async function writeReverseSet(reader: FixtureReader, root: string): Promise<void> {
  const source = reader.manifest;
  const writer = new FixtureWriter(root);
  const masterKey = generateMasterKey();

  // The identities are drawn for the whole set before anything is encoded: a
  // derived Entry records the Container ID of the Entry it was produced from
  // (spec: FM-9), and a Container rewritten in isolation could only carry over
  // the identity the incoming set drew, leaving this set stating an origin
  // none of its Containers has.
  const identities = new Map(
    source.containers.map((fixture): [string, ContainerIdentity] => [
      fixture.containerId.toHex(),
      { containerId: generateContainerId(), containerKey: generateContainerKey() },
    ]),
  );
  const containers = source.containers.map((fixture) =>
    rewriteContainer(writer, fixture, identities),
  );

  const keyEnvelopes = source.keyEnvelopes.map((fixture) => {
    // An envelope belongs to a Container, so this one wraps the re-encoded key
    // of whichever Container the incoming envelope named.
    const container = identityOf(identities, fixture.containerId);
    const envelope = wrapContainerKey(
      PurposeKey.derive(masterKey, 'container-wrap'),
      container.containerId,
      container.containerKey,
    );
    const file = writer.write(BLOBS_DIR, `${fixture.fixture}.bin`, envelope.bytes());
    return {
      ...fixture,
      file,
      containerId: container.containerId,
      containerKey: container.containerKey,
    };
  });

  // A piece's name carries the digest of its content under a key derived from
  // the Master Key (spec: FM-12, FM-16), so under this side's Master Key every
  // piece is named afresh, and a manifest listing it names it afresh too: the
  // pieces are rewritten first, and the digests they were known by are
  // mapped to the ones this side computed.
  const nameKey = PurposeKey.derive(masterKey, 'index-snapshot-piece-name');
  const pieceDigests = new Map<string, string>();
  const rewritten = new Map<string, { payload: ControlPayload; objectName: string }>();
  for (const fixture of source.controlObjects) {
    if (fixture.kind !== 'index-snapshot-piece') {
      continue;
    }
    const payload = rewritePayload(fixture, reader.read(fixture.file), source.masterKey, pieceDigests);
    const digest = snapshotPieceDigest(nameKey, payload);
    const stated = parseControlObjectName(fixture.objectName).pieceDigest;
    if (stated === undefined) {
      throw new Error(`${fixture.fixture}: a piece's name carries a digest`);
    }
    pieceDigests.set(stated, digest);
    rewritten.set(fixture.fixture, {
      payload,
      objectName: formatControlObjectName(indexSnapshotPieceName(fixture.generation, digest)),
    });
  }

  const controlObjects = source.controlObjects.map((fixture) => {
    const piece = rewritten.get(fixture.fixture);
    const encoded = encodeControlObject({
      // The name is parsed, not rebuilt: what a name says is the object's role,
      // and the kind travels beside it because one role admits two of them
      // (spec: FM-12). A piece's alone is spelled afresh, from its digest.
      name: parseControlObjectName(piece?.objectName ?? fixture.objectName),
      kind: fixture.kind,
      key: PurposeKey.derive(masterKey, purposeOfControlObject(fixture.kind)),
      // The incoming object is opened under the key the *other* side wrote
      // it with, and re-sealed under this side's; only the content travels.
      payload:
        piece?.payload ??
        rewritePayload(fixture, reader.read(fixture.file), source.masterKey, pieceDigests),
    });
    return {
      ...fixture,
      body: renamePieces(fixture.body, pieceDigests),
      file: writer.write(OBJECTS_DIR, encoded.objectName, encoded.bytes),
      objectName: encoded.objectName,
    };
  });

  const storedMasterKeys: StoredMasterKeyFixture[] = [];
  let written: Uint8Array | undefined;
  for (const fixture of source.storedMasterKeys) {
    const stored = await StoredMasterKey.create({
      passphrase: utf8(PASSPHRASE),
      masterKey,
      epoch: fixture.epoch,
      params: fixture.argon2,
    });
    written = stored.bytes();
    storedMasterKeys.push({
      ...fixture,
      file: writer.write(BLOBS_DIR, `${fixture.fixture}.bin`, written),
      masterKey,
    });
  }

  // The refused forms are made by editing a form this side wrote, so every
  // field the edit leaves alone is one this side's writer produced.
  const edited = written;
  if (edited === undefined) {
    throw new Error('the incoming set carries no stored Master Key form to edit');
  }
  const refusedStoredMasterKeys = source.refusedStoredMasterKeys.map(
    (fixture): RefusedStoredMasterKeyFixture => ({
      ...fixture,
      file: writer.write(BLOBS_DIR, `${fixture.fixture}.bin`, refusedForm(fixture.fixture, edited)),
    }),
  );

  // A code is one Master Key on its own, not the set's: the incoming set states
  // a key per code, and one drawn here per code is what keeps a reader that
  // carried the set's key into every one of them from passing.
  const recoveryCodes = source.recoveryCodes.map((fixture): RecoveryCodeFixture => {
    const key = generateMasterKey();
    const code = encodeRecoveryCode({ masterKey: key, epoch: fixture.epoch });
    // Whichever form the incoming code was spelled in travels back in the same
    // one, so both the bare and the grouped spelling cross in both directions.
    const spelled = /\s/.test(text(reader.read(fixture.file))) ? groupRecoveryCode(code) : code;
    return {
      ...fixture,
      file: writer.write(BLOBS_DIR, `${fixture.fixture}.txt`, utf8(spelled)),
      masterKey: key,
    };
  });

  writer.writeManifest({
    producer: 'typescript',
    masterKey,
    passphrase: PASSPHRASE,
    containers,
    controlObjects,
    keyEnvelopes,
    storedMasterKeys,
    refusedStoredMasterKeys,
    recoveryCodes,
  });
}

/**
 * The faults the refused fixture `fixture` carries, made in a copy of `stored`.
 *
 * Each refused fixture is known by the faults its name states, so a name this
 * side does not know is a fixture it cannot write back, and the run stops on it.
 */
function refusedForm(fixture: string, stored: Uint8Array): Uint8Array {
  switch (fixture) {
    case 'stored-master-key-several-faults': {
      // One byte past the length the recorded salt length makes it, and
      // iterations at `u32::MAX`: KD-9 checks the length first.
      const bytes = Uint8Array.from(stored);
      writeU32BE(bytes, 12, 0xffff_ffff);
      return concatBytes(bytes, new Uint8Array(1));
    }
    default:
      throw new Error(`no faults are known for the refused fixture ${fixture}`);
  }
}

/** The map kind a control object of `kind` carries as its payload. */
function payloadMap(kind: ControlObjectKind): MapFields {
  switch (kind) {
    case 'journal':
      return JOURNAL_RECORD;
    case 'index-snapshot':
    case 'activation-snapshot':
      return INDEX_SNAPSHOT;
    case 'keyring':
      return KEYRING;
    case 'index-snapshot-piece':
      return INDEX_SNAPSHOT_PIECE;
  }
}

/**
 * Reads one payload through the schema its kind owns, raising if it is not one.
 *
 * A Keyring is read once further, because one of its values is not in its
 * payload at all: the `set_digest` its name carries is recomputed from the
 * key table this side decoded and held against that name
 * (spec: FM-17, FM-12, KL-1). That is the only expectation in the exchange the
 * manifest states outside the body — and it has to be, since a payload
 * carrying its own digest would have the digest cover itself.
 */
function readPayloadSchema(
  manifest: Manifest,
  fixture: ControlObjectFixture,
  payload: ControlPayload,
): void {
  switch (fixture.kind) {
    case 'journal': {
      // Through the reader of both forms, and one of the whole-Keyring form
      // through that form's own reader too (spec: FM-15).
      const record = decodeSegmentedJournalRecord(payload, fixture.generation);
      if (record.keyring.form === 'whole') {
        decodeJournalRecord(payload, fixture.generation);
      }
      break;
    }
    case 'index-snapshot':
    case 'activation-snapshot':
      if (decodeCheckpoint(payload, fixture.kind).form === 'whole') {
        decodeIndexSnapshot(payload, fixture.kind);
      }
      break;
    case 'keyring': {
      const stated = parseControlObjectName(fixture.objectName).setDigest;
      const computed = keyringSetDigest(decodeKeyring(payload));
      if (computed !== stated) {
        throw new Error(
          `set_digest: the key table digests to ${computed}, the name states ${stated}`,
        );
      }
      break;
    }
    case 'index-snapshot-piece': {
      // A piece's digest is not in its payload either: it is recomputed under
      // the piece-name key and held against the name (spec: FM-12, FM-16).
      decodeSnapshotPiece(payload);
      const stated = parseControlObjectName(fixture.objectName).pieceDigest;
      const computed = snapshotPieceDigest(
        PurposeKey.derive(manifest.masterKey, 'index-snapshot-piece-name'),
        payload,
      );
      if (computed !== stated) {
        throw new Error(`digest: the piece digests to ${computed}, the name states ${stated}`);
      }
      break;
    }
  }
}

/** Opens one control object of the set under the key of its kind. */
function openControlObject(
  reader: FixtureReader,
  masterKey: MasterKey,
  fixture: ControlObjectFixture,
): { payload: ControlPayload } {
  return decodeControlObject(
    reader.read(fixture.file),
    fixture.objectName,
    PurposeKey.derive(masterKey, purposeOfControlObject(fixture.kind)),
  );
}

/**
 * Reads the pieces `snapshot` lists out of the set, each against the range the
 * manifest gives it, and holds the Containers two pieces share to one record
 * (spec: FM-16).
 */
function readPieces(
  reader: FixtureReader,
  manifest: Manifest,
  snapshot: IndexSnapshotManifest,
): void {
  const shared = new Map<string, unknown>();
  snapshot.pieces.forEach((reference, index) => {
    const name = formatControlObjectName(pieceObjectName(reference));
    const fixture = manifest.controlObjects.find((candidate) => candidate.objectName === name);
    if (fixture === undefined) {
      throw new Error(`the manifest lists ${name}, which no fixture in the set is`);
    }
    const opened = openControlObject(reader, manifest.masterKey, fixture);
    const digest = snapshotPieceDigest(
      PurposeKey.derive(manifest.masterKey, 'index-snapshot-piece-name'),
      opened.payload,
    );
    if (digest !== reference.digest) {
      throw new Error(`${name} digests to ${digest}, and its manifest names it ${reference.digest}`);
    }
    const piece: SnapshotPiece = decodeSnapshotPiece(opened.payload);
    requirePieceRange(piece, reference, snapshot.pieces[index + 1]?.firstPath);
    for (const container of piece.containers) {
      const recorded = JSON.stringify(container, (_, value: unknown) =>
        typeof value === 'bigint' ? value.toString() : value,
      );
      const earlier = shared.get(container.id.toHex());
      if (earlier !== undefined && earlier !== recorded) {
        throw new Error(`two pieces record ${container.id.toHex()} differently`);
      }
      shared.set(container.id.toHex(), recorded);
    }
  });
}

/**
 * The fields the manifest states for one control object, with every piece
 * digest a manifest's `pieces` names replaced by the one this side computed.
 */
function renamePieces(body: BodyField[], digests: ReadonlyMap<string, string>): BodyField[] {
  return body.map((field) =>
    field.key === 'pieces' && field.type === 'array'
      ? { ...field, value: field.value.map((piece) => renamePiece(piece, digests)) }
      : field,
  );
}

function renamePiece(piece: BodyValue, digests: ReadonlyMap<string, string>): BodyValue {
  if (piece.type !== 'map') {
    return piece;
  }
  return {
    type: 'map',
    value: piece.value.map((field) =>
      field.key === 'digest' && field.type === 'text'
        ? { ...field, value: digests.get(field.value) ?? field.value }
        : field,
    ),
  };
}

/**
 * The payload this side writes back for one incoming control object.
 *
 * Each payload is decoded and encoded again through its kind's own schema, so
 * the set travelling back was written by this side's FM-15, FM-16, and FM-17
 * encoders rather than assembled from the manifest's field list — which is the
 * half of the exchange the incoming direction cannot cover.
 */
function rewritePayload(
  fixture: ControlObjectFixture,
  object: Uint8Array,
  masterKey: MasterKey,
  pieceDigests: ReadonlyMap<string, string>,
): ControlPayload {
  const opened = decodeControlObject(
    object,
    fixture.objectName,
    PurposeKey.derive(masterKey, purposeOfControlObject(fixture.kind)),
  );
  switch (fixture.kind) {
    case 'journal': {
      // Each form travels back in the form it came in (spec: FM-15).
      const record = decodeSegmentedJournalRecord(opened.payload, fixture.generation);
      return record.keyring.form === 'whole'
        ? encodeJournalRecord({ ...record, keyring: record.keyring.commitment })
        : encodeSegmentedJournalRecord({ ...record, keyring: record.keyring.change });
    }
    case 'index-snapshot':
    case 'activation-snapshot': {
      const decoded = decodeCheckpoint(opened.payload, fixture.kind);
      if (decoded.form === 'whole') {
        return encodeIndexSnapshot(decoded.snapshot);
      }
      // The pieces it lists were named afresh under this side's key, so it
      // lists them by their new names (spec: FM-12, FM-16).
      return encodeIndexSnapshotManifest({
        ...decoded.manifest,
        pieces: decoded.manifest.pieces.map((piece) => ({
          ...piece,
          digest: pieceDigests.get(piece.digest) ?? piece.digest,
        })),
      });
    }
    case 'index-snapshot-piece':
      return encodeSnapshotPiece(decodeSnapshotPiece(opened.payload), fixture.masterKeyEpoch);
    case 'keyring':
      // The key table travels unchanged, so the digest does too — which is what
      // lets the name below stay the one the incoming set used (spec: FM-17).
      return encodeKeyring(decodeKeyring(opened.payload), fixture.masterKeyEpoch);
  }
}

/** What this side draws to stand in for one Container of the incoming set. */
interface ContainerIdentity {
  containerId: ContainerId;
  containerKey: ContainerKey;
}

/** The identity this side drew for the Container an incoming fixture names. */
function identityOf(
  identities: ReadonlyMap<string, ContainerIdentity>,
  containerId: ContainerId,
): ContainerIdentity {
  const identity = identities.get(containerId.toHex());
  if (identity === undefined) {
    throw new Error(`no Container fixture in the set is ${containerId.toHex()}`);
  }
  return identity;
}

function rewriteContainer(
  writer: FixtureWriter,
  fixture: ContainerFixture,
  identities: ReadonlyMap<string, ContainerIdentity>,
): ContainerFixture {
  const { containerId, containerKey } = identityOf(identities, fixture.containerId);
  // A derived Entry's origin follows the Container it names into this set, so
  // the parent it records is the one actually holding that Entry here
  // (spec: FM-9).
  const entries = fixture.entries.map((entry) =>
    entry.derivedFrom === undefined
      ? entry
      : {
          ...entry,
          derivedFrom: {
            ...entry.derivedFrom,
            containerId: identityOf(identities, entry.derivedFrom.containerId).containerId,
          },
        },
  );
  const sources: EntrySource[] = entries.map((entry) => ({
    path: entry.path,
    mtimeSeconds: entry.mtimeSeconds,
    ...(entry.btimeSeconds === undefined ? {} : { btimeSeconds: entry.btimeSeconds }),
    content: entry.content,
    ...(entry.derivedFrom === undefined ? {} : { derivedFrom: entry.derivedFrom }),
    ...(entry.mime === undefined ? {} : { mime: entry.mime }),
  }));

  const encoded = encodeContainer({
    containerId,
    kind: fixture.kind,
    key: containerKey,
    chunkSize: fixture.chunkSize,
    entries: sources,
  });
  return {
    ...fixture,
    file: writer.write(OBJECTS_DIR, encoded.objectName, encoded.bytes),
    objectName: encoded.objectName,
    containerId,
    containerKey,
    entries,
  };
}

/** The bytes of a Passphrase, which is text a user typed. */
function utf8(text: string): Uint8Array {
  return new TextEncoder().encode(text);
}

/** The characters of a fixture that holds text rather than opaque bytes. */
function text(bytes: Uint8Array): string {
  return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
}

function named(fixture: { fixture: string }): string {
  return fixture.fixture;
}
