# Key Envelope

## Definition

**Key Envelope** is a [Container Key](../container/container-key/) wrapped
(encrypted) under the [Master Key](../master-key/). The committed
[Keyring](../keyring/) maps each current [Container](../container/) to one of
two things — normally its current Key Envelope, or an explicit key-lost
marker if the committed control state has no reachable envelope for it
(spec: KL-7); opening a
Container means unwrapping its envelope and decrypting with the recovered
Container Key. Among [Storage Objects](../storage-object/), only Containers
are opened through Key Envelopes; control objects are opened with
[purpose keys](../purpose-key/) derived directly from the Master Key
(spec: RV-3).

The account-cache key envelope a device keeps for a Storage account is a
different thing: it wraps no Container Key, never reaches Storage, and is
defined under [Storage](../storage/#the-grant-on-a-device).

An envelope is bound to its Container's id, so an envelope cannot be swapped
between Containers (spec: FM-14). Envelopes live outside the Containers in the
Keyring, which is what keeps Master Key rotation from touching
the Containers themselves; a [Journal](../journal/) record that adds
Containers selects the Keyring segment that holds their envelopes, beside the
live segments that hold the rest (spec: CP-10, KL-20).

## Examples

- Rotating the Master Key re-wraps every current Key Envelope, while a
  key-lost marker has no envelope to re-wrap and carries over unchanged; the
  Containers on Storage stay byte-identical (spec: MR-1)

## Collocations

- unwrap (a Key Envelope into its Container Key)
- re-wrap (every current Key Envelope when rotating the Master Key)

## Domain Rules

- A Container never has more than one current Key Envelope, and without a
  reachable envelope it is unreadable even with the Master Key — a state the
  committed Keyring records as an explicit key-lost marker
  (spec: KL-7, RV-7).
- Keyring replicas are the only Storage representation of envelopes; they
  never travel inside their Container or a Journal record
  (spec: CP-11).

## Related Concepts

- [Container Key](../container/container-key/) — what an envelope wraps
- [Keyring](../keyring/) — where every current Container's envelope or
  key-lost status is recorded
- [Master Key](../master-key/) — what envelopes are wrapped under
- [Container](../container/) — what an envelope opens
- [Specification register](../../spec/) — the behavioral rules cited by ID
