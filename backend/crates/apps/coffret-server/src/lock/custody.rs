use std::sync::{Arc, PoisonError, RwLock};

use coffret_device::OpenLibrary;

use super::LockCause;

/// Where the unlocked Library is kept, and the one thing that can be emptied —
/// and filled again.
///
/// One cell rather than a field per thing a key reaches. What the Passphrase
/// produced is an [`OpenLibrary`], the keys are inside it, and putting the whole
/// of it here means there is exactly one place a lock has to act on — and
/// nowhere for a second reference to the keys to be left behind when it does.
///
/// Handed out as an `Arc` and never as a borrow. A borrow would have to be held
/// for as long as the work using it, which is the whole span of a request, and
/// a lock would then either wait for every reader or tear one in half. A handle
/// costs one atomic increment and lets the two happen at once: the lock takes
/// the cell's own reference away, the work that already has one finishes, and
/// the keys are wiped by the last handle to go (spec: DK-7).
pub(crate) struct Custody {
    cell: RwLock<Cell>,
}

/// What the cell holds: the open Library, or — once it is emptied — why it
/// was, where that is known.
///
/// One value behind one lock, so the state and the reason for it move
/// together: nothing reading the cell sees a Library open beside a reason for
/// its being locked, or a locked Library without the reason it was locked for
/// (spec: DK-4).
struct Cell {
    /// The open Library, and `None` once it is locked.
    library: Option<Arc<OpenLibrary>>,
    /// Why it was locked, while it is, and `None` while it is open or where
    /// whatever locked it did not say.
    locked_by: Option<LockCause>,
}

impl Custody {
    /// Holds a Library the Passphrase has just opened (spec: DK-1).
    pub(crate) fn holding(library: OpenLibrary) -> Self {
        Self {
            cell: RwLock::new(Cell {
                library: Some(Arc::new(library)),
                locked_by: None,
            }),
        }
    }

    /// A handle on the open Library, and nothing at all once it is locked.
    pub(crate) fn unlocked(&self) -> Option<Arc<OpenLibrary>> {
        self.read().library.clone()
    }

    /// Whether it still holds one, which is the whole of the state
    /// (spec: DK-1).
    ///
    /// Apart from [`unlocked`](Self::unlocked) because it is a different
    /// question and must stay a different one: this hands nothing out, so a
    /// caller with no work to do — one that only says which of the two states
    /// the device is in — neither keeps the keys alive for the length of its
    /// answer nor is counted as somebody wanting the Library (spec: DK-4).
    pub(crate) fn holds(&self) -> bool {
        self.read().library.is_some()
    }

    /// Why it is locked, where the lock said why, and `None` while it is open
    /// or where the cause is not known (spec: DK-4).
    ///
    /// Hands nothing out and takes no handle, for the reason
    /// [`holds`](Self::holds) takes none: asking why is not wanting the
    /// Library.
    pub(crate) fn locked_by(&self) -> Option<LockCause> {
        let cell = self.read();
        match cell.library {
            Some(_) => None,
            None => cell.locked_by,
        }
    }

    /// Empties it, which is the lock (spec: DK-1, DK-4), keeping `cause` as
    /// why — or no reason at all, where whatever locked it cannot say.
    ///
    /// It has taken effect when this returns: the cell is empty before the
    /// guard is let go, so nothing that asks after this point is handed a key.
    /// What was taken is dropped outside the guard, because dropping it runs
    /// every gateway's own teardown and none of that belongs inside a lock this
    /// narrow.
    pub(crate) fn lock(&self, cause: Option<LockCause>) {
        let taken = {
            let mut cell = self.cell.write().unwrap_or_else(PoisonError::into_inner);
            // A lock landing on a Library already locked keeps the reason the
            // first one gave: the second found nothing to take, so it is not
            // why the Library is locked.
            if cell.library.is_some() {
                cell.locked_by = cause;
            }
            cell.library.take()
        };
        drop(taken);
    }

    /// Fills the emptied cell again with a Library the Passphrase has just
    /// reopened, which is the unlock (spec: DK-1). Whether it took it.
    ///
    /// Refused rather than replaced where the cell is not empty. Two unlocks can
    /// be under way at once — the explorer asked and the tray was chosen, or a
    /// button pressed twice — and each of them derives keys of its own; the
    /// first to arrive is the unlock, and every later one finds the Library
    /// already open and is dropped here, so its keys are wiped as soon as this
    /// returns (spec: DK-7). Replacing would come to the same keys by a longer
    /// road: a handle taken on the first set keeps it alive until that work
    /// finishes, and for that stretch the process would hold two sets for one
    /// Library instead of one.
    ///
    /// What is refused is dropped outside the guard, for the reason
    /// [`lock`](Self::lock) drops what it takes there.
    pub(crate) fn unlock(&self, library: OpenLibrary) -> bool {
        let mut cell = self.cell.write().unwrap_or_else(PoisonError::into_inner);
        if cell.library.is_some() {
            drop(cell);
            drop(library);
            return false;
        }
        cell.library = Some(Arc::new(library));
        cell.locked_by = None;
        true
    }

    /// The cell, whatever a guard was left holding.
    ///
    /// A lock is poisoned by a panic under its own guard and by nothing else,
    /// and nothing inside any of these can panic — a clone of an `Arc`, a
    /// `take`, and a write of a value into the cell. So this is a state that
    /// cannot be reached rather than one that is handled, and recovering
    /// rather than unwrapping is how that is said: what is behind the lock is
    /// a whole value either way, and a server that refused to read its own
    /// cell ever again would answer nothing and could not even be locked.
    fn read(&self) -> std::sync::RwLockReadGuard<'_, Cell> {
        self.cell.read().unwrap_or_else(PoisonError::into_inner)
    }
}
