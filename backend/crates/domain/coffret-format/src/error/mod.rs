//! Everything that can go wrong writing or reading a coffret object.
//!
//! The type and its variants are here; what each variant says is in
//! [`display`], what it says underneath in [`source`], what a diagnostic
//! event may be told in [`redacted`], and what the model's own refusal
//! becomes in [`from`].

use coffret_model::{ContainerId, ControlObjectKind, ControlObjectName, EntryNumber, Generation};

use crate::account_cache_key_envelope::MAGIC_LEN as ACCOUNT_CACHE_KEY_ENVELOPE_MAGIC_LEN;
use crate::control::ControlHeader;
use crate::header::Header;
use crate::purpose::Purpose;
use crate::stored_master_key::StoredMasterKey;
use crate::token_cache::MAGIC_LEN as TOKEN_CACHE_MAGIC_LEN;

mod cbor_decode_failure;
pub use cbor_decode_failure::CborDecodeFailure;

mod cbor_encode_failure;
pub use cbor_encode_failure::CborEncodeFailure;

mod display;

mod encode_detail;
pub use encode_detail::EncodeDetail;

mod from;

mod malformed_detail;
pub use malformed_detail::MalformedDetail;

mod redacted;

mod source;

#[cfg(test)]
mod tests;

/// Result alias for this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Everything that can go wrong writing or reading a coffret object.
///
/// The header-shape variants are raised before any key is touched, so an object
/// that is not a Container v1 — or not a control object v1 — at all is
/// distinguishable from one that is but fails to open.
///
/// What a variant carries is bounded by where the value came from. A value the
/// format itself defines is named outright — a magic, a version or kind byte, a
/// field name, an index, a length, a Container `kind` spelling, and the names
/// and digests FM-12 already spells in the open. A value a payload carried is
/// not: a payload is Library content, Entry Paths among it, and an error travels
/// further than the payload does, so a reader names the field and the shape
/// found in its place (`control::cbor::describe`). The one value *a payload*
/// carried that can still reach a message is whatever ciborium quotes in its
/// own text, which is why that text never reaches a variant's own line.
///
/// A value a dependency reported is the third case: a failure this crate
/// observed as a Rust error travels as that error, so an entropy or an Argon2id
/// refusal goes into a `cause`, a CBOR decoder's refusal into
/// [`MalformedDetail::Undecodable`], and a CBOR encoder's into a
/// [`CborEncodeFailure`], and each reaches a caller through `source()` rather
/// than flattened into a `detail`.
#[derive(Debug, Clone)]
pub enum Error {
    /// Fewer bytes than a Container header occupies.
    HeaderTooShort {
        /// Bytes available.
        actual: usize,
    },
    /// The leading bytes are not the Container magic.
    UnknownMagic {
        /// The bytes found where the magic should be.
        actual: [u8; Header::MAGIC_LEN],
    },
    /// The format version byte names a version this build cannot read.
    UnsupportedVersion {
        /// The version byte found.
        actual: u8,
    },
    /// The header's reserved bytes are not zero.
    ReservedNotZero,
    /// The header records a chunk size of zero, which cuts no stream.
    ///
    /// A claim about the object and nothing else. A chunk size this build
    /// merely cannot address is
    /// [`UnaddressableOnThisBuild`](Self::UnaddressableOnThisBuild) instead.
    InvalidChunkSize,
    /// The object ends before the lengths its header declares.
    ///
    /// A claim about the object and nothing else: a length this build cannot
    /// address is [`UnaddressableOnThisBuild`](Self::UnaddressableOnThisBuild),
    /// however short the object it was read out of.
    Truncated,
    /// A length the object states is past what this build can address, so this
    /// build cannot read it.
    ///
    /// Not a claim about the object: a 64-bit reader opens what a 32-bit one
    /// refuses, and nothing about the bytes need be wrong. Which is the whole
    /// reason it is a variant of its own rather than riding on one of the ones
    /// that accuse the bytes — a caller saying "this build cannot read it" has
    /// to be able to tell that from "the header is wrong", and the gesture that
    /// remedies it is a different build rather than a different object.
    UnaddressableOnThisBuild {
        /// Which length it was, in the format's own words.
        what: &'static str,
        /// The length, exactly as the object states it.
        declared: u64,
    },
    /// The object carries a header and meta section but no chunks.
    MissingChunks,
    /// An AEAD message failed authentication; none of its plaintext is released.
    AuthenticationFailed,
    /// The meta section is not the CBOR shape this format version defines.
    MalformedMeta {
        /// Which field, and what was found there instead — or the CBOR
        /// decoder's refusal of the bytes.
        detail: MalformedDetail,
    },
    /// The meta section could not be serialized.
    MetaEncodeFailed {
        /// Which number the section could not carry — or the CBOR encoder's
        /// refusal of the value.
        detail: EncodeDetail,
    },
    /// The meta section declares a schema this build cannot read.
    UnsupportedMetaSchema {
        /// The schema number found.
        schema: u64,
    },
    /// A meta section is longer than a Container may carry
    /// ([`Header::MAX_META_LEN`]).
    ///
    /// Both ends of the format raise it, and they mean the same thing about the
    /// same number. A writer laying out a Container whose entry table would not
    /// fit refuses to store an object no reader would read; a reader refuses a
    /// header that *declares* such a section, before the section is asked for or
    /// a buffer is sized by the declaration. Nothing this build writes declares
    /// one, so a reader meeting it has met a tampered or substituted object —
    /// and has spent four bytes finding out.
    MetaSectionTooLong {
        /// The meta section length, exactly as the header records it: padded
        /// ciphertext with its tag (spec: FM-2, FM-9).
        declared: u64,
        /// The longest meta section a Container may carry.
        ceiling: u64,
    },
    /// A Container must hold at least one Entry.
    EmptyEntryTable,
    /// The entry table does not tile the plaintext stream from offset zero
    /// without gaps or overlaps.
    EntryTableNotContiguous {
        /// Index of the first entry whose offset does not follow its predecessor.
        index: usize,
    },
    /// An Entry Path in a decoded entry table is not the NFC spelling every
    /// Entry Path is in (spec: EP-1).
    ///
    /// One entry table is read out of a meta section, out of a Journal record's
    /// additions, and out of an Index Snapshot (spec: FM-9, FM-15, FM-16), so
    /// one refusal serves all three. A path that is not NFC was written by
    /// something that did not hold to EP-1, and it is refused rather than
    /// composed — see [`coffret_model::EntryPath`] for why a stored path is
    /// never rewritten.
    ///
    /// Which field carried it is named and the path itself is not, on the rule
    /// this enum states above.
    UnnormalizedEntryPath {
        /// The field the offending path stood in, as the map carrying it
        /// names it: `captured_path` in a meta section, `path` or
        /// `captured_path` in a record or a Snapshot, and
        /// `derived_from.captured_path` in either (spec: FM-9, FM-15, FM-16).
        field: &'static str,
    },
    /// An Entry Path in a decoded entry table is not in the shape every Entry
    /// Path is in (spec: EP-2).
    ///
    /// The sibling of [`UnnormalizedEntryPath`](Self::UnnormalizedEntryPath),
    /// serving the same three tables for the other half of what an Entry Path
    /// is: a path that is empty, absolute, or carries an empty, `.`, or `..`
    /// component names no position in a Library, so nothing holding to EP-2
    /// wrote it and the object it stands in does not decode.
    ///
    /// Which field carried it is named and the path itself is not, on the rule
    /// this enum states above.
    MalformedEntryPath {
        /// The field the offending path stood in, named the way
        /// [`UnnormalizedEntryPath`](Self::UnnormalizedEntryPath)'s is.
        field: &'static str,
    },
    /// The entry table cannot be laid out inside the plaintext stream's address
    /// space: one entry's `offset + size`, the sum of the entries, or the chunk
    /// layout built over them runs past the last position the format admits
    /// (spec: FM-9, FM-19).
    ///
    /// It shares a suffix with the ceiling refusals in this enum and is not one
    /// of them, which is why it carries neither a declared length nor a bound. A
    /// ceiling is a number this build chose and could choose differently — a
    /// meta section may be 64 MiB because FM-2 says so, a Keyring 64 MiB
    /// because FM-11 does — and the refusal names it so a reader can see what
    /// was passed. Here there is no one bound to name: it is raised both for
    /// a sum past FM-19's 2^63, chosen as deliberately as those are, and for
    /// an addition that merely overflows `u64`, which nobody chose at all. Nor
    /// is there a declared length — what ran past is a sum this code added up.
    /// So it keeps the name it has rather than being drawn into the ceiling
    /// vocabulary, which would tell a reader it is the same judgement as
    /// [`MetaSectionTooLong`](Self::MetaSectionTooLong) when it is not.
    StreamTooLong,
    /// The decrypted stream is not as long as the meta section says it is.
    PlaintextLengthMismatch {
        /// Length the entry table and `pad_len` imply.
        expected: u64,
        /// Length actually decrypted.
        actual: u64,
    },
    /// The padding tail holds something other than zeros.
    NonZeroPadding,
    /// The meta section holds something other than zeros after its CBOR map.
    NonZeroMetaPadding,
    /// A meta section plaintext is not the length FM-9's padding rule gives
    /// the map it carries.
    MetaPaddingLengthMismatch {
        /// The Padmé bucket the map that was read belongs in.
        expected: u64,
        /// The length the plaintext actually is.
        actual: u64,
    },
    /// A decrypted Entry does not hash to the value its metadata records.
    ContentHashMismatch {
        /// Index of the offending entry in the entry table.
        index: usize,
    },
    /// A streaming encode was closed with an Entry still short of its declared
    /// length.
    ///
    /// The entry table was written before the content arrived, so an Entry that
    /// never arrived whole would leave an object whose table describes bytes it
    /// does not hold. The usual cause is a local file that changed between being
    /// surveyed and being read.
    EntryLengthMismatch {
        /// Index of the offending entry in the entry table.
        index: usize,
        /// The length the plan declared.
        expected: u64,
        /// How much of it arrived.
        actual: u64,
    },
    /// The bytes fed for an Entry do not hash to the value its plan declares.
    ///
    /// The other half of the same guarantee: a declared size an Entry happens to
    /// keep says nothing about its content having stayed the same.
    EntryHashMismatch {
        /// Index of the offending entry in the entry table.
        index: usize,
    },
    /// More bytes were fed to a streaming encode than its entry table plans for.
    StreamOverrun {
        /// How many content bytes the whole entry table plans for.
        planned: u64,
    },
    /// A chunk run was asked for over plaintext the stream does not reach.
    ///
    /// The range came from somewhere other than this object's own entry table —
    /// a catalog describing a different state of the Library, or a caller's
    /// arithmetic — and there is no chunk to read for it.
    PlaintextRangeOutOfBounds {
        /// Where the requested range starts.
        start: u64,
        /// Where it ends.
        end: u64,
        /// How long the padded plaintext stream actually is (spec: FM-4).
        plaintext_len: u64,
    },
    /// A chunk run ended before every chunk of it had arrived whole.
    ///
    /// The run's ciphertext extent follows from the header and the meta section
    /// (spec: FM-2, FM-5), so a short delivery is the provider answering with
    /// fewer bytes than were asked for rather than anything about the object.
    /// No plaintext from the unfinished chunk is released.
    ChunkRunTruncated {
        /// How many ciphertext bytes the run covers.
        expected: u64,
        /// How many arrived.
        actual: u64,
    },
    /// More ciphertext arrived than the chunk run covers.
    ///
    /// The other half of [`ChunkRunTruncated`](Self::ChunkRunTruncated), and it
    /// carries the same two numbers for the same reason: a provider that
    /// answered with one byte too many and one that ignored the range and sent
    /// the whole object are the same variant, and only the count tells them
    /// apart afterwards.
    ChunkRunOverrun {
        /// How many ciphertext bytes the run covers.
        expected: u64,
        /// How many have been offered to the run, this piece included.
        actual: u64,
    },
    /// Fewer bytes than a control-object header occupies.
    ControlHeaderTooShort {
        /// Bytes available.
        actual: usize,
    },
    /// The leading bytes are not the control-object magic.
    UnknownControlMagic {
        /// The bytes found where the magic should be.
        actual: [u8; ControlHeader::MAGIC_LEN],
    },
    /// The format version byte names a control-object version this build cannot
    /// read.
    UnsupportedControlVersion {
        /// The version byte found.
        actual: u8,
    },
    /// The header's generation is past the largest integer the format admits
    /// (spec: FM-19).
    ///
    /// The 8 generation bytes can spell any `u64`, and the format admits only
    /// the ones below 2^63, so a header carrying a larger number is malformed
    /// framing rather than a domain value somebody built wrong — which is why
    /// this layer names the refusal instead of passing the model's through.
    /// The number travels: it is the format's own arithmetic and names nothing
    /// of the Library's content.
    ControlHeaderGenerationOutOfRange {
        /// The number the generation bytes spell.
        generation: u64,
    },
    /// The kind byte names no control-object kind this build knows.
    UnknownControlObjectKind {
        /// The kind byte found.
        actual: u8,
    },
    /// The object carries a control-object header but no payload.
    MissingControlPayload,
    /// A control object is longer than one of its kind may be
    /// ([`max_control_object_len`](crate::max_control_object_len)).
    ///
    /// Raised at both ends, as [`MetaSectionTooLong`](Self::MetaSectionTooLong)
    /// is: a writer refuses to store an object no reader would read, and a
    /// reader refuses one whose declared or actual size is past the kind's
    /// ceiling before its payload is buffered or opened. A length is not
    /// authenticated by anything — it is what Storage says, or what the object
    /// happens to be — so it is bounded before it is believed.
    ControlObjectTooLong {
        /// The kind whose ceiling was passed, as the object's own name or
        /// header names it.
        kind: ControlObjectKind,
        /// The object's length in bytes, header and tag included.
        len: u64,
        /// The longest object of that kind this build reads or writes.
        ceiling: u64,
    },
    /// A key derived for one purpose was handed to another purpose's message.
    WrongPurposeKey {
        /// The purpose the operation needs.
        expected: Purpose,
        /// The purpose the key was derived for.
        actual: Purpose,
    },
    /// A control object's name does not admit the kind its header declares.
    ///
    /// The name says what an object is stored *for* and the header says what it
    /// *is*; FM-12's admission table is the whole of the relation between them,
    /// and a pairing outside it means the name did not lead to the object it
    /// promised.
    ControlObjectKindNotAdmitted {
        /// The name the object was presented under, as the value it stands for
        /// rather than as text, so that a caller can ask which role was claimed
        /// without parsing the name again.
        name: ControlObjectName,
        /// The kind its header declares.
        kind: ControlObjectKind,
    },
    /// A control object's name disagrees with the header inside it.
    ObjectNameMismatch {
        /// Which of generation or replica position disagrees.
        field: &'static str,
    },
    /// A control-object payload is not the CBOR shape this format version
    /// defines.
    MalformedControlPayload {
        /// Which field, and what was found there instead — or the CBOR
        /// decoder's refusal of the bytes.
        detail: MalformedDetail,
    },
    /// A control-object payload is CBOR but not the map the format calls for.
    ControlPayloadNotAMap,
    /// A control-object payload plaintext holds something other than zeros
    /// after its CBOR map.
    NonZeroControlPadding,
    /// A control-object payload plaintext is not the length FM-11's padding
    /// rule gives the map it carries.
    ControlPaddingLengthMismatch {
        /// The Padmé bucket the map that was read belongs in.
        expected: u64,
        /// The length the plaintext actually is.
        actual: u64,
    },
    /// A control-object payload does not say which Master Key epoch wrote it.
    MissingMasterKeyEpoch,
    /// A control-object payload could not be serialized.
    ControlPayloadEncodeFailed {
        /// The CBOR encoder's refusal of the value.
        cause: CborEncodeFailure,
    },
    /// A writer put a field in a stored map that the field-number registry
    /// gives that map kind no live field number for (spec: FM-9).
    ///
    /// Only a writer bug produces it: every map this crate writes is built
    /// from field names its own declaration of the registry carries, and a
    /// retired name is refused here rather than written under a number no
    /// reader will read again.
    UnregisteredField {
        /// The map kind, as the registry's `map` column spells it.
        map: &'static str,
        /// The map key the writer used: the field name, or — for a key that
        /// is not text — its CBOR value's `Debug` spelling.
        field: String,
    },
    /// A control-object payload carried to its Padmé bucket is longer than this
    /// platform can address.
    ControlPayloadTooLong {
        /// The padded length FM-11's rule calls for.
        padded: u64,
    },
    /// A Journal record payload is not the CBOR shape FM-15 defines.
    MalformedJournalRecord {
        /// Which field, and what was found there instead — or the CBOR
        /// decoder's refusal of the bytes.
        detail: MalformedDetail,
    },
    /// A Journal record payload declares a schema below the lowest this build
    /// reads, such as a record naming one Keyring tuple in place of the
    /// segments (spec: FM-15).
    UnsupportedJournalRecordSchema {
        /// The schema number found.
        schema: u64,
    },
    /// A Journal record names, in `required_schema`, a schema above the one
    /// this build implements: applying it faithfully takes a meaning this
    /// build does not know (spec: FM-9, FM-15).
    ///
    /// Not a malformed record and not one to skip: a reader that ignored the
    /// fields it does not know would apply part of the record and hold a
    /// catalog every newer device disagrees with, without saying so. A replay
    /// or a catch-up that meets one stops there, and a newer build is what
    /// reads on past it.
    JournalRecordNeedsNewerBuild {
        /// The generation the object's header declared.
        generation: Generation,
        /// The schema the record says its reader must implement.
        required: u64,
        /// The schema this build implements.
        implemented: u64,
    },
    /// A Journal record's `prev` does not name the head it was built on
    /// (spec: FM-15).
    ///
    /// A record at generation *g* succeeds head *g − 1*, so its own statement
    /// of what it was built on has exactly one right value; the record at
    /// generation 0 succeeds nothing and states none.
    JournalRecordPrevMismatch {
        /// The generation the object's header declared.
        generation: Generation,
        /// The head the payload claimed, absent where it carried no `prev`.
        prev: Option<Generation>,
    },
    /// An Index Snapshot payload is not the CBOR shape FM-16 defines.
    MalformedIndexSnapshot {
        /// Which field, and what was found there instead — or the CBOR
        /// decoder's refusal of the bytes.
        detail: MalformedDetail,
    },
    /// An Index Snapshot payload declares a schema below the lowest this build
    /// reads, such as a whole-Library Snapshot carrying every Entry in one
    /// object (spec: FM-16).
    UnsupportedIndexSnapshotSchema {
        /// The schema number found.
        schema: u64,
    },
    /// A Keyring replica's payload is not the CBOR shape FM-17 defines.
    MalformedKeyringReplica {
        /// Which field, and what was found there instead — or the CBOR
        /// decoder's refusal of the bytes.
        detail: MalformedDetail,
    },
    /// A Keyring replica's payload declares a schema this build cannot read.
    UnsupportedKeyringReplicaSchema {
        /// The schema number found.
        schema: u64,
    },
    /// An element of a Keyring's `mapping` spells its key-lost marker `false`
    /// (spec: FM-17).
    ///
    /// The marker's presence is what records the loss, and FM-17 spells it
    /// `true`, so a `false` there is not a way of saying there is no marker —
    /// it is a writer stating the field in a form the rule does not define.
    KeyringElementMarkerNotTrue {
        /// Position of the offending element in `mapping`.
        index: usize,
    },
    /// An element of a Keyring's `mapping` carries neither a Key Envelope nor
    /// a key-lost marker (spec: FM-17).
    ///
    /// Every Container the Keyring maps is mapped to exactly one of the two, so
    /// an element carrying neither maps its Container to no determinate state —
    /// which is what KL-7's completeness rules out.
    KeyringElementWithoutEnvelopeOrMarker {
        /// Position of the offending element in `mapping`.
        index: usize,
    },
    /// An element of a Keyring's `mapping` carries both a Key Envelope and a
    /// key-lost marker (spec: FM-17).
    ///
    /// The marker records that no envelope is reachable, so an element carrying
    /// one beside an envelope contradicts itself.
    KeyringElementWithEnvelopeAndMarker {
        /// Position of the offending element in `mapping`.
        index: usize,
    },
    /// An array in a control-object payload is not in the canonical order its
    /// rule gives it (spec: FM-15, FM-16, FM-17).
    ///
    /// The order is what makes one Library state have one encoding, so a
    /// payload that is not in it is refused rather than sorted into shape.
    ControlPayloadOutOfOrder {
        /// The field holding the array, as its rule names it.
        array: &'static str,
        /// Position of the first element that does not follow its predecessor.
        index: usize,
    },
    /// An Index Snapshot being written holds an Entry in a Container the
    /// Snapshot does not list.
    SnapshotEntryWithoutContainer {
        /// Position of the offending Entry in the content handed in.
        entry: usize,
        /// The Container it named.
        container_id: ContainerId,
    },
    /// An addition in a Journal record payload carries no Entry (spec: FM-10).
    ///
    /// A Container is built out of Entries, so one holding none is a Container
    /// no writer produces and an addition that adds nothing to an Index.
    AdditionWithoutEntries {
        /// Position of the offending addition in `additions`.
        addition: usize,
    },
    /// An addition's entry table does not tile its Container's plaintext
    /// stream from offset 0 (spec: FM-9).
    ///
    /// Every Entry begins where its predecessor ended, so a gap, an overlap,
    /// and a table starting anywhere else are one refusal, raised at the Entry
    /// that breaks the walk.
    AdditionEntriesDoNotTile {
        /// Position of the offending addition in `additions`.
        addition: usize,
        /// Position of the offending Entry in that addition's table.
        entry: usize,
        /// Where the walk stood: the end of everything before it.
        expected: u64,
        /// Where the Entry claims to start instead.
        found: u64,
    },
    /// An addition's entry table names one Entry Path twice (spec: EP-5).
    ///
    /// Only the positions travel. Which path it was is Library content, and
    /// two indices say which element to look at without naming any of it.
    AdditionNamesOnePathTwice {
        /// Position of the offending addition in `additions`.
        addition: usize,
        /// Position of the second Entry naming a path the table already holds.
        entry: usize,
    },
    /// An element of a Journal record's `renames` gives an Entry a path under
    /// the top-level component reserved for derived Entries (spec: FM-15).
    ///
    /// Only the position travels, for the reason
    /// [`AdditionNamesOnePathTwice`](Self::AdditionNamesOnePathTwice)'s does.
    RenameIntoReservedNamespace {
        /// Position of the offending element in `renames`.
        rename: usize,
    },
    /// An Index Snapshot payload names one Entry of one Container twice
    /// (spec: FM-9, FM-16).
    ///
    /// `(Container ID, entry number)` names exactly one Entry, so two Snapshot
    /// entries carrying the same pair are one Entry at two paths.
    SnapshotNamesOneEntryTwice {
        /// Position of the second Snapshot entry naming the pair.
        entry: usize,
        /// The Container both name.
        container_id: ContainerId,
        /// The entry number both name.
        entry_number: EntryNumber,
    },
    /// An Index Snapshot payload's checkpoint claims to have applied a Journal
    /// generation past the head it stands at (spec: CK-1).
    ///
    /// The two coincide after an ordinary commit and diverge only downwards, at
    /// an epoch activation. A Journal generation past the head names records
    /// applied to reach a state the head does not cover, which no commit
    /// produces.
    CheckpointJournalAheadOfHead {
        /// The control-head generation the checkpoint represents.
        head_generation: Generation,
        /// The last Journal generation it claims to have applied.
        journal_generation: Generation,
    },
    /// An Index Snapshot payload checkpoints a head other than the one its
    /// object name is for (spec: CK-10, FM-13).
    ///
    /// An ordinary Snapshot at `idx-<generation>` is the checkpoint of that
    /// head, and an activation Snapshot at `head-<generation>` takes that head
    /// position itself, so either way the payload's `head_generation` is the
    /// generation the object is named for. One that says otherwise would let a
    /// device restore an Index whose checkpoint and whose recorded starting
    /// point disagree.
    SnapshotCheckpointsAnotherHead {
        /// The generation the object's own name declared.
        generation: Generation,
        /// The head the payload claims to checkpoint.
        head_generation: Generation,
    },
    /// An activation Index Snapshot names a base head that is not earlier than
    /// the head it takes (spec: FM-16).
    ///
    /// The base head is the one whose commit slot this activation consumed and
    /// whose writers it thereby fenced (spec: CP-3, MR-2), so it is a head the
    /// Library already reached and the activation is its successor.
    ActivationBaseHeadNotEarlier {
        /// The head this Snapshot takes.
        head_generation: Generation,
        /// The head whose commit slot it claims to have consumed.
        base_head_generation: Generation,
    },
    /// An Index Snapshot payload holds an Entry whose `container` index names
    /// no element of `containers` (spec: FM-16).
    DanglingContainerIndex {
        /// Position of the offending Entry in `entries`.
        entry: usize,
        /// The index it carried.
        container: u64,
        /// How many Containers the payload lists.
        containers: usize,
    },
    /// An ordinary Index Snapshot payload carries a field only an activation
    /// Snapshot may (spec: FM-16, MR-2).
    ActivationFieldOnOrdinarySnapshot {
        /// The field, as FM-16 names it.
        field: &'static str,
    },
    /// An activation Index Snapshot payload lacks a field it must carry
    /// (spec: FM-16, MR-2).
    ActivationSnapshotFieldMissing {
        /// The field, as FM-16 names it.
        field: &'static str,
    },
    /// A payload was presented as an Index Snapshot under a control-object kind
    /// that is not one (spec: FM-11).
    NotAnIndexSnapshotKind {
        /// The kind the object's header declared.
        kind: ControlObjectKind,
    },
    /// An Index Snapshot manifest names a `required_schema` above the one this
    /// build implements (spec: FM-9, FM-16).
    ///
    /// Refused rather than read with the fields this build does not know
    /// ignored, as [`JournalRecordNeedsNewerBuild`](Self::JournalRecordNeedsNewerBuild)
    /// is for a record.
    IndexSnapshotNeedsNewerBuild {
        /// The generation the object's header declared.
        generation: Generation,
        /// The schema the manifest says its reader must implement.
        required: u64,
        /// The schema this build implements.
        implemented: u64,
    },
    /// A piece of an Index Snapshot is not the CBOR shape FM-16 defines.
    MalformedSnapshotPiece {
        /// Which field, and what was found there instead — or the CBOR
        /// decoder's refusal of the bytes.
        detail: MalformedDetail,
    },
    /// A piece of an Index Snapshot declares a schema this build cannot read.
    UnsupportedSnapshotPieceSchema {
        /// The schema number found.
        schema: u64,
    },
    /// A piece's content does not digest to the digest its manifest names it
    /// by (spec: FM-12, FM-16).
    ///
    /// The digest is keyed, so both values are safe to write down: neither says
    /// anything about the content to a reader without the Master Key.
    ///
    /// The two digests are boxed so that this variant is no wider than the
    /// ones already here, which every `Result` of this crate pays for.
    PieceDigestMismatch {
        /// The digest the manifest names the piece by.
        stated: Box<str>,
        /// The digest of the piece this reader opened.
        computed: Box<str>,
    },
    /// A piece holds a different number of Entries than its manifest says
    /// (spec: FM-16).
    PieceEntryCountMismatch {
        /// The count the manifest states.
        stated: u64,
        /// The count the piece holds.
        found: u64,
    },
    /// An Entry of a piece lies outside the range its manifest gives the piece:
    /// the first Entry is not at the path the range starts at, or an Entry is
    /// at or past the path the next piece starts at (spec: FM-16).
    PieceEntryOutsideRange {
        /// Position of the offending Entry in the piece's `entries`.
        entry: usize,
    },
    /// A piece lists a Container none of its Entries belongs to (spec: FM-16).
    ///
    /// A piece carries the Containers its Entries belong to and no others, so
    /// one range of Entries has one encoding.
    PieceContainerUnreferenced {
        /// Position of the Container in the piece's `containers`.
        container: usize,
    },
    /// Two pieces of one Snapshot record one Container differently
    /// (spec: FM-16).
    ///
    /// A Container whose Entries span two pieces appears in each with
    /// identical content, so a disagreement is two statements about one
    /// Container and neither is chosen.
    PiecesDisagreeOnContainer {
        /// The Container the two pieces record.
        container_id: coffret_model::ContainerId,
    },
    /// The pieces handed over to assemble a Snapshot are not the ones its
    /// manifest lists, one per element (spec: FM-16).
    PiecesDoNotMatchManifest {
        /// How many pieces the manifest lists.
        listed: usize,
        /// How many were handed over.
        given: usize,
    },
    /// A piece of an Index Snapshot holds no Entries, or a manifest lists one
    /// that holds none (spec: FM-16).
    ///
    /// A piece covers a range of the Library's Entries starting at its first,
    /// so one of none covers nothing; a Library of no Entries has a manifest of
    /// no pieces.
    PieceWithoutEntries,
    /// A manifest lists a piece first written by a checkpoint after the one the
    /// manifest stands at (spec: FM-13, FM-16).
    ///
    /// A piece's name carries the generation of the checkpoint that first wrote
    /// it, and a checkpoint lists only pieces it or an earlier one wrote.
    PieceNewerThanCheckpoint {
        /// Position of the piece in the manifest's `pieces`.
        piece: usize,
        /// The generation the piece's name carries.
        generation: Generation,
        /// The head the manifest stands at.
        head_generation: Generation,
    },
    /// An activation Index Snapshot's manifest lists a piece first written by a
    /// checkpoint before the activation (spec: FM-13, FM-16).
    ///
    /// A rotation rewrites every piece under the new epoch's keys for the
    /// activation Snapshot, so an activation lists only pieces of its own head
    /// generation, and old-epoch cleanup tells a piece's epoch from its
    /// generation alone.
    ActivationListsEarlierPiece {
        /// Position of the piece in the manifest's `pieces`.
        piece: usize,
        /// The generation the piece's name carries.
        generation: Generation,
        /// The head the activation takes.
        head_generation: Generation,
    },
    /// The leading bytes are not the stored Master Key magic.
    UnknownStoredMasterKeyMagic {
        /// The bytes found where the magic should be.
        actual: [u8; StoredMasterKey::MAGIC_LEN],
    },
    /// The version byte names a stored Master Key form this build cannot read.
    UnsupportedStoredMasterKeyVersion {
        /// The version byte found.
        actual: u8,
    },
    /// The stored Master Key is not the length its own header declares: it ends
    /// early, or bytes follow the wrapped key.
    StoredMasterKeyLengthMismatch,
    /// The epoch sealed beside a stored Master Key numbers no epoch
    /// (spec: KD-9, FM-13, FM-19).
    ///
    /// The 8 epoch bytes can spell any `u64`, and the ones that number an epoch
    /// are those from 1 up to the largest integer the format admits, so a form
    /// carrying 0 or anything past that spells no epoch at all. Why this layer
    /// names such a refusal rather than passing the model's through, and why
    /// the number travels with it, is the reading
    /// [`ControlHeaderGenerationOutOfRange`](Self::ControlHeaderGenerationOutOfRange)
    /// gives.
    StoredMasterKeyEpochOutOfRange {
        /// The number the epoch bytes spell.
        epoch: u64,
    },
    /// A stored Master Key records an Argon2id cost above what a reader
    /// accepts (spec: KD-9).
    ///
    /// Refused before any derivation, so the Passphrase was never checked:
    /// this is not [`AuthenticationFailed`](Self::AuthenticationFailed), and
    /// nothing is retried at a lower cost. A writer asked for such a cost is
    /// refused the same way, since it would write a form no reader opens
    /// (spec: KD-6).
    Argon2CostAboveCeiling {
        /// The parameter over its ceiling, as KD-9's layout table names it.
        parameter: &'static str,
        /// The value recorded or asked for.
        value: u32,
        /// The most a reader accepts for that parameter.
        ceiling: u32,
    },
    /// The leading bytes are not the sealed token cache magic.
    UnknownTokenCacheMagic {
        /// The bytes found where the magic should be.
        actual: [u8; TOKEN_CACHE_MAGIC_LEN],
    },
    /// The version byte names a token cache form this build cannot read.
    UnsupportedTokenCacheVersion {
        /// The version byte found.
        actual: u8,
    },
    /// The token cache ends before the form's fixed part and one tag.
    TokenCacheTooShort {
        /// Bytes available.
        actual: usize,
    },
    /// The leading bytes are not the account-cache key envelope magic
    /// (spec: KD-12).
    UnknownAccountCacheKeyEnvelopeMagic {
        /// The bytes found where the magic should be.
        actual: [u8; ACCOUNT_CACHE_KEY_ENVELOPE_MAGIC_LEN],
    },
    /// The version byte names an account-cache key envelope form this build
    /// cannot read (spec: KD-12).
    UnsupportedAccountCacheKeyEnvelopeVersion {
        /// The version byte found.
        actual: u8,
    },
    /// The account-cache key envelope is not the one length the form has
    /// (spec: KD-12).
    AccountCacheKeyEnvelopeLength {
        /// Bytes available.
        actual: usize,
    },
    /// A Recovery Code has no separator `1` to divide its prefix from the rest
    /// (spec: KD-11).
    ///
    /// The separator is the one `1` a code holds — the alphabet after it leaves
    /// the character out — so a copy without one has dropped it, and without
    /// it the prefix cannot be told from the data.
    RecoveryCodeMissingSeparator,
    /// A Recovery Code has nothing before its separator, where `coffret` goes
    /// (spec: KD-11).
    ///
    /// A string that does have a prefix and a separator but too few characters
    /// after them is not this: it is a code whose checksum cannot verify, and
    /// [`RecoveryCodeChecksumFailed`](Self::RecoveryCodeChecksumFailed) is what
    /// ends that read.
    RecoveryCodeEmptyPrefix,
    /// A Recovery Code's prefix holds a character no Bech32 human-readable part
    /// can: anything outside printable US-ASCII (spec: KD-11).
    ///
    /// The prefix is not a secret — every code starts with the same `coffret`
    /// — so the character travels with the refusal the way a data character
    /// does in [`RecoveryCodeInvalidCharacter`](Self::RecoveryCodeInvalidCharacter).
    RecoveryCodeInvalidPrefixCharacter {
        /// The character found.
        actual: char,
    },
    /// A Recovery Code holds a character outside the Bech32 alphabet.
    ///
    /// The alphabet leaves out `1`, `b`, `i` and `o` precisely because they are
    /// the ones a hand copy substitutes, so naming the character is naming the
    /// transcription mistake.
    RecoveryCodeInvalidCharacter {
        /// The character found.
        actual: char,
    },
    /// A Recovery Code mixes upper and lower case.
    ///
    /// Bech32 admits a code written entirely in either case, and the checksum
    /// covers one case at a time — a mixture is not a third spelling of the
    /// same code but a string no checksum can be verified over.
    RecoveryCodeMixedCase,
    /// A Recovery Code's Bech32m checksum does not verify.
    RecoveryCodeChecksumFailed,
    /// A Recovery Code's human-readable part is not the one coffret writes.
    UnknownRecoveryCodePrefix {
        /// The prefix found, lowercased.
        actual: String,
    },
    /// A Recovery Code's data part is not the 66 characters KD-11's 41-byte
    /// payload takes.
    RecoveryCodeLengthMismatch {
        /// How many data characters were found, the checksum excluded.
        actual: usize,
    },
    /// A Recovery Code's two trailing padding bits are not zero.
    NonZeroRecoveryCodePadding,
    /// The version byte in a Recovery Code names a form this build cannot read.
    UnsupportedRecoveryCodeVersion {
        /// The version byte found.
        actual: u8,
    },
    /// The epoch a Recovery Code carries numbers no epoch
    /// (spec: KD-11, FM-13, FM-19).
    ///
    /// The same reading as
    /// [`StoredMasterKeyEpochOutOfRange`](Self::StoredMasterKeyEpochOutOfRange),
    /// in the other carrier of those 8 bytes: 0 and anything past the largest
    /// integer the format admits spell no epoch, so the code carries no pair a
    /// Library could have written. The number travels for the same reason —
    /// it is the format's own arithmetic, and a code's key material is nowhere
    /// near it.
    RecoveryCodeEpochOutOfRange {
        /// The number the epoch bytes spell.
        epoch: u64,
    },
    /// The recorded Argon2id parameters are not ones Argon2id accepts.
    InvalidArgon2Params {
        /// What the Argon2id implementation reported.
        ///
        /// The value and not a rendering of it, so that a caller can read which
        /// parameter was refused and the cause chain reaches it.
        cause: argon2::Error,
    },
    /// Deriving the protection key from the Passphrase failed.
    PassphraseDerivationFailed {
        /// What the Argon2id implementation reported.
        ///
        /// The value and not a rendering of it, so that a caller can read the
        /// kind the implementation named and the cause chain reaches it.
        cause: argon2::Error,
    },
    /// The operating system would not supply random bytes.
    EntropyUnavailable {
        /// What the entropy source reported.
        ///
        /// The value and not a rendering of it, so that a caller can read the
        /// kind the source named and the cause chain reaches it.
        cause: getrandom::Error,
    },
    /// A value in the meta section or a control object is not a valid domain
    /// value.
    Model(coffret_model::Error),
}
