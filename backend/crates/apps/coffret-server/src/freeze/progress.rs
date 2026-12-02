use std::collections::{BTreeSet, VecDeque};

use crate::adds::AddId;
use crate::displaced::Displaced;
use crate::folder::Folder;
use crate::reported::Reported;

use super::{Book, FreezeRun, FreezeStatus};

/// Everything the server knows about freezing folders, in one value.
///
/// One value rather than three, because the three questions are answered
/// together or not at all: what is being packed, what is to be packed after it,
/// and what the browser is told about it. It lives behind a
/// [`watch`](tokio::sync::watch) channel, so every change to it is made under
/// one lock and every reader — the work route, a case waiting for the work
/// to finish — sees a whole answer rather than half of two.
#[derive(Clone, Debug, Default)]
pub(super) struct Progress {
    /// Whether a worker is running at all.
    ///
    /// Not the same question as [`current`](Self::current): a worker is running
    /// from the moment it is spawned, which is before it has taken its first
    /// folder. Two workers would build two batches out of one folder's files and
    /// race each other into the commit, so what decides whether to spawn one is
    /// this.
    working: bool,
    /// The book the worker is on.
    current: Option<Book>,
    /// The books it takes up after it, oldest first.
    ///
    /// A queue and not a single slot, and not the fill's "latest wins" either. A
    /// freeze commits one batch (spec: PK-7), so a book whose freeze is
    /// superseded half way through is one that was never brought in at all: a
    /// second book waits rather than taking the running one's place, and a third
    /// waits behind it rather than pushing the second off.
    waiting: VecDeque<Book>,
    /// The folders of the books on [`waiting`](Self::waiting) a person asked
    /// to stop and that still hold adds: the run that takes one up undoes
    /// those adds before it reads anything (spec: LA-35, LA-36), so until
    /// then the book waits, saying it is stopping.
    stopping: Vec<Folder>,
    /// The books an ending worker threw away, and that nobody has asked for
    /// since.
    ///
    /// Outside [`on_record`](Self::on_record) because it outlives the run they
    /// were queued behind, exactly as the fill's does: what is discarded is
    /// discarded by one run ending and taken up by a later arming, and an offer
    /// that went away with the run on record would vanish the moment somebody
    /// pressed the button beside it.
    discarded: Vec<Book>,
    /// The runs that stopped and that a later run took the record from, oldest
    /// first.
    ///
    /// Outside [`on_record`](Self::on_record) for the reason
    /// [`discarded`](Self::discarded) is outside it: it outlives the run on record.
    /// A book Storage stopped is a folder of pages sitting outside the Library
    /// whatever the next book does, and [`on_record`](Self::on_record) is
    /// overwritten the moment the queue is taken up — see
    /// [`displace`](Self::displace).
    displaced: Vec<Displaced<FreezeRun>>,
    /// The books of runs refused whole because a file they selected would make
    /// a path both a file and a folder (spec: EP-6), that a later run took the
    /// record from without asking for every file they did.
    ///
    /// Kept for [`again`](Self::again) alone, and never joined into a later
    /// arming as [`kept`](Self::kept) books are: a drop into the same folder
    /// that took the refused selection in would meet the same refusal until
    /// the name is changed, and be refused whole for a file it never carried.
    /// A book leaves this list once a run is armed that asks for every file it
    /// asked for — its second attempt, or one that covers it.
    refused: Vec<Book>,
    /// How many runs this flow has taken up since the process started.
    ///
    /// What a screen tells one book's account of itself from the next's. It is
    /// here rather than in a [`FreezeRun`] because a run is a folder taken
    /// off the queue, and this is the only thing that sees them all; every
    /// run published is stamped with it on the way through.
    runs: u64,
    /// The latest freeze, running or finished — what the work route answers
    /// with.
    pub(super) on_record: Option<FreezeRun>,
}

impl Progress {
    /// Asks for `book` to be packed, and says whether a worker has to be
    /// started for it.
    ///
    /// Asking for what is already being packed changes nothing: a run already
    /// packing every file this asks for would find each of them packed already
    /// (spec: PK-2) at the cost of another walk. A book of a folder that is
    /// already waiting is taken into that one — two drops into one folder
    /// waiting their turn are packed by one run, of both drops' files, rather
    /// than one queued behind the other or one lost.
    pub(super) fn arm(&mut self, book: Book) -> bool {
        self.arming(book, true)
    }

    /// Asks for the book a drop just finished writing to be packed, as a run
    /// of its own wherever a run is already under way (spec: PK-17).
    ///
    /// The one difference from [`arm`](Self::arm), and it is about the run
    /// under way: a drop's book is never taken for it, even where that run
    /// covers every file the drop wrote. That run read the reservations before
    /// the drop stopped receiving, so it spares the drop's reservation rather
    /// than deciding it, and its walk may have gone past pages that landed after
    /// it — the drop's own run is the one that considers every landed page and
    /// decides the reservation. A book of the same folder still waiting is
    /// joined as `arm` joins it: nothing has walked that folder for it yet.
    pub(super) fn arm_dropped(&mut self, book: Book) -> bool {
        self.arming(book, false)
    }

    fn arming(&mut self, mut book: Book, joins_running: bool) -> bool {
        // Whoever is asking for it has taken it up, so it is no longer a book
        // the screen is offering to take up, nor a stopped run it is still
        // holding the offer out for: this arming is that second attempt, and
        // what it makes is the run on record. So it packs what those were asked
        // to pack as well. A drop into a folder whose book stopped would
        // otherwise take the offer to pack that book again off the screen while
        // packing only its own files, and leave the stopped book's pages in the
        // folder with nothing left anywhere that offers to carry them in.
        let folder = book.folder.clone();
        if let Some(kept) = self.kept(&folder) {
            book.join(kept);
        }
        self.discarded.retain(|kept| kept.folder != folder);
        self.displaced.retain(|kept| kept.run.folder != folder);
        self.refused.retain(|kept| !book.covers(kept));
        // Not into a run asked to stop: that run packs nothing, and what a
        // person asks for after pressing Stop is a request of its own.
        if joins_running && self.is_pending(&book) && !self.is_stopping() {
            return false;
        }
        if let Some(waiting) = self
            .waiting
            .iter_mut()
            .find(|waiting| waiting.folder == folder)
        {
            waiting.join(book);
            // What joined it is somebody asking for it again, so it offers a
            // Stop again; the adds stopped before are undone all the same.
            self.stopping.retain(|asked| asked != &folder);
            // The front of the queue is the book the run on record announces
            // until a worker takes it up, so what it announces is what it
            // will pack.
            if self.current.is_none() {
                if let Some(run) = self.on_record.as_mut() {
                    if run.folder == folder && matches!(run.status, FreezeStatus::Freezing) {
                        run.only = self.waiting[0].only.clone();
                        run.adds = self.waiting[0].adds.clone();
                    }
                }
            }
            return false;
        }
        let start = !self.working;
        if start {
            // Nothing is running, so nothing else is writing the run on record: the
            // freeze is announced as armed rather than leaving the last one's
            // outcome standing until the worker gets to it. That matters for
            // exactly one caller — the retry after a freeze Storage stopped,
            // which would otherwise be answered with the failure it is retrying.
            // Numbered as the run it is about to become: nothing is running, so
            // the next `take_next` takes this very folder and counts it.
            self.displace(&folder);
            self.keep_refused(&book);
            self.on_record = Some(self.announce(self.runs + 1, book.clone()));
        }
        self.waiting.push_back(book);
        self.working = true;
        start
    }

    /// What packing `folder` again asks for: every book [`kept`](Self::kept)
    /// for it, or the whole folder where none is.
    ///
    /// The retry is asked for by folder, because a folder is what the browser
    /// was shown, and what it means is the book that stopped — the files that
    /// drop carried, and not the one-file Entries the folder may also hold
    /// (spec: PK-17). Where nothing is kept — a process started since, say —
    /// there is no selection to ask with, and it is the whole folder, as a
    /// retry always was.
    ///
    /// A run refused whole because a file and a folder shared a path
    /// (spec: EP-6) is asked for again the same way, by its own selection, so a
    /// one-file Entry the folder also holds is not drawn into it either. The
    /// file its line asks to rename is then at a path the selection no longer
    /// names: the route that arms the retry adds the folder's files that no
    /// Entry stands at yet, the renamed file among them.
    pub(super) fn again(&self, folder: Folder) -> Book {
        let mut owed = self.kept(&folder);
        for book in self.refused_of(&folder) {
            match owed.as_mut() {
                Some(owed) => owed.join(book),
                None => owed = Some(book),
            }
        }
        owed.unwrap_or_else(|| Book::whole(folder))
    }

    /// Whether a book of `folder` refused whole (spec: EP-6) is still to be
    /// asked for again, which [`again`](Self::again) then asks for.
    pub(super) fn refused(&self, folder: &Folder) -> bool {
        !self.refused_of(folder).is_empty()
    }

    /// The books of `folder` refused whole (spec: EP-6) and still to be
    /// asked for again: the run on record where it is one, and those a later
    /// run took the record from.
    fn refused_of(&self, folder: &Folder) -> Vec<Book> {
        self.on_record
            .iter()
            .filter(|run| run.refused())
            .map(FreezeRun::asked)
            .chain(self.refused.iter().cloned())
            .filter(|book| &book.folder == folder)
            .collect()
    }

    /// Keeps the run on record where it was refused whole (spec: EP-6), now
    /// that `taken` is taking the record from it, unless `taken` asks for
    /// every file it did — see [`refused`](Self::refused).
    fn keep_refused(&mut self, taken: &Book) {
        let Some(run) = self.on_record.as_ref().filter(|run| run.refused()) else {
            return;
        };
        let asked = run.asked();
        if taken.covers(&asked) || self.refused.contains(&asked) {
            return;
        }
        self.refused.push(asked);
    }

    /// Every book of `folder` still owed a pack, as one: the run on record
    /// where it stopped, the stopped runs it took the record from, and the
    /// books a worker that died threw away. Nothing where none is kept.
    ///
    /// A run that finished is not one of them. Its files are packed, and one
    /// that was asked for the whole folder would make whatever arms this
    /// folder next a run of the whole folder too.
    fn kept(&self, folder: &Folder) -> Option<Book> {
        let kept = self
            .on_record
            .iter()
            .filter(|run| matches!(run.status, FreezeStatus::Stopped(_)))
            .chain(self.displaced.iter().map(|kept| &kept.run))
            .filter(|run| &run.folder == folder)
            // What is owed is its files, not its adds, and owed whatever
            // becomes of the adds of a drop that joins it.
            .map(FreezeRun::asked)
            .chain(
                self.discarded
                    .iter()
                    .filter(|book| &book.folder == folder)
                    .cloned(),
            );
        let mut asked: Option<Book> = None;
        for book in kept {
            match asked.as_mut() {
                Some(asked) => asked.join(book),
                None => asked = Some(book),
            }
        }
        asked
    }

    /// The next book to pack, or nothing — in which case the worker is done
    /// and stops.
    pub(super) fn take_next(&mut self) -> Option<Book> {
        match self.waiting.pop_front() {
            Some(book) => {
                self.runs += 1;
                self.stopping.retain(|asked| asked != &book.folder);
                // Announced already, and asked to stop meanwhile: taken up
                // asked (spec: LA-35).
                let asked = self
                    .on_record
                    .as_ref()
                    .is_some_and(|run| run.run == self.runs && run.stop.asked());
                self.current = Some(book.clone());
                self.displace(&book.folder);
                self.keep_refused(&book);
                let mut taken = self.announce(self.runs, book.clone());
                if asked {
                    taken.stop.ask();
                }
                self.on_record = Some(taken);
                Some(book)
            }
            None => {
                self.current = None;
                self.working = false;
                None
            }
        }
    }

    /// Puts back what a worker that ended without taking its leave left set, and
    /// says whether there was anything to put back.
    ///
    /// The way a worker ends is [`take_next`](Self::take_next) finding nothing
    /// waiting, which clears all of this itself. The other way it can end is a
    /// panic in the job, and that ends everything rather than one run: the flag
    /// that says a worker is running is what decides whether to start one, so a
    /// flag nobody clears is a drop that silently packs nothing for the rest of
    /// the process — while the run on record goes on saying `freezing` to a browser
    /// that polls it and a case waits for an end that never comes.
    ///
    /// So it is left where a freeze Storage stopped is left: nothing running, an
    /// run that says so, and a retry from that state that works, because
    /// the next arming starts a worker again. The books that were waiting come
    /// off the queue with it — there is no worker left to take them — and go
    /// onto [`discarded`](Self::discarded) rather than being forgotten, because a
    /// person who queued a second book behind the first is owed the news that it
    /// never started.
    pub(super) fn abandon(&mut self) -> bool {
        if !self.working {
            return false;
        }
        self.working = false;
        self.current = None;
        self.stopping.clear();
        for book in self.waiting.drain(..) {
            match self
                .discarded
                .iter_mut()
                .find(|kept| kept.folder == book.folder)
            {
                Some(kept) => kept.join(book),
                None => self.discarded.push(book),
            }
        }
        if self.is_freezing() {
            if let Some(run) = self.on_record.as_mut() {
                run.status = FreezeStatus::Stopped(Reported::unfinished());
                // A step is where a run that is *running* has got to, and this
                // one is over — which is what `FreezeRun::step` says it
                // means and what the browser is told it means. A run that ends
                // the ordinary way clears it by publishing its own finished
                // value; this one never reached that, so the last phase it
                // reported would stand here as a phase nothing is in any more.
                run.step = None;
            }
        }
        true
    }

    /// Keeps the run on record where it stopped, now that `taken` is taking the
    /// record from it.
    ///
    /// A run that stopped is the one a person still has something to do about:
    /// its pages are sitting in the folder and out of the Library, the folder
    /// itself was never anything but the browser's, and the line naming it is
    /// the only thing on any screen that says so. Left to be overwritten by the
    /// next run, it would be in none of the three lists a browser reads back —
    /// so a reload would draw no row for that folder, offer no way to walk into
    /// it, and make no second attempt at it, with the pages still on the disk.
    /// A second book queued behind the first is enough to reach that, and the
    /// browser queues one whenever somebody drops two books in a session.
    ///
    /// Kept here and not on [`discarded`](Self::discarded), although that list is
    /// read back the same way: what is discarded was thrown away before it was
    /// packed, and a run that ran and was stopped is not that. One word for both
    /// would leave a person unable to tell a book nothing ever started on from a
    /// book that went half way up.
    ///
    /// A run that finished is not kept: its batch committed, the Library names
    /// the folder, and the next run starting is the end of what it had to say.
    /// Neither is one that stopped on the very folder now being taken up — that
    /// is the second attempt at it, and the run it makes says where it is.
    fn displace(&mut self, taken: &Folder) {
        let Some(run) = self.on_record.as_ref() else {
            return;
        };
        let FreezeStatus::Stopped(stopped) = &run.status else {
            return;
        };
        if &run.folder == taken {
            return;
        }
        // One entry per book falls out of this rather than being held here: a
        // run is on record because somebody took its folder up, and taking a
        // folder up is exactly what takes that book off this list.
        self.displaced.push(Displaced {
            run: run.clone(),
            stopped: stopped.clone(),
        });
    }

    /// A freeze of `book` announced as run `run`.
    fn announce(&self, run: u64, book: Book) -> FreezeRun {
        FreezeRun {
            run,
            ..FreezeRun::starting(book)
        }
    }

    /// Which run the one on record is, for stamping a published one with.
    pub(super) fn run(&self) -> u64 {
        self.runs
    }

    /// The books waiting their turn, oldest first — not counting the one the
    /// run on record is already about.
    ///
    /// Arming is synchronous and taking the book off the queue is the worker's
    /// first act, so between the two there is a window where the freeze on
    /// record names a book that is still on this queue. Reported as it stands
    /// there, the panel would draw the book twice: as the run packing it, and
    /// as a book waiting behind that run.
    /// What the run on record names in that window is the front of the queue, which
    /// is what [`current`](Self::current) being empty distinguishes.
    pub(super) fn waiting(&self) -> Vec<Folder> {
        let announced = usize::from(self.current.is_none());
        self.waiting
            .iter()
            .skip(announced)
            .map(|book| book.folder.clone())
            .collect()
    }

    /// Where the book of `folder` stands on [`waiting`](Self::waiting) as
    /// [`waiting`](Self::waiting) reports it: never the front of the queue
    /// while the run on record announces it, which is that run's to stop.
    fn waiting_at(&self, folder: &str) -> Option<usize> {
        let announced = usize::from(self.current.is_none());
        self.waiting
            .iter()
            .enumerate()
            .skip(announced)
            .find(|(_, book)| book.folder.as_str() == folder)
            .map(|(at, _)| at)
    }

    /// The adds the book of `folder` waiting its turn holds, and `None` where
    /// no book of that folder waits.
    pub(super) fn waiting_adds(&self, folder: &str) -> Option<BTreeSet<AddId>> {
        self.waiting_at(folder)
            .map(|at| self.waiting[at].adds.clone())
    }

    /// Takes the book of `folder` off the queue, where it waits holding no
    /// add, and answers with it: a book stopped before its run began, which
    /// nothing has walked and nothing is left to undo for (spec: LA-34).
    pub(super) fn cancel_waiting(&mut self, folder: &str) -> Option<Book> {
        let at = self.waiting_at(folder)?;
        if !self.waiting[at].adds.is_empty() {
            return None;
        }
        self.waiting.remove(at)
    }

    /// Marks the book of `folder` waiting its turn stopped, where it holds
    /// adds, and says whether it did: it stays on the queue for the run that
    /// takes it up to undo those adds under its turn (spec: LA-36), and
    /// nothing else of it is to be packed.
    pub(super) fn stop_waiting(&mut self, folder: &str) -> bool {
        let Some(at) = self.waiting_at(folder) else {
            return false;
        };
        let book = &mut self.waiting[at];
        if book.adds.is_empty() {
            return false;
        }
        book.only = Some(BTreeSet::new());
        book.withdrawn |= book.requested;
        book.requested = false;
        if !self.stopping.contains(&book.folder) {
            self.stopping.push(book.folder.clone());
        }
        true
    }

    /// The folders of the books waiting their turn that a person asked to
    /// stop, whose run has not answered yet.
    pub(super) fn stopping(&self) -> Vec<Folder> {
        self.stopping.clone()
    }

    /// The books an ending worker threw away that nobody has asked for since.
    pub(super) fn discarded(&self) -> Vec<Folder> {
        self.discarded
            .iter()
            .map(|book| book.folder.clone())
            .collect()
    }

    /// The runs that stopped and that a later one took the record from.
    pub(super) fn displaced(&self) -> &[Displaced<FreezeRun>] {
        &self.displaced
    }

    /// Whether nothing is being packed and nothing is waiting.
    pub(super) fn idle(&self) -> bool {
        !self.working
    }

    /// Whether the run under way already packs everything `book` asks for.
    ///
    /// The run has to be under way to count: a freeze that stopped is not a
    /// freeze that is happening, and the retry names the folder that failed —
    /// dropping it as "already being packed" would leave the browser pressing a
    /// button that does nothing. And it has to cover the book, not merely share
    /// its folder: a second drop into the folder being packed carries files the
    /// running scan may already have walked past, so it waits its turn rather
    /// than being taken for the same book.
    fn is_pending(&self, book: &Book) -> bool {
        self.current
            .as_ref()
            .is_some_and(|current| current.covers(book))
            && self.is_freezing()
    }

    /// Takes the request of the book the run on record is of away, as a Stop
    /// on that run's line does: what the book packs for its adds is stopped
    /// through them, and what it packs for a request of its own is stopped
    /// here (spec: LA-36). The book the run announces until a worker takes it
    /// up is the front of the queue.
    pub(super) fn withdraw(&mut self) {
        let book = match self.current.as_mut() {
            Some(current) => Some(current),
            None => {
                let folder = self.on_record.as_ref().map(|run| &run.folder);
                self.waiting
                    .front_mut()
                    .filter(|front| Some(&front.folder) == folder)
            }
        };
        if let Some(book) = book {
            book.withdrawn |= book.requested;
            book.requested = false;
        }
    }

    /// Whether the book the worker is on had a request of its own taken away
    /// by a Stop on its line, and nothing has asked for it since. See
    /// [`Book::withdrawn`].
    pub(super) fn withdrawn(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|current| current.withdrawn && !current.requested)
    }

    /// Whether the book the worker is on is still asked for by something
    /// besides its adds. See [`Book::requested`].
    pub(super) fn requested(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|current| current.requested)
    }

    /// Whether the run on record was asked to stop and has not answered.
    fn is_stopping(&self) -> bool {
        self.on_record.as_ref().is_some_and(|run| run.stop.asked())
    }

    pub(super) fn is_freezing(&self) -> bool {
        self.on_record
            .as_ref()
            .is_some_and(|run| matches!(run.status, FreezeStatus::Freezing))
    }
}

#[cfg(test)]
mod tests {
    use coffret_device::{Phase, Step};

    use super::Progress;
    use crate::folder::Folder;
    use crate::freeze::{Book, FreezeStatus};
    use crate::reported::Reported;

    use crate::entry_paths::entry_path;

    fn folder(path: &str) -> Folder {
        Folder::named(Some(entry_path(path)))
    }

    /// Every file under one folder, as a retry with nothing kept asks.
    fn book(path: &str) -> Book {
        Book::whole(folder(path))
    }

    /// The files one drop wrote.
    fn dropped(paths: &[&str]) -> Book {
        Book::dropped(paths.iter().map(|path| entry_path(*path)).collect())
    }

    /// What the worker does: takes a folder and finishes it.
    fn finishes(progress: &mut Progress, status: FreezeStatus) {
        if let Some(run) = progress.on_record.as_mut() {
            run.status = status;
        }
    }

    /// What Storage, or anything else that stops a run, does: stops it, saying
    /// why.
    fn stops(progress: &mut Progress) {
        finishes(progress, FreezeStatus::Stopped(Reported::unfinished()));
    }

    /// What the flow does while the run is under way: says where it has got to.
    fn reports(progress: &mut Progress, step: Step) {
        if let Some(run) = progress.on_record.as_mut() {
            run.step = Some(step);
        }
    }

    // LA-36: a folder asked for while the run of it is asked to stop is a
    // request of its own, which that run will not pack, so it waits its turn
    // rather than being taken into the run; and a Stop on the line takes the
    // run's own request away, where a stop of its adds alone leaves it.
    #[test]
    fn a_folder_asked_for_while_its_run_is_stopping_waits_its_own_turn() {
        let mut progress = Progress::default();
        let mut first = dropped(&["books/vol-1/a.png"]);
        first.join(book("books/vol-1"));
        progress.arm(first);
        progress.take_next();
        assert!(progress.requested(), "the joined request stands");
        assert!(!progress.arm(book("books/vol-1")), "taken into the run");
        assert_eq!(progress.waiting(), Vec::<Folder>::new());

        if let Some(run) = progress.on_record.as_mut() {
            run.stop.ask();
        }
        progress.withdraw();
        assert!(!progress.requested(), "a Stop on the line takes it away");
        assert!(progress.withdrawn(), "and says it did, for the log");
        progress.arm(book("books/vol-1"));
        assert_eq!(progress.waiting(), vec![folder("books/vol-1")]);
    }

    // The failure two books in one session is enough to reach. `run::freeze`
    // returns normally when Storage stops it, so the worker goes round its loop
    // and takes the next book off the queue — and the book that stopped is in a
    // folder the browser made, which the Library has never heard of. Overwritten,
    // it would be in none of the lists a page reads back: its pages would sit on
    // the disk with no row in the tree, no way to walk in, and no second attempt.
    #[test]
    fn a_book_storage_stopped_is_kept_once_the_next_one_starts() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();
        stops(&mut progress);
        progress.arm(book("books/vol-2"));

        assert_eq!(progress.take_next(), Some(book("books/vol-2")));
        assert_eq!(
            progress
                .displaced()
                .iter()
                .map(|kept| (kept.run.run, kept.run.folder.clone(), kept.stopped.clone()))
                .collect::<Vec<_>>(),
            [(1, folder("books/vol-1"), Reported::unfinished())],
            "the book that stopped is still named, and as the run it was",
        );
        assert_eq!(
            progress.on_record.as_ref().map(|run| run.status.clone()),
            Some(FreezeStatus::Freezing),
            "while the run on record is the one being packed now",
        );
    }

    // The same loss by the other road: the worker found nothing waiting and
    // stopped, and what takes the record from the stopped run is the next drop
    // rather than the next turn of the loop.
    #[test]
    fn a_book_storage_stopped_is_kept_when_a_later_drop_arms_another() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();
        stops(&mut progress);
        assert_eq!(progress.take_next(), None, "the worker leaves");

        assert!(progress.arm(book("books/vol-2")), "and another starts");
        assert_eq!(
            progress
                .displaced()
                .iter()
                .map(|kept| kept.run.folder.clone())
                .collect::<Vec<_>>(),
            [folder("books/vol-1")],
        );
    }

    // And the second attempt at the very book that stopped is not that. It is
    // the same book, so the run it makes is the one to watch and a line about
    // the failure beside it would be the bar saying the book is both packing
    // and not packed.
    #[test]
    fn packing_the_stopped_book_again_leaves_nothing_beside_the_run_it_makes() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();
        stops(&mut progress);
        progress.take_next();

        assert!(progress.arm(book("books/vol-1")));
        assert!(progress.displaced().is_empty());
        progress.take_next();
        assert!(progress.displaced().is_empty());
        assert_eq!(
            progress.on_record.as_ref().map(|run| run.status.clone()),
            Some(FreezeStatus::Freezing),
        );
    }

    // A book that committed has nothing owing: the Library names its folder, and
    // the next book starting is the end of what it had to say.
    #[test]
    fn a_book_that_committed_is_not_kept_when_the_next_one_starts() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();
        finishes(&mut progress, FreezeStatus::Done);
        progress.arm(book("books/vol-2"));
        progress.take_next();

        assert!(progress.displaced().is_empty());
    }

    // One Storage outage stops every book queued behind the first, and each of
    // them is a folder of pages outside the Library. Reported one at a time, all
    // but the last would go unsaid.
    #[test]
    fn every_book_a_stopped_run_left_behind_is_named() {
        let mut progress = Progress::default();
        for path in ["books/vol-1", "books/vol-2", "books/vol-3"] {
            progress.arm(book(path));
        }
        for _ in 0..3 {
            progress.take_next();
            stops(&mut progress);
        }

        assert_eq!(
            progress
                .displaced()
                .iter()
                .map(|kept| kept.run.folder.clone())
                .collect::<Vec<_>>(),
            [folder("books/vol-1"), folder("books/vol-2")],
            "the two the record was taken from, with the third still on it",
        );
    }

    // Taking one of them up again is what ends its notice, exactly as it is for
    // a book the queue lost.
    #[test]
    fn asking_for_a_kept_book_again_takes_it_off_the_list() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();
        stops(&mut progress);
        progress.arm(book("books/vol-2"));
        progress.take_next();

        progress.arm(book("books/vol-1"));
        assert!(progress.displaced().is_empty());
    }

    #[test]
    fn the_first_arming_starts_a_worker_and_the_second_does_not() {
        let mut progress = Progress::default();
        assert!(progress.arm(book("books/vol-1")));
        assert!(!progress.arm(book("books/vol-2")));
    }

    // The rule the whole module turns on, and the one that separates it from the
    // fill: a book that is being packed is finished before the next one starts,
    // because a freeze commits one batch and a book abandoned half way through
    // it is one that was never brought in at all.
    #[test]
    fn a_second_book_waits_rather_than_taking_the_first_ones_place() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        assert_eq!(progress.take_next(), Some(book("books/vol-1")));

        progress.arm(book("books/vol-2"));
        assert_eq!(progress.take_next(), Some(book("books/vol-2")));
        assert_eq!(progress.take_next(), None);
        assert!(progress.idle());
    }

    // A second drop into the folder being packed is the same book, and a second
    // run over it would walk it again to find every file already packed
    // (spec: PK-2).
    #[test]
    fn asking_again_for_the_book_being_packed_queues_nothing() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();

        assert!(!progress.arm(book("books/vol-1")));
        assert_eq!(
            progress.take_next(),
            None,
            "nothing was queued behind the run it is already doing",
        );
    }

    #[test]
    fn a_folder_already_waiting_is_not_queued_twice() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();

        progress.arm(book("books/vol-2"));
        progress.arm(book("books/vol-2"));
        assert_eq!(progress.take_next(), Some(book("books/vol-2")));
        assert_eq!(progress.take_next(), None);
    }

    // A freeze that stopped is not a freeze that is running: the retry after a
    // Storage error names the folder that failed, and dropping it as "already
    // being packed" would leave the browser pressing a button that does nothing.
    #[test]
    fn the_folder_a_stopped_freeze_was_on_can_be_armed_again() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();
        stops(&mut progress);

        assert!(!progress.arm(book("books/vol-1")), "a worker is still on");
        assert_eq!(
            progress.take_next(),
            Some(book("books/vol-1")),
            "the retry is armed rather than dropped",
        );
    }

    // A worker that ended any other way than by finding nothing waiting
    // panicked, and everything it left set has to be put back: a flag nobody
    // clears is a worker no drop ever starts again, and a run left
    // freezing is one a browser follows for the rest of the process's life.
    #[test]
    fn a_worker_that_ends_without_taking_its_leave_leaves_nothing_running() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();
        reports(&mut progress, Step::new(Phase::Packing, 2, 5));

        assert!(progress.abandon());
        assert!(progress.idle());
        let run = progress
            .on_record
            .as_ref()
            .expect("a freeze that was armed is on record");
        assert_eq!(
            run.status,
            FreezeStatus::Stopped(Reported::unfinished()),
            "the browser is told what became of it, and is offered the retry",
        );
        assert!(
            run.step.is_none(),
            "a run that is over is in no phase, whichever way it ended",
        );
        assert!(
            progress.arm(book("books/vol-1")),
            "the folder can be taken up again, and starts a worker",
        );
    }

    // And the book that was waiting behind it is named rather than thrown away
    // in silence, for the reason the fill's queued folder is: the line and the
    // retry both belong to the run that died, so the second book would be lost
    // with nothing on the screen having mentioned it.
    #[test]
    fn a_book_waiting_behind_a_worker_that_left_is_named_rather_than_forgotten() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();
        progress.arm(book("books/vol-2"));

        progress.abandon();

        assert!(
            progress.waiting().is_empty(),
            "there is no worker to take it"
        );
        assert_eq!(progress.discarded(), [folder("books/vol-2")]);

        progress.arm(book("books/vol-2"));
        assert!(
            progress.discarded().is_empty(),
            "and asking for it again is what answers the offer",
        );
    }

    // What a browser is told about a queue at all: the books waiting, in the
    // order they will be packed in. A person who dropped the second one is owed
    // the news that theirs is queued, which a count of one cannot give them.
    #[test]
    fn the_books_waiting_are_named_in_the_order_they_will_be_packed() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        assert!(
            progress.waiting().is_empty(),
            "the book the announced freeze is about is not also waiting behind itself",
        );
        progress.take_next();
        progress.arm(book("books/vol-2"));
        progress.arm(book("books/vol-3"));

        assert_eq!(
            progress.waiting(),
            [folder("books/vol-2"), folder("books/vol-3")],
        );

        progress.take_next();
        assert_eq!(progress.waiting(), [folder("books/vol-3")]);
    }

    // What tells one book's account of itself from the next's.
    #[test]
    fn each_book_taken_up_is_a_run_of_its_own() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        assert_eq!(
            progress
                .on_record
                .as_ref()
                .expect("an armed freeze is announced")
                .run,
            1,
        );

        progress.take_next();
        assert_eq!(progress.run(), 1);
        progress.arm(book("books/vol-2"));
        progress.take_next();
        assert_eq!(progress.run(), 2);
    }

    // The ordinary ending puts itself back, so there is nothing here to undo —
    // least of all the outcome the run came to.
    #[test]
    fn a_worker_that_took_its_leave_leaves_what_it_finished_alone() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();
        finishes(&mut progress, FreezeStatus::Done);
        progress.take_next();

        assert!(!progress.abandon());
        assert_eq!(
            progress
                .on_record
                .as_ref()
                .expect("the freeze that ran is on record")
                .status,
            FreezeStatus::Done,
        );
    }

    // PK-17: a second drop into the folder being packed carries files the
    // running scan may already have walked past, so it is not taken for the
    // same book: it waits its turn, and is packed by a run of its own.
    #[test]
    fn a_second_drop_into_the_folder_being_packed_waits_its_turn() {
        let mut progress = Progress::default();
        progress.arm(dropped(&["books/vol-1/a.png"]));
        progress.take_next();

        assert!(
            !progress.arm(dropped(&["books/vol-1/a.png"])),
            "the same files again are the run already under way",
        );
        progress.arm(dropped(&["books/vol-1/b.png"]));
        assert_eq!(
            progress.take_next(),
            Some(dropped(&["books/vol-1/b.png"])),
            "new files are a run of their own",
        );
    }

    // PK-17: a drop's own book is never taken for the run under way, even one
    // of its whole folder. That run spares the drop's reservation, which was
    // live when it read the reservations, and may have walked past pages that
    // landed after: the drop's own run is what packs them and releases it.
    #[test]
    fn a_drop_does_not_join_the_run_under_way_even_where_it_covers_it() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();

        assert!(
            !progress.arm(book("books/vol-1")),
            "the whole folder asked for again is the run under way",
        );
        assert!(
            !progress.arm_dropped(dropped(&["books/vol-1/a.png"])),
            "a worker is already running",
        );
        assert_eq!(progress.waiting(), [folder("books/vol-1")]);
        assert_eq!(
            progress.take_next(),
            Some(dropped(&["books/vol-1/a.png"])),
            "the drop is a run of its own",
        );
    }

    // Two drops into one folder waiting behind another book are packed by one
    // run of both drops' files rather than the second being dropped.
    #[test]
    fn two_drops_into_one_waiting_folder_are_packed_together() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-0"));
        progress.take_next();
        progress.arm(dropped(&["books/vol-1/a.png"]));
        progress.arm(dropped(&["books/vol-1/b.png"]));

        assert_eq!(progress.waiting(), [folder("books/vol-1")]);
        assert_eq!(
            progress.take_next(),
            Some(dropped(&["books/vol-1/a.png", "books/vol-1/b.png"])),
        );
    }

    // The retry is asked for by folder, and packs again the files the stopped
    // run was asked to — not every one-file Entry the folder also holds.
    #[test]
    fn packing_a_stopped_book_again_asks_for_the_files_it_was_asked_to_pack() {
        let mut progress = Progress::default();
        let first = dropped(&["books/vol-1/a.png", "books/vol-1/b.png"]);
        progress.arm(first.clone());
        progress.take_next();
        stops(&mut progress);
        progress.arm(book("books/vol-2"));
        progress.take_next();
        stops(&mut progress);

        assert_eq!(
            progress.again(folder("books/vol-1")),
            Book {
                requested: true,
                ..first
            },
            "asked for by the retry and not by the drop's adds, which ended",
        );
        assert_eq!(
            progress.again(folder("books/vol-2")),
            book("books/vol-2"),
            "and the run on record is read as well",
        );
        assert_eq!(
            progress.again(folder("books/vol-3")),
            book("books/vol-3"),
            "a folder nothing is kept for is asked for whole, as a retry was",
        );
    }

    /// What the flow does with a book a file and a folder at one path refused:
    /// finishes it, packing nothing, with the finding that says so
    /// (spec: EP-6).
    fn refuses(progress: &mut Progress) {
        if let Some(run) = progress.on_record.as_mut() {
            run.status = FreezeStatus::Done;
            run.findings.push(crate::finding::Finding {
                path: Some(format!("{}/notes", run.folder.as_str())),
                message: "nothing was packed".to_owned(),
                reason: "surfaced",
                surfaced: Some("FileAndFolder"),
            });
        }
    }

    // PK-17: packing a refused book again asks for the files the drop carried,
    // not the folder: a one-file Entry beside them is not drawn into it — and
    // a drop of other files into the folder meanwhile neither takes the
    // refused selection in, which would be refused again for a file it never
    // carried, nor takes the offer away. The second attempt itself does.
    #[test]
    fn packing_a_refused_book_again_asks_for_its_own_selection() {
        let mut progress = Progress::default();
        let first = dropped(&["books/vol-1/a.png", "books/vol-1/notes"]);
        progress.arm(first.clone());
        progress.take_next();
        refuses(&mut progress);
        let asked = Book {
            requested: true,
            ..first
        };
        assert_eq!(
            progress.again(folder("books/vol-1")),
            asked,
            "asked for by its selection while it is the run on record",
        );

        let other = dropped(&["books/vol-1/b.png"]);
        progress.arm(other.clone());
        assert_eq!(
            progress.take_next(),
            Some(other),
            "the drop packs its own files alone",
        );
        finishes(&mut progress, FreezeStatus::Done);
        assert_eq!(
            progress.again(folder("books/vol-1")),
            asked,
            "and the refused book is still asked for by its selection",
        );

        let again = progress.again(folder("books/vol-1"));
        progress.arm(again);
        progress.take_next();
        finishes(&mut progress, FreezeStatus::Done);
        assert_eq!(
            progress.again(folder("books/vol-1")),
            book("books/vol-1"),
            "the second attempt packed it, so nothing is owed",
        );
    }

    // A drop into a folder whose book stopped takes the offer to pack that book
    // again off the screen, so the run it makes packs the stopped book's files
    // too rather than leaving them with nothing offering to carry them in.
    #[test]
    fn a_drop_into_a_folder_whose_book_stopped_packs_that_book_as_well() {
        let mut progress = Progress::default();
        progress.arm(dropped(&["books/vol-1/a.png"]));
        progress.take_next();
        stops(&mut progress);
        progress.arm(book("books/vol-2"));
        progress.take_next();
        progress.take_next();

        progress.arm(dropped(&["books/vol-1/b.png"]));
        assert!(progress.displaced().is_empty());
        assert_eq!(
            progress.take_next(),
            Some(Book {
                requested: true,
                ..dropped(&["books/vol-1/a.png", "books/vol-1/b.png"])
            }),
            "the stopped book is owed whatever becomes of the drop",
        );
    }

    // A run that finished is owed nothing: a drop after a whole-folder retry
    // that committed is still exactly the files it wrote.
    #[test]
    fn a_drop_after_a_run_that_finished_packs_only_what_it_wrote() {
        let mut progress = Progress::default();
        progress.arm(book("books/vol-1"));
        progress.take_next();
        finishes(&mut progress, FreezeStatus::Done);
        progress.take_next();

        progress.arm(dropped(&["books/vol-1/b.png"]));
        assert_eq!(progress.take_next(), Some(dropped(&["books/vol-1/b.png"])));
    }
}
