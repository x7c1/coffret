/**
 * What the parts of an Index Snapshot spell alike (spec: FM-16): the
 * activation fields a manifest carries, and the `containers` and `entries`
 * arrays a piece carries for its range, an Entry's `container` indexing the
 * `containers` of the piece it is in.
 */

import { comparePaths, compareBytes, requireStrictlyIncreasing } from './canonicalOrder.js';
import { decodeContainerMap, encodeContainerMap } from './wireContainer.js';
import {
  asCborMap,
  optionalText,
  optionalUint,
  requiredArray,
  requiredUint,
  type CborMap,
} from '../internal/cbor.js';
import {
  decodeCatalogEntryMap,
  encodeCatalogEntryMap,
} from '../internal/catalogEntryMap.js';
import { fail, type CoffretErrorCode } from '../errors.js';
import { Generation } from '../model/generation.js';
import type { ContainerSummary } from '../model/containerSummary.js';
import type { EntryLocation } from '../model/entryLocation.js';
import { MAX_ENTRY_NUMBER } from '../model/entryRename.js';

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

const BASE_HEAD_GENERATION = 'base_head_generation';
const ACTIVATION_SLOT = 'activation_slot';

/**
 * Writes `containers` in Container ID order and `entries` in Entry Path order,
 * whatever order they were handed over in, each Entry's `container` indexing
 * the `containers` written beside it (spec: FM-16).
 */
export function encodeCatalog(
  map: Map<string, unknown>,
  containers: readonly ContainerSummary[],
  entries: readonly EntryLocation[],
): void {
  const ordered = [...containers].sort((left, right) =>
    compareBytes(left.id.bytes(), right.id.bytes()),
  );
  const positions = new Map(ordered.map((container, index) => [container.id.toHex(), index]));
  const sorted = [...entries].sort((left, right) => comparePaths(left.entry.path, right.entry.path));
  map.set('containers', ordered.map(encodeContainerMap));
  map.set(
    'entries',
    sorted.map((location, index) => {
      const position = positions.get(location.containerId.toHex());
      if (position === undefined) {
        fail(
          'snapshot_entry_without_container',
          `entry ${index} is held by ${location.containerId.toHex()}, which this Snapshot does not list`,
        );
      }
      const entry = encodeCatalogEntryMap(location.entry, location.depositedAtSeconds);
      entry.set('container', BigInt(position));
      entry.set('entry', BigInt(location.entryNumber));
      return entry;
    }),
  );
}

/**
 * Reads `containers` and `entries` back, verifying both orders, every
 * `container` index, and that no two Entries name one Container and entry
 * number (spec: FM-9, FM-16).
 */
export function decodeCatalog(
  map: CborMap,
  code: CoffretErrorCode,
): { containers: ContainerSummary[]; entries: EntryLocation[] } {
  const containers: ContainerSummary[] = requiredArray(map, 'containers', code).map(
    (container, index) => decodeContainerMap(asCborMap(container, code, `container ${index}`), code),
  );
  requireStrictlyIncreasing('containers', containers, (left, right) =>
    compareBytes(left.id.bytes(), right.id.bytes()),
  );

  const entries: EntryLocation[] = requiredArray(map, 'entries', code).map((value, index) => {
    const entry = asCborMap(value, code, `entry ${index}`);
    const container = requiredUint(entry, 'container', code);
    if (container >= BigInt(containers.length)) {
      fail(
        'dangling_container_index',
        `entry ${index} names container ${container}, not one of the ${containers.length} this Snapshot lists`,
      );
    }
    const entryNumber = requiredUint(entry, 'entry', code);
    if (entryNumber > BigInt(MAX_ENTRY_NUMBER)) {
      fail(code, `entry is an entry number below 2^32, found ${entryNumber}`);
    }
    // `container` and `entry` are the Snapshot's own fields and no part of the
    // entry map, and the entry-map reader ignores what it does not know, so the
    // whole map is handed over as it stands.
    const decoded = decodeCatalogEntryMap(entry, code);
    return {
      containerId: containers[Number(container)].id,
      entryNumber: Number(entryNumber),
      entry: decoded.entry,
      depositedAtSeconds: decoded.depositedAtSeconds,
    };
  });
  requireStrictlyIncreasing('entries', entries, (left, right) =>
    comparePaths(left.entry.path, right.entry.path),
  );
  // `(Container ID, entry number)` names exactly one Entry (spec: FM-9).
  const named = new Set<string>();
  entries.forEach((location, index) => {
    const key = `${location.containerId.toHex()}/${location.entryNumber}`;
    if (named.has(key)) {
      fail(
        'snapshot_names_one_entry_twice',
        `entry ${index} names entry number ${location.entryNumber} of ${location.containerId.toHex()}, which an earlier entry already names`,
      );
    }
    named.add(key);
  });
  return { containers, entries };
}

/** Writes the activation fields, where `activation` is set (spec: FM-16, MR-2). */
export function writeActivation(
  map: Map<string, unknown>,
  activation: SnapshotActivation | undefined,
): void {
  if (activation !== undefined) {
    map.set(BASE_HEAD_GENERATION, activation.baseHeadGeneration.value);
    if (activation.activationSlot !== undefined) {
      map.set(ACTIVATION_SLOT, activation.activationSlot);
    }
  }
}

/**
 * The activation fields, checked against the kind the header declared: the
 * activation kind's alone, and `base_head_generation` required on it
 * (spec: FM-16, MR-2).
 */
export function readActivation(
  map: CborMap,
  activating: boolean,
  code: CoffretErrorCode,
): SnapshotActivation | undefined {
  if (!activating) {
    for (const field of [BASE_HEAD_GENERATION, ACTIVATION_SLOT]) {
      if (map.get(field) !== undefined) {
        fail(
          'activation_field_on_ordinary_snapshot',
          `an ordinary Index Snapshot carries no ${field}`,
        );
      }
    }
    return undefined;
  }
  const baseHeadGeneration = optionalUint(map, BASE_HEAD_GENERATION, code);
  if (baseHeadGeneration === undefined) {
    fail(
      'activation_snapshot_field_missing',
      `an activation Index Snapshot carries ${BASE_HEAD_GENERATION}`,
    );
  }
  const activation: SnapshotActivation = {
    baseHeadGeneration: Generation.of(baseHeadGeneration),
  };
  const activationSlot = optionalText(map, ACTIVATION_SLOT, code);
  if (activationSlot !== undefined) {
    activation.activationSlot = activationSlot;
  }
  return activation;
}
