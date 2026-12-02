use std::collections::BTreeSet;

use coffret_device::{EntryPath, Step};

use crate::adds::AddId;
use crate::finding::Finding;
use crate::folder::Folder;
use crate::stopping::Stop;

use super::{Book, FreezeStatus};

/// What one freeze of one folder has come to.
///
/// The server's own state and not the Library's: it is about work in flight on
/// this device, it is gone when the process is, and none of it is ever uploaded.
/// What the Library holds afterwards is the listing's to say, as it is for a
/// sync — this says what a run of the flow did and what it left alone.
///
/// The folder is here, unlike a sync's account of itself, because a freeze is of
/// one folder (spec: PK-17): the Activity panel names the book being brought in, and
/// the retry needs the same name to be offered under.
///
/// How far along the run is *is* here, in [`step`](Self::step), and it is the
/// flow's own answer rather than this server's. A freeze commits one batch — the
/// Packs are built, uploaded and committed together (spec: PK-7, CP-1) — so
/// there is no per-file outcome to report until it is over; what there is, and
/// what a person watching several hundred pages go up needs, is which phase the
/// run is in and how much of that phase is done, which the flow reports through
/// the same port the command line draws its progress line from. The counts below
/// are still `0` until the batch commits, because those are outcomes.
#[derive(Clone, Debug)]
pub struct FreezeRun {
    /// Which run of the freeze this is, counted from the start of this process.
    ///
    /// What a screen tells one run's account of itself from the next's: two
    /// runs that packed the same book are otherwise identical. Stamped on by
    /// [`Freezes`](super::Freezes) rather than carried here from the flow, so a
    /// fresh one is `0` until it is published.
    pub run: u64,
    /// The folder being packed.
    pub folder: Folder,
    /// The files of it the run was asked to pack, or `None` for every file
    /// under it (spec: PK-17).
    ///
    /// Kept on the run rather than only on the queue, because a retry asks for
    /// a run Storage stopped by its folder alone: packing it again packs the
    /// files that drop carried, not whatever else the folder holds. Never on
    /// the wire — the paths are the user's own names, and the browser asks
    /// again by the folder it was shown.
    pub only: Option<BTreeSet<EntryPath>>,
    /// Where the freeze stands, and what stopped it where something did.
    ///
    /// One refusal and not one per file: what stops a freeze is Storage being
    /// unreachable or this device's own catalog or disk refusing, and one batch
    /// either commits or does not.
    pub status: FreezeStatus,
    /// How many Packs the run built, and `0` until it is over.
    pub packs: usize,
    /// How many Entries those Packs hold, and `0` until it is over.
    ///
    /// Beside [`packs`](Self::packs) rather than instead of it, because the two
    /// together are the whole of what a person wanted: their book went up as a
    /// handful of objects rather than as one per page.
    pub entries: usize,
    /// What the run found and did not act on (spec: PK-14, EP-12), and the
    /// Keyring repairs its commit performed (spec: KL-15).
    ///
    /// A run that stopped carries the repairs its commit made before it
    /// failed and nothing else: the replicas it put back stand on Storage
    /// whatever became of the batch.
    pub findings: Vec<Finding>,
    /// How far into the run the flow has got, and `None` before it has said and
    /// once it is over.
    ///
    /// The same [`Step`](coffret_device::Step) the command line renders, from
    /// the same port and meaning the same thing — a phase of the flow, and how
    /// many units of it are done — so that a browser and a terminal watching one
    /// Library cannot disagree about where a run has got to.
    pub step: Option<Step>,
    /// The adds whose files the run packs (spec: LA-34), and none for a
    /// folder somebody asked to have packed.
    pub adds: BTreeSet<AddId>,
    /// Where the run stands with a person's asking it to stop (spec: LA-35).
    pub stop: Stop,
}

impl FreezeRun {
    /// Whether the run finished having packed nothing because a file it
    /// selected would make a path both a file and a folder (spec: EP-6, PK-17).
    ///
    /// A freeze is refused whole, so a finding of that kind on a finished run
    /// says the whole selection is still to pack: once the name is changed,
    /// asking for that selection again is what carries it in.
    pub fn refused(&self) -> bool {
        matches!(self.status, FreezeStatus::Done)
            && self
                .findings
                .iter()
                .any(|finding| finding.surfaced == Some("FileAndFolder"))
    }

    /// Whether this run asked for every file `earlier` asked for: the same
    /// folder, and a selection holding the other's, or none at all.
    pub fn covers(&self, earlier: &FreezeRun) -> bool {
        self.asked().covers(&earlier.asked())
    }

    /// What the run was asked to pack, as a book a second attempt asks for
    /// again: its folder and its selection, without the adds that carried it,
    /// which ended with it.
    pub(super) fn asked(&self) -> Book {
        Book {
            folder: self.folder.clone(),
            only: self.only.clone(),
            adds: Default::default(),
            requested: true,
            withdrawn: false,
        }
    }

    /// A freeze that has been armed and has packed nothing yet.
    pub(crate) fn starting(book: Book) -> Self {
        Self {
            run: 0,
            folder: book.folder,
            only: book.only,
            adds: book.adds,
            stop: Stop::Open,
            status: FreezeStatus::Freezing,
            packs: 0,
            entries: 0,
            findings: Vec::new(),
            step: None,
        }
    }
}
