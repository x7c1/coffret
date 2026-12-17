use coffret_model::ContainerId;

use crate::commit::{CommitOutcome, ShortKeyring};
use crate::freeze::file_and_folder::FileAndFolder;
use crate::freeze::frozen_pack::FrozenPack;
use crate::freeze::lapsed::Lapsed;
use crate::freeze::not_frozen::NotFrozen;
use crate::sync::Settled;
use crate::unavailable_root::UnavailableRoot;

/// What one freeze built, absorbed, and left alone.
///
/// Two halves, and the second is the one that matters most. [`commit`] says what
/// became of the Library, and a run that selected nothing carries `None` there
/// rather than an empty commit — a Journal record for a batch that changes
/// nothing is a commit slot consumed for nothing (spec: CP-1). [`surfaced`]
/// says what the run could not absorb and why, and it is not an afterthought:
/// a scan selecting freeze candidates has to surface every file that needs an
/// update, so a caller reads this list rather than assuming that a successful
/// freeze means every local file is packed and current (spec: PK-14).
/// [`unavailable`] carries the same obligation for a whole mapping rather than
/// for one file.
///
/// [`commit`]: Self::commit
/// [`surfaced`]: Self::surfaced
/// [`unavailable`]: Self::unavailable
#[derive(Debug)]
pub struct FreezeOutcome {
    /// The Packs this run built and committed, in the order it built them —
    /// which is the Entry Path order of the Entries they hold (spec: PK-3).
    pub packs: Vec<FrozenPack>,
    /// The one-file Containers those Packs absorbed, which the batch removed
    /// (spec: PK-7, CP-14).
    ///
    /// A newly imported file has no removal, and an existing Pack never appears
    /// here: a freeze neither reads nor rewrites one (spec: PK-1, PK-2).
    pub absorbed: Vec<ContainerId>,
    /// How many of the local files this run considered were already held by a
    /// Pack whose Entry the file still matches — the files within this device's
    /// scope (spec: EP-10) and under the folder the request named (spec: PK-17).
    ///
    /// Nothing to do, and nothing wrong: `freeze` persists no folder state, so a
    /// second run over the same folder simply finds every file already packed
    /// (spec: PK-2).
    pub packed_already: usize,
    /// How many mappings this device holds, whatever the run walked through
    /// them (spec: EP-9).
    ///
    /// Zero is the one value worth reading on its own, and it is a fact about
    /// the device rather than about the folders: a mapping is what puts a local
    /// file inside the Library at all, so a device that has recorded none has
    /// nothing to pack and every count above is zero for that reason and no
    /// other. It is not a finding — nothing has gone wrong, and the run did
    /// what it was asked — but a caller that reported the counts alone would
    /// say "everything is already packed" to somebody whose files the Library
    /// has never heard of.
    pub mappings: usize,
    /// What the run found and could not absorb (spec: PK-14).
    pub surfaced: Vec<NotFrozen>,
    /// The files that refused the whole run, each because adding it would
    /// make a path both a file and a folder, in Entry Path order (spec: EP-6).
    ///
    /// Where there is any, the run packed nothing and committed nothing:
    /// [`packs`](Self::packs) and [`absorbed`](Self::absorbed) are empty,
    /// [`commit`](Self::commit) is `None`, and no reservation was released
    /// (spec: PK-17); [`FileAndFolder`] says why. Read the way
    /// [`surfaced`](Self::surfaced) is: a person is owed the news that nothing
    /// was frozen, which file stands in the way, and what to rename.
    pub file_and_folder: Vec<FileAndFolder>,
    /// The mappings whose local roots the device could not vouch for
    /// (spec: EP-12).
    ///
    /// A freeze infers no deletion, so the only harm an unavailable root does it
    /// is silence — and silence is the one outcome PK-14 forbids, which is why
    /// the mapping is reported rather than the run refused. It matters here
    /// because a run that packed nothing because a disk is unplugged is
    /// otherwise indistinguishable from the ordinary second run over an
    /// already-packed folder: same empty [`packs`](Self::packs), same empty
    /// [`absorbed`](Self::absorbed), same `None` [`commit`](Self::commit). This
    /// field is what tells the two apart. Nothing else about the run changes: an
    /// unavailable root contributes no candidate, so it can neither absorb nor
    /// remove anything.
    ///
    /// Unlike every other field here, this one is not bounded by the folder the
    /// request named (spec: PK-17): it names every mapping the device holds whose
    /// root it could not vouch for, including one standing for a subtree
    /// outside that folder. The prefix bounds which *files* a run considers, and
    /// a root it could not open is not a file it passed over — a run narrowed to
    /// one folder still says which of the device's roots were not there to walk.
    pub unavailable: Vec<UnavailableRoot>,
    /// What this run made of the pending rows an interrupted run left behind,
    /// settled before the scan exactly as a sync settles them (spec: OC-2,
    /// OC-3, OC-7, OC-9).
    pub settled: Vec<Settled>,
    /// How many reservations this run released: the ones its commit packs and
    /// the ones none of whose paths was eligible any more (spec: PK-17).
    pub released: usize,
    /// The reserved files of every reservation this run released without
    /// packing any of them, and why each was not packed (spec: PK-17).
    ///
    /// Read the way [`surfaced`](Self::surfaced) is: a person who dropped a book
    /// to be packed is owed the news that it was not, and why.
    pub lapsed: Vec<Lapsed>,
    /// What the commit did, or `None` when the run had nothing to commit.
    pub commit: Option<CommitOutcome>,
    /// The committed Keyring set the run's check before its scan found a
    /// position of not valid, where nothing later in the run spoke for it
    /// (spec: KL-5, KL-11, KL-15).
    ///
    /// A run that committed examined that set and said what it found and put
    /// back — the repair is on [`commit`](Self::commit) — so this is `None`
    /// there. A run that committed nothing reached no examination, and this is
    /// the only place its caller hears of the set — degraded where a loss is
    /// established, and otherwise not known to be (see
    /// [`ShortKeyring::established`]). Nothing about the run is undone by
    /// it, and the next run that commits repairs the set first
    /// (spec: KL-13, KL-16).
    pub short: Option<ShortKeyring>,
}

impl FreezeOutcome {
    /// How many Entries the run packed.
    pub fn frozen_entries(&self) -> usize {
        self.packs.iter().map(|pack| pack.entries).sum()
    }
}
