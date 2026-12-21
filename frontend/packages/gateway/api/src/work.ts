import findingReasons from './finding-reasons.json';
import type { PlacementReason, Refused, SurfacedFinding } from './refusal';
import { refusedOf, surfacedOf } from './refusal';
import type { Refreshed } from './refresh';
import { apiUrl, askedForJson } from './request';

/** Where a fill of one folder stands. */
export type FillStatus =
  /** Armed, or walking the folder. */
  | 'filling'
  /** Every file it set out to bring over is here or accounted for. */
  | 'done'
  /** It stopped short, and `stopped` says what stopped it. */
  | 'stopped'
  /** A fetch landed in another folder and the fill followed it there. */
  | 'superseded'
  /** A person stopped it; what it had placed stays, each file whole. */
  | 'cancelled';

/** One Entry a fill did not bring over, and what it found instead. */
export interface DeclinedEntry extends Refused {
  path: string;
}

/**
 * A run that stopped, and what stopped it.
 *
 * The two fields travel together or not at all: a run whose status says it
 * stopped always says what stopped it, and a run that did not stop carries no
 * refusal. So a screen reading the sentence off a stopped run has one to read,
 * and never has to make one up.
 */
export interface Stopped {
  status: 'stopped';
  /** What stopped the run. */
  stopped: Refused;
}

/** A run in any state but stopped, which carries no refusal. */
export interface NotStopped<Status extends string> {
  status: Status;
  stopped: null;
}

/** A run's status and its refusal, in the only pairs they come in. */
type Standing<Status extends string> = NotStopped<Exclude<Status, 'stopped'>> | Stopped;

/**
 * What a running run's line offers about stopping it (spec: LA-34):
 * `offered` where a Stop is drawn for it, `asked` where one was pressed and
 * the run has not answered yet, and `committing` where it has begun
 * committing and so takes no stop. `null` where the run is not running, or is
 * not one a person can stop — a sync carrying no add.
 */
export type StopOffer = 'offered' | 'asked' | 'committing';

/**
 * Which phase of a flow a run is in.
 *
 * The whole set is named here for the reason every other union in this package
 * is: a caller writes a branch per phase, and one it has never heard of is one
 * it falls off the end of.
 *
 * They are the use case layer's own phases rather than this client's reading of
 * them — the same ones the command line draws its progress line from — so a
 * browser and a terminal watching one run cannot call it two different things.
 */
export type Phase =
  /** Bringing this device's catalog up to the Library's head. */
  | 'catching_up'
  /** Settling the pending rows an interrupted run left behind. */
  | 'settling'
  /** Reading this device's mapped folders and deciding what the run will do. */
  | 'scanning'
  /** Encoding local files into Containers on this device. */
  | 'packing'
  /** Sending encoded Containers to Storage. */
  | 'uploading'
  /**
   * Making the batch the Library's next committed state, once what it adds is
   * on Storage. Counted in the objects the commit stores: each replica of the
   * candidate Keyring, then the head — four under the usual three replicas. A
   * commit that loses its slot to another device starts its count again.
   */
  | 'committing'
  /**
   * Removing this device's own copies of what a deletion has just committed
   * out of the Library. It cannot count its work, so its `total` is `null`.
   */
  | 'removing_copies'
  /** Reading Containers back from Storage and placing the files in them. */
  | 'fetching';

/**
 * How far into one phase a run has got.
 *
 * A count of things done out of things to do: what a person watching a
 * transfer wants to know is whether it is moving and roughly how much is left.
 * The upload also counts bytes, because its unit can be a Pack of tens of
 * megabytes, and a book that is one Pack reads `0/1` for as long as it takes to
 * send.
 */
export interface Step {
  phase: Phase;
  /** How many units of that phase have finished. */
  done: number;
  /**
   * How many there are in all, and `null` where the phase cannot say.
   *
   * Not the same state as `0`, and they must not be shown alike: a phase that
   * cannot count its work is exactly the phase that goes quiet for minutes, and
   * what a screen shows for it is the phase's name without numbers.
   */
  total: number | null;
  /**
   * How many bytes of the phase Storage has taken, out of how many it sends,
   * and `null` for a phase that does not count them — every phase but
   * `uploading`.
   *
   * Of the whole phase rather than of the unit in flight, so it reads beside
   * `done` without saying which unit it is about. It can go back where a put
   * that failed is tried again, since that sends its object from the start.
   */
  bytes: ByteCount | null;
}

/** How many bytes of a phase have gone, out of how many it sends. */
export interface ByteCount {
  done: number;
  total: number;
}

/** What one fill came to, whether it is on record or was displaced. */
interface FillOfItsOwn {
  /**
   * Which run of the fill this is, counted from the start of the server.
   *
   * What tells one run's account of itself from the next's: nothing else here
   * distinguishes two runs that came to the same thing.
   */
  run: number;
  /** The folder being brought over; the Library root is the empty string. */
  folder: string;
  /**
   * How many of the folder's files the fill set out to bring over, and `0`
   * until it has read the folder's listing.
   */
  total: number;
  /** How many of them are on this device now. */
  done: number;
  /** The Entries it declined, each with what opening it would have said. */
  declined: DeclinedEntry[];
  /**
   * What it found and did not act on: what its reads found of the Library's
   * committed Keyring, said once however many Entries met it. None of it stops
   * the run, and none of it is about one row — the files still open.
   */
  findings: Finding[];
}

/** The fill's queue, which is the flow's rather than any one run's. */
interface FillQueue {
  /**
   * What the run on record's line offers about stopping it. The run on
   * record's alone: a displaced run is over.
   */
  stop: StopOffer | null;
  /**
   * The folders asked for by name that are waiting their turn behind this one,
   * oldest first.
   *
   * The names and not a count, for the reason a freeze's queue carries names: a
   * person who pressed a button wants to know that theirs is coming. A folder
   * asked for by name waits its turn rather than superseding the fill in
   * progress, and between the press and the run this is the only thing said
   * about it — the line names the folder being brought over, and the button
   * that named this one goes away as the queue takes it.
   */
  waiting: string[];
  /**
   * The folders that were queued behind a fill and thrown away when the work
   * ended without an answer, and that nobody has taken up since.
   *
   * Not this fill's own doing and not gone when it is: the line and the retry
   * beside it name the folder that died, and these are the ones nothing on the
   * screen would otherwise mention at all. Asking for one again is what takes
   * it off this list.
   */
  discarded: string[];
  /**
   * The runs that stopped and that a later one took the record from, oldest
   * first.
   *
   * Not the list above: those folders were thrown away before anything started
   * on them, and these ran and got part way. What the server holds for a browser
   * is one run at a time, and the next folder off the queue takes the record
   * from a stopped one within a tick — somebody clicking into another folder
   * while Storage is down is enough — so without these the line naming that
   * folder, the Entries it declined and the offer of a second attempt would all
   * go unread.
   *
   * Each says what its own run came to and nothing about the queue: `waiting`,
   * `discarded` and this list belong to the flow rather than to any run, so they
   * are reported once, on the run the flow is on, and a displaced run does not
   * carry them.
   *
   * The newest eight at most. Clicking from folder to folder while Storage is
   * down stops a fill per click, and past that many the oldest is forgotten —
   * its line, not its files: the folder's rows still say `remote`, and opening
   * one of them brings the folder over as it always did.
   */
  displaced: DisplacedFill[];
}

/**
 * What the server is bringing over on its own.
 *
 * Opening a file this device does not have fetches it and then goes on to fetch
 * the rest of its folder, unasked — nobody who opened page one stops there.
 * This is that work's account of itself, and it is the server's own state: it
 * says nothing about what the Library holds, it is gone when the server is, and
 * `present` and `remote` stay the listing's to say.
 *
 * `stopped` says what stopped the fill exactly where `status` is `stopped`, and
 * is `null` everywhere else.
 */
export type Fill = FillOfItsOwn & FillQueue & Standing<FillStatus>;

/**
 * A fill that stopped and that a later one took the record from.
 *
 * Narrower than a {@link Fill}: it stopped, so it always says what stopped it,
 * and it carries none of the queue's lists, which are the run on record's to
 * report. What it keeps is what its line and its rows are drawn from — the
 * counts, and the Entries it declined.
 */
export type DisplacedFill = FillOfItsOwn & Stopped;

/** Where a sync stands. */
export type SyncStatus =
  /** Armed, or walking the mapped folders. */
  | 'syncing'
  /** It finished, whatever it found. */
  | 'done'
  /** It stopped short, and `stopped` says what stopped it. */
  | 'stopped'
  /**
   * A person stopped it, through the adds it carried, before it began
   * committing: it committed nothing.
   */
  | 'cancelled';

/**
 * Which way a run left something alone, in a refusal's own words.
 *
 * The same vocabulary as {@link PlacementReason}, spelled the same way, because
 * the states are the same ones: one Entry whose Container the Library records
 * no key for is `key_lost` whether a fetch declined it or a run reported it, and
 * a mapped folder that is not the one its mapping was recorded against is
 * `refused_root` either way. Those three are taken from `PlacementReason`
 * itself, so a spelling changed there drops out of this union and the literals
 * written for it stop compiling; the five a refusal never carries are a run's
 * own. The list the server sends is `finding-reasons.json`: the server's tests
 * hold what it sends to that file, and `work.test.ts` holds this union to it.
 */
export type FindingReason =
  /** A finding about one Entry; `surfaced` says which. */
  | Extract<PlacementReason, 'surfaced'>
  /**
   * One Entry whose Container the Library records no key for (with `surfaced`
   * `KeyLost`), or a Container the run met that it has no key for (without).
   */
  | Extract<PlacementReason, 'key_lost'>
  /** A folder this device maps is not the folder its mapping was recorded against. */
  | Extract<PlacementReason, 'refused_root'>
  /** A folder this device maps is not there, so nothing in it was looked at. */
  | 'root_missing'
  /**
   * A folder this device maps is empty and stands on another filesystem, so
   * nothing in it was looked at.
   */
  | 'root_on_another_filesystem'
  /**
   * The Library's committed Keyring, read through with some of its replicas
   * missing, unreadable or not handed over; the message says whether a loss
   * was established. Files still open, and the next run that writes repairs
   * it, so nothing waits on the person reading it.
   */
  | 'keyring_degraded'
  /**
   * The Library's committed Keyring was short and the run put it back: the
   * message names the generation and how many replicas were rewritten, in the
   * words the command line says it in. Carried by a run that finished and by
   * one that stopped after its commit repaired the set; the set is whole
   * again, so nothing waits on the person reading it.
   */
  | 'keyring_repaired'
  /**
   * A part of a Container kept on this device was gone or damaged, and was
   * read from Storage again. The file it was for opened all the same, so
   * nothing waits on the person reading it; it is said because the second
   * read is one the Storage provider sees, and because a kept file that changed
   * under the device is a disk worth hearing about.
   */
  | 'parcel_unheld';

/**
 * One thing a run that succeeded still has to say — a finding, in the word the
 * Library's own vocabulary gives it.
 *
 * Not a refusal: nothing was refused, the run succeeded, and this is what it
 * left alone — a file whose Entry lives in a Pack, a file this device no longer
 * has, a mapped root it could not vouch for. Reading only the counts would tell
 * somebody their file is backed up when it is not. A sync and a freeze report
 * them in the one shape. The one kind a run that stopped carries too is a
 * Keyring repair its commit performed before it failed, because the replicas it
 * put back stand whatever became of the run (spec: KL-15).
 *
 * It names what it is about in the two fields a declined fetch does, paired
 * the same way — `key_lost` beside `KeyLost`, `surfaced` beside every other
 * name — so a page reads one with the branches it already has for the other.
 */
export interface Finding {
  /** The Entry this is about, and `null` where it is about no single one. */
  path: string | null;
  /** The sentence to show beside the row. */
  message: string;
  /**
   * Which way the run left it alone, and `null` for a reason this client has not
   * heard of — as a refusal's reason is.
   */
  reason: FindingReason | null;
  /**
   * The finding about one Entry, by the name the device layer gives it, and
   * `null` for one about a mapping or a Container, or for a name this client has
   * not heard of.
   */
  surfaced: SurfacedFinding | null;
}

/**
 * What the server is carrying into the Library on its own.
 *
 * Dropping a file means "add this", and adding is not finished when the bytes
 * reach the folder: the server runs the same sync the person would have typed,
 * and this is that run's account of itself. Like a fill it is the server's own
 * state — gone when the server is, and never uploaded.
 */
export type Sync = SyncOfItsOwn & Standing<SyncStatus>;

/** What one sync came to, beside its status. */
interface SyncOfItsOwn {
  /** Which run of the sync this is, counted from the start of the server. */
  run: number;
  /** How many files the run carried in, and `0` until it is over. */
  added: number;
  /**
   * What it found and did not act on, and the Keyring repairs its commit
   * performed — on a run that stopped, those repairs and nothing else.
   */
  findings: Finding[];
  /**
   * How far into the walk the flow says it has got, and `null` before it has
   * said and once the run is over.
   */
  step: Step | null;
  /**
   * Whether the run is waiting for its turn at this device's pending work:
   * true from the moment it is on record until it holds the turn, and false
   * once it does and once it is over. A run with no step that is not waiting
   * has taken the turn and not said how far it has got yet.
   */
  waits: boolean;
  /**
   * What its line offers about stopping it. A sync is stopped only through
   * the adds it carries, so one carrying none offers nothing.
   */
  stop: StopOffer | null;
}

/** Where a freeze of one folder stands. */
export type FreezeStatus =
  /** Armed, or packing the folder. */
  | 'freezing'
  /** It finished, whatever it found. */
  | 'done'
  /** It stopped short, and `stopped` says what stopped it. */
  | 'stopped'
  /** A person stopped it before it began committing: it packed nothing. */
  | 'cancelled';

/**
 * What the server is packing into the Library on its own.
 *
 * Dropping a book's folder and adding it as a Pack means "bring this in", and a
 * book is the one thing a sync is the wrong shape for: a folder of a few hundred page
 * images would become a few hundred Storage objects, a few hundred uploads, and
 * a few hundred calls to open it again. So the server packs them instead, and
 * this is that run's account of itself. Like a fill and a sync it is the
 * server's own state — gone when the server is, and never uploaded.
 *
 * The counts are outcomes and stay `0` until the batch commits: a freeze builds
 * and commits one batch, so until it has committed no number of Packs would be
 * true. Where the run has got to is a different question and `step` answers it.
 */
export type Freeze = FreezeOfItsOwn & FreezeQueue & Standing<FreezeStatus>;

/**
 * A freeze that stopped and that a later one took the record from.
 *
 * Narrower than a {@link Freeze} on the terms a {@link DisplacedFill} is: it
 * always says what stopped it, and carries none of the queue's lists. What it
 * keeps is what its line is drawn from.
 */
export type DisplacedFreeze = FreezeOfItsOwn & Stopped;

/** What one freeze came to, whether it is on record or was displaced. */
interface FreezeOfItsOwn {
  /** Which run of the freeze this is, counted from the start of the server. */
  run: number;
  /** The folder being packed; the Library root is the empty string. */
  folder: string;
  /** How many Packs the run built, and `0` until it is over. */
  packs: number;
  /** How many Entries those Packs hold, and `0` until it is over. */
  entries: number;
  /**
   * What it found and did not act on, and the Keyring repairs its commit
   * performed — on a run that stopped, those repairs and nothing else.
   */
  findings: Finding[];
  /**
   * How far into the run the flow says it has got, and `null` before it has
   * said and once the run is over.
   */
  step: Step | null;
}

/** The freeze's queue, which is the flow's rather than any one run's. */
interface FreezeQueue {
  /**
   * What the run on record's line offers about stopping it. The run on
   * record's alone: a displaced run is over.
   */
  stop: StopOffer | null;
  /**
   * Whether the run on record is waiting for its turn at this device's pending
   * work, behind a sync or a deletion: true from the moment it is on record
   * until it holds the turn, and false once it does and once it is over.
   *
   * The queue's and not the run's own, because a displaced run is over and
   * waits for nothing; and not the list below, which is books queued behind
   * this one in the freeze's own queue.
   */
  waits: boolean;
  /**
   * The books waiting their turn behind this one, oldest first.
   *
   * The names and not a count: a person who dropped a second book wants to know
   * that theirs is queued, and a bare number says only that somebody's is.
   *
   * Each can be stopped before its run begins, by `{ queued_freeze: folder }`
   * (spec: LA-34): one in `stopping` was asked already, and every other offers
   * a Stop.
   */
  waiting: string[];
  /**
   * The books of `waiting` a person asked to stop whose run has not answered
   * yet: books holding adds, which the run that takes one up undoes
   * (spec: LA-36). A book holding none leaves the queue as it is stopped.
   */
  stopping: string[];
  /** The books thrown away when the work ended without an answer. */
  discarded: string[];
  /**
   * The runs that stopped and that a later one took the record from, oldest
   * first.
   *
   * Not the list above: those books were thrown away before anything started on
   * them, and these ran and got part way. A freeze Storage stopped leaves its
   * pages on the disk and out of the Library, in a folder made in this browser
   * that the Library has never heard of — so this run is the only thing naming
   * that place, and a second book queued behind the first is all it takes for
   * the next run to take the record from it. Without these a reload would draw
   * no row for the folder, offer no way to walk in, and make no second attempt
   * at it.
   *
   * Each says what its own run came to and nothing about the queue, on the terms
   * a fill's do.
   */
  displaced: DisplacedFreeze[];
}

/** Where a deletion stands. */
export type DeleteStatus =
  /** Armed, or deleting. */
  | 'deleting'
  /** It finished, whatever it was refused. */
  | 'done'
  /**
   * It stopped short, and `stopped` says what stopped it. A deletion that
   * stopped committed nothing: every file it named is still in the Library.
   */
  | 'stopped';

/**
 * Why a deletion left a Pack exactly as it was.
 *
 * Only a Pack that also holds files the deletion did not name can be refused —
 * one whose every file is named is simply removed — because keeping the others
 * means rebuilding it, and that is what could not happen.
 */
export type PackRefusalReason =
  /** The Library has no key for the Pack, so nothing in it can be read back. */
  | 'key_lost'
  /** The Pack was read back and did not verify. */
  | 'unverified';

/**
 * One Pack a deletion is, or would be, refused for: every file it holds — the
 * named ones too — stays in the Library.
 */
export interface RefusedPack {
  /** The named files that stay because their Pack does. */
  spared: string[];
  /** How many other files the Pack holds. */
  kept: number;
  /** Why, and `null` for a reason this client has not heard of. */
  reason: PackRefusalReason | null;
  /** The server's own sentence, written to be read by a person. */
  message: string;
}

/**
 * What the server is taking out of the Library on its own — `POST
 * /api/delete` armed it, and this is that run's account of itself.
 *
 * The counts are outcomes and stay `0` until the batch commits; where the run
 * has got to is `step`.
 */
export type Delete = DeleteOfItsOwn & Standing<DeleteStatus>;

/** What one deletion came to, beside its status. */
interface DeleteOfItsOwn {
  /** Which run of the deletion this is, counted from the start of the server. */
  run: number;
  /** The folders it deletes, in Entry Path order; empty where it names files only. */
  folders: string[];
  /** The files it names, in Entry Path order. */
  paths: string[];
  /** How many files left the Library, and `0` until it is over. */
  entries: number;
  /** How many bytes those files came to. */
  bytes: number;
  /** How many Containers were removed outright. */
  removed: number;
  /** How many Packs were rebuilt around the files they keep. */
  rebuilt: number;
  /** How many bytes the rebuilds read from Storage. */
  rebuild_read: number;
  /** How many bytes the rebuilt Packs weigh on Storage. */
  rebuild_written: number;
  /** The Packs it was refused for, with the named files each kept. */
  refused: RefusedPack[];
  /** Named files the Library held nothing at. */
  missing: string[];
  /**
   * What became of this device's own copies of the deleted files — discarded
   * into the trash, kept because they changed, or a discard that was refused — and the
   * mapped folders it could not vouch for when it came to them, said as a
   * sync's findings are; then what its commit left for later, and the Keyring
   * repairs it performed.
   */
  findings: Finding[];
  /**
   * How far into the run the flow says it has got, and `null` before it has
   * said and once the run is over.
   */
  step: Step | null;
  /**
   * Whether the run is waiting for its turn at this device's pending work:
   * true from the moment it is on record until it holds the turn, and false
   * once it does and once it is over. A run with no step that is not waiting
   * has taken the turn and not said how far it has got yet.
   */
  waits: boolean;
  /**
   * How many deletions are waiting their turn behind this one, in the
   * deletion's own queue — which is not what `waits` says.
   */
  waiting: number;
}

/** How a move ended. */
export type MoveStatus =
  /** Its record committed, whatever became of this device's files. */
  | 'done'
  /**
   * It stopped short of the commit, and `stopped` says what stopped it. A move
   * that stopped committed nothing: every file it named stands where it was.
   */
  | 'stopped';

/** One `(from, to)` of a move: a file, or a folder with everything under it. */
export interface MovePair {
  /** The Entry Path moved. */
  from: string;
  /** The Entry Path it is moved to. */
  to: string;
}

/**
 * What one move did, as the log keeps it once it has ended.
 */
export type Move = MoveOfItsOwn & Standing<MoveStatus>;

/** What one move came to, beside its status. */
interface MoveOfItsOwn {
  /**
   * Which move this is: the number `POST /api/move` answered with, and the
   * pending move's while it was pending.
   */
  run: number;
  /** What it was asked to move, in the order it was named. */
  pairs: MovePair[];
  /** How many files of the Library it gave a new path, and `0` where it stopped. */
  entries: number;
  /** How many of this device's files followed them. */
  relocated: number;
  /**
   * How many of this device's files could not follow — no folder this device
   * maps reaches the new path, or the one that does is on another filesystem —
   * and left this device, discarded into the desktop's trash.
   */
  left: number;
  /**
   * What kept this device's files from following, on a move that is `done` —
   * its change to the Library holds — and whose files could not be relocated
   * after it; `null` everywhere else. The files stay where they were, and the
   * next sync or fetch relocates them.
   */
  unrelocated: Refused | null;
  /**
   * What became of this device's files of them, said as a sync's relocations
   * are; then what its commit left for later, and the Keyring repairs it
   * performed.
   */
  findings: Finding[];
}

/**
 * Which of the two states this device holds the Library in.
 *
 * The two words the spec calls them by, and the only two there are: the
 * Passphrase moves a device from the first to the second — given in the desktop
 * app's own window for a server running inside it, or by starting a
 * command-line server again — and a lock — the interval the server went
 * unasked for — moves it back.
 */
export type LibraryState = 'locked' | 'unlocked';

/**
 * Why the Library is locked, where the server knows (spec: DK-4).
 *
 * One cause today: the Library locked itself because nobody wanted it for
 * the idle interval, `idle_seconds` long — the interval the serving process
 * runs with, which is a setting and not a constant. A lock whose cause the
 * server cannot tell comes as no reason at all, and so does a cause this
 * client has not heard of: saying a wrong reason is worse than saying none.
 */
export interface LockReason {
  cause: 'idle';
  /** The idle interval that ran out, in whole seconds, at least 1. */
  idle_seconds: number;
}

/**
 * A lock's reason as sent, read: the one shape this client knows, and `null`
 * for anything else — no reason, a server too old to send one, a cause it has
 * not heard of, or an interval that is not a whole number of seconds above 0.
 */
export function lockReasonOf(sent: unknown): LockReason | null {
  if (typeof sent !== 'object' || sent === null) {
    return null;
  }
  const { cause, idle_seconds: seconds } = sent as Record<string, unknown>;
  if (cause !== 'idle' || typeof seconds !== 'number' || !Number.isSafeInteger(seconds) || seconds < 1) {
    return null;
  }
  return { cause, idle_seconds: seconds };
}

/**
 * How far this device's catalog has got with the Library.
 *
 * Every listing comes out of the catalog, and the catalog holds what this
 * device has replayed — so an explorer showing nothing is showing either a
 * Library with nothing in it or a device that has not learnt what is in it, and
 * from the rows alone the two are the same screen.
 */
export type CatalogState =
  /** A catch-up is running; what is listed is what was known before it began. */
  | 'catching_up'
  /** The last one finished, so this device has replayed what the Library had. */
  | 'caught_up'
  /** The last one did not finish, and `stopped` says what stopped it. */
  | 'behind';

/**
 * How the catalog stands, and what stopped it where something did.
 *
 * `stopped` says what stopped the last catch-up exactly where the catalog is
 * `behind`, and is `null` everywhere else.
 */
export type Catalog =
  | { state: Exclude<CatalogState, 'behind'>; stopped: null }
  | { state: 'behind'; stopped: Refused };

/**
 * Where a reconnect stands: the consent flow `POST /api/reconnect` starts to
 * renew the grant Storage stopped taking.
 */
export type ReconnectState =
  /** A consent page is open, and the server is waiting for it to be answered. */
  | 'waiting'
  /** The grant was renewed, and the catalog was asked to catch up with it. */
  | 'renewed'
  /** The person declined on the consent page. */
  | 'refused'
  /** Nobody answered the consent page before the server stopped waiting. */
  | 'timed_out'
  /** The flow ended some other way, which the server's log says. */
  | 'failed';

/** The last reconnect, and the server's sentence about it. */
export interface Reconnect {
  state: ReconnectState;
  /** The server's own sentence, written to be read by a person. */
  message: string;
  /**
   * The waiting flow's name, present while the state is `waiting` and absent
   * once the flow has ended: a digest of its consent page, which gives the page
   * to no window that does not already hold it. One flow can end and another
   * begin between two polls, which reads `waiting` both times — this is what
   * tells the two apart, for a window comparing it with the digest of the page
   * its own press was answered with.
   */
  flow?: string;
}

/**
 * One of the four flows that take turns at this device's pending work, in the
 * word the work answer names it by. A move takes the turn from its catch-up to
 * its last relocation, and is listed among the pending moves rather than on
 * record as a run.
 */
export type TurnTaker = 'sync' | 'freeze' | 'delete' | 'move';

/** The two flows that keep a queue of folders, by the word each is told under. */
export type QueueFlow = 'fill' | 'freeze';

/** What one entry of the server's log is about, by kind. */
export type LoggedWork =
  | { kind: 'fill'; run: Fill }
  | { kind: 'sync'; run: Sync }
  | { kind: 'freeze'; run: Freeze }
  | { kind: 'delete'; run: Delete }
  | { kind: 'move'; run: Move }
  /**
   * A catch-up the explorer asked for (*Check for changes*): what it landed
   * with, or what refused it. One the server made on its own is not logged.
   */
  | { kind: 'catch_up'; refreshed: Refreshed; refused: null }
  | { kind: 'catch_up'; refreshed: null; refused: Refused }
  /** A folder a queue threw away when its worker ended without an answer. */
  | { kind: 'discarded'; queue: QueueFlow; folder: string }
  /** A file a reader asked for and was refused. */
  | { kind: 'fetch'; path: string; refused: Refused }
  /** An add a person stopped, and what undoing it came to. */
  | { kind: 'add'; add: StoppedAdd };

/**
 * An add a person stopped, and what undoing it on this device came to
 * (spec: LA-36).
 */
export interface StoppedAdd {
  /** The folder it was made onto; the Library root is the empty string. */
  folder: string;
  /** How many files it had written. */
  files: number;
  /**
   * How many of them were taken away from the folder again: removed, or
   * replaced by the file they had been written over.
   */
  removed: number;
  /** How many a run had committed before the stop was answered. */
  committed: number;
  /**
   * How many are still in the folder for any other reason: one another file
   * was put in the place of since it landed, or one this device would not
   * remove or put the earlier file back over.
   */
  left: number;
}

/**
 * One add the server is carrying in (spec: LA-34): one drop's or one **+**'s
 * files and the run armed for them, listed until that run has ended or, where
 * a person stopped it, until it has been undone.
 */
export interface AddUnderWay {
  /** What it is called: the name its page gave it, or one the server drew. */
  id: string;
  /** The folder it was made onto. */
  folder: string;
  /** Whether its request is still taking files, or its run is armed. */
  stage: 'receiving' | 'armed';
  /** Whether a person asked for it to be stopped. */
  stopping: boolean;
}

/**
 * One move the server has accepted and not yet ended (spec: LA-31): waiting
 * its turn, or under way. Listed until it has ended, when the log holds it
 * under the same `run`.
 */
export interface PendingMove {
  /** Which move this is: the number `POST /api/move` answered with. */
  run: number;
  /** What it was asked to move, in the order it was named. */
  pairs: MovePair[];
  /**
   * Whether it is waiting — behind another move, or for this device's turn
   * while another flow holds it — rather than under way.
   */
  waits: boolean;
}

/** Which kinds of entry the log keeps. */
export type LoggedKind = LoggedWork['kind'];

/**
 * One entry of the server's log of the work it finished (spec: LA-12).
 *
 * A run that ended is the run as the work answer would have said it the
 * moment it ended, with nothing of the queue around it — so it is worded with
 * what the running one is worded with.
 */
export type Logged = {
  /** Which entry this is, counted from 1 by the process that answered. */
  id: number;
  /** When the server logged it, as ISO 8601 in UTC. */
  at: string;
  /**
   * Whether a later run of the same work — for a refused file, the same file
   * asked for again — has taken this one's place. A failure that is settled
   * is history and offers no second attempt.
   */
  settled: boolean;
} & LoggedWork;

/** What the server is doing on its own — `GET /api/work`. */
export interface Work {
  /**
   * What the process that answered calls itself.
   *
   * The same string for every answer one process gives, and a different one
   * after it is started again. It says nothing about the device or the
   * Library — the server composes it out of entropy as it starts — and what it
   * is for is telling one process's answers from the next's: the run numbers
   * below all start again at 1 with the next process, so they cannot say it
   * themselves.
   *
   * It matters because a restart is ordinary rather than exceptional: a server
   * started from the command line is unlocked by starting it again with the
   * Passphrase, and the explorer's page can stay open across one. An unlock in
   * place, from the desktop app's own window, keeps the name: it is the same
   * process.
   */
  server: string;
  /**
   * Whether this device still holds the Library open.
   *
   * Read from this route and from no other, because this is the one a screen
   * asks without being told to. A lock that happened on the server's own clock
   * tells nobody, so a window left open over a page it decrypted learns of it
   * here or not until its next request is refused.
   */
  library: LibraryState;
  /**
   * Why the Library is locked, while it is and where the server knows, and
   * `null` otherwise (spec: DK-4).
   *
   * Read beside the state and on the same terms: asking it takes no key, so it
   * defers no lock. Behind the explorer host, which refuses this route while
   * the Library is locked, the host's session answer carries the same reason.
   */
  lock: LockReason | null;
  /**
   * How this device's catalog stands with the Library.
   *
   * Here for the reason the field above it is: it is what the server did to
   * itself rather than work anybody asked for, and this is the one question a
   * page asks without being told to — which is exactly when an empty Library
   * has to be told apart from a Library nobody has looked at yet.
   */
  catalog: Catalog;
  /**
   * Which flow's run holds this device's pending work right now, and `null`
   * where nobody does.
   *
   * A sync, a freeze, a deletion and a move take turns at that work in the
   * order their runs ask for it, and a run waiting for its turn is on record as running
   * with no step — exactly as one that has just taken it is. So the server
   * says which is which: each run's `waits`, and this for whom they wait. A
   * page that guessed from the missing step could have two runs each claim to
   * be waiting for the other.
   */
  turn: TurnTaker | null;
  /** The latest fill, running or finished, and `null` where none has run. */
  fill: Fill | null;
  /** The latest sync, running or finished, and `null` where none has run. */
  sync: Sync | null;
  /** The latest freeze, running or finished, and `null` where none has run. */
  freeze: Freeze | null;
  /** The latest deletion, running or finished, and `null` where none has run. */
  delete: Delete | null;
  /**
   * Every move accepted and not yet ended, in the order it was accepted — the
   * one under way first. Each is listed until it has ended, and then the log
   * holds it.
   */
  moves: PendingMove[];
  /**
   * The latest reconnect, waiting or ended, and `null` where none has run.
   *
   * A consent flow ends at a person's browser, on nobody's clock, and this is
   * where the page that opened the consent page learns how it ended. It never
   * carries the page itself: that goes back only to the press that asked.
   */
  reconnect: Reconnect | null;
  /**
   * What the server has finished since it started, newest first: every fill,
   * sync, freeze, deletion and move that ended, every folder a queue lost, and every
   * file a reader was refused. The oldest are dropped past a fixed count, and
   * a failure is kept until the same work ends again; a server started
   * afterwards answers with none of it.
   */
  log: Logged[];
  /**
   * The adds the server is carrying in, each until its run has ended or,
   * stopped, until it has been undone. What a page reloaded while a stop it
   * asked for was being answered reads to know it is still being answered.
   */
  adds: AddUnderWay[];
  /**
   * What the reads that armed no fill found — a read ahead's fetch finding the
   * Library's Keyring short, or a kept part of a Container gone and read from
   * Storage again — newest first, each said once by the process that answered
   * (spec: LA-33). A fill's fetch says these in the fill's own `findings`; a
   * read ahead has no run to say them, so the answer says them here.
   */
  findings: FoundByRead[];
}

/** One thing a read that armed no fill found, numbered and stamped as a log entry is (spec: LA-33). */
export interface FoundByRead extends Finding {
  /** Which finding this is, counted from 1 by the process that answered. */
  id: number;
  /** When the server heard it, as ISO 8601 in UTC. */
  at: string;
}

/** Asks what the server is doing on its own. */
export async function getWork(signal?: AbortSignal): Promise<Work> {
  return workOf(await askedForJson<unknown>(apiUrl('work'), signal));
}

/**
 * Carries the mapped folders into the Library again — `POST /api/sync`.
 *
 * Not a "sync now" button and not offered as one. What syncs a dropped file is
 * dropping it; this exists for the state that leaves behind — a sync Storage
 * stopped, whose files are sitting in the folder with nothing left to drop —
 * where the alternative is telling somebody to add a file they have added.
 *
 * It takes no folder, and the sync it arms walks every mapped folder, here as
 * on the command line — so it also carries in a file waiting in a folder no
 * drop's sync walked, since a drop's walks only the folders that drop wrote
 * into (spec: EP-10).
 */
export async function startSync(signal?: AbortSignal): Promise<Work> {
  return workOf(await askedForJson<unknown>(apiUrl('sync'), signal, 'POST'));
}

/**
 * What a Stop names (spec: LA-35): an add, by the name its page gave it, or
 * the sync, freeze or fill on record, by the run number its line was drawn
 * from. A deletion and a move are not among them: neither can be stopped.
 */
export type StopTarget =
  | { add: string }
  | { sync: number }
  | { freeze: number }
  | { fill: number }
  /** A book waiting in the freeze's queue, by its folder (spec: LA-34). */
  | { queued_freeze: string }
  /** A folder waiting in the fill's queue (spec: LA-34). */
  | { queued_fill: string };

/**
 * Asks for an add, a freeze or a fill to be stopped — `POST /api/stop`.
 *
 * A request and not the stop itself: it answers at once with the work answer,
 * whose line for the run says it was asked, and the run answers by ending —
 * `cancelled`, or an add undone on this device, where it had not begun
 * committing, and its real result where it had. So the caller goes on
 * polling, and reads what the stop came to off the log. A stop of an add that
 * wrote over a file this device could not keep aside — or of a run carrying
 * one — is refused instead, `409 conflict`, naming that file: nothing could
 * put it back, so nothing was asked.
 */
export async function stopWork(target: StopTarget, signal?: AbortSignal): Promise<Work> {
  // A `Blob` that says it is JSON, for the reason `mapFolder` gives.
  const body = new Blob([JSON.stringify(target)], { type: 'application/json' });
  return workOf(await askedForJson<unknown>(apiUrl('stop'), signal, 'POST', body));
}

/**
 * Takes one folder up again — `POST /api/fill?path=`.
 *
 * Not a download button and not offered as one. What brings a folder over is
 * opening a file in it; this exists for the three states that leaves behind — a
 * fill Storage stopped, one superseded when somebody clicked elsewhere, and a
 * folder a worker that died threw away before it began — where the alternative
 * is telling a person to open a file they have opened.
 *
 * What it asks for waits its turn rather than superseding the fill in progress,
 * unlike the fetch that arms one implicitly: every folder named here was named
 * by a button somebody pressed, so two presses bring both folders over, in the
 * order they were pressed.
 *
 * It answers with the work answer as it stands the moment the fill is armed rather
 * than waiting for the work, which is why the caller goes on polling.
 */
export async function startFill(folder: string, signal?: AbortSignal): Promise<Work> {
  return workOf(
    await askedForJson<unknown>(
      apiUrl('fill', folder === '' ? undefined : { path: folder }),
      signal,
      'POST',
    ),
  );
}

/**
 * Packs one folder into Packs — `POST /api/freeze?path=`.
 *
 * What "Pack this folder…" arms once the person has seen what
 * {@link previewFreeze} counted and said yes: every file under the folder, at
 * every depth, that a freeze selects — files the Library has never seen, and
 * ones it holds each in a one-file Container (spec: PK-1, PK-17).
 *
 * A retry of a stopped drop is the same call. Where the server kept the files a
 * stopped drop carried, it packs exactly those again rather than the whole
 * folder, so a one-file Entry the folder also holds is not drawn into a drop's
 * retry.
 *
 * It answers with the work answer as it stands the moment the freeze is armed
 * rather than waiting for the work, which is why the caller goes on polling.
 */
export async function startFreeze(folder: string, signal?: AbortSignal): Promise<Work> {
  return workOf(
    await askedForJson<unknown>(
      apiUrl('freeze', folder === '' ? undefined : { path: folder }),
      signal,
      'POST',
    ),
  );
}

/**
 * What a freeze of one folder would pack on this device, counted before it is
 * asked for — `GET /api/freeze?path=`.
 *
 * The server's own freeze scan, stopped before a file is read, so the count is
 * exactly what {@link startFreeze} of the same folder packs — give or take files
 * that change between the two calls. The four counts of what it would leave
 * out, and the two of what an operating system keeps there, are there so that
 * a count smaller than the folder is not a surprise.
 */
export interface FreezePreview {
  /** The folder the freeze would be named by. */
  folder: string;
  /** How many files it would pack, at every depth under the folder. */
  files: number;
  /** How many bytes those files come to on this device. */
  bytes: number;
  /** How many files under it a Pack already holds. */
  in_pack: number;
  /**
   * How many Pack-held files have moved on this device since it last saw
   * them — length or modification time, their content not read to tell —
   * which a freeze leaves to `update`.
   */
  changed_in_pack: number;
  /** How many Entries under it this device has no file of its own for. */
  not_here: number;
  /**
   * How many paths under it a drop still being received, or one cut off part
   * way, has reserved: files on their way into the Library, landed here or
   * not, which no freeze packs until that drop has finished receiving.
   */
  receiving: number;
  /**
   * How many files an operating system keeps — `.DS_Store`, `Thumbs.db` and
   * the like — the scan left out under it, which a freeze leaves as they are.
   */
  system_files: number;
  /**
   * How many folders of that kind — `__MACOSX`, and at a mapped folder's top a
   * volume's own — the scan left out without entering them.
   */
  system_folders: number;
  /**
   * How many of the mapped folders this folder lies under cannot be reached
   * right now, under which nothing was counted, not even as not here.
   */
  unavailable: number;
  /**
   * How many of the files it would pack would each make a path both a file
   * and a folder. Where any would, a freeze of the folder packs nothing at
   * all, and {@link startFreeze} is not to be offered until the names change.
   */
  file_and_folder: number;
  /** The first few of those, in path order, each with what to rename. */
  in_the_way: InTheWay[];
  /** Whether a freeze is already running, so this one would wait its turn. */
  after_current: boolean;
  /**
   * Whether this folder is being packed already — the freeze running packs
   * every file this one would, or the folder is waiting its turn — so packing
   * it now would start no run of its own.
   */
  already_packing: boolean;
}

/**
 * A file that would make a path both a file and a folder, as a freeze's
 * preview names it.
 */
export interface InTheWay {
  /** Where in the Library the file would stand. */
  path: string;
  /**
   * The server's sentence: the path it would make both, quoted, and what to
   * rename — never a folder a mapping stands at, which renaming on disk would
   * not change.
   */
  message: string;
}

/**
 * Asks what a freeze of one folder would pack, without arming one.
 *
 * Refused exactly where {@link startFreeze} is: a folder no mapping of this
 * device reaches, and the Library root unless a stopped drop's selection is
 * kept for it.
 */
export function previewFreeze(folder: string, signal?: AbortSignal): Promise<FreezePreview> {
  return askedForJson<FreezePreview>(
    apiUrl('freeze', folder === '' ? undefined : { path: folder }),
    signal,
  );
}

/**
 * What a deletion names: folders with everything under them, individual files,
 * or both — several in one deletion, so that the Packs they share are rebuilt
 * once. The Library root as a whole is never one — the server refuses it.
 */
export interface DeleteTarget {
  /** Folders, each with everything under it; empty for none. */
  folders: readonly string[];
  /** Individual files, by Entry Path. */
  paths: readonly string[];
}

/** The query a deletion is named by: `path` per folder, `entry` per file. */
function deleteUrl(target: DeleteTarget): string {
  const params: [string, string][] = [];
  for (const folder of target.folders) {
    params.push(['path', folder]);
  }
  for (const path of target.paths) {
    params.push(['entry', path]);
  }
  return apiUrl('delete', params);
}

/**
 * What deleting folders or files would do, counted before it is asked
 * for — `GET /api/delete`.
 *
 * The run's own plan over this device's catalog as it now stands, so what it
 * counts is what {@link startDelete} of the same target does — give or take the
 * Library moving in between, a Pack that does not verify when the run reads it
 * back, or a Pack whose key is lost, which the preview counts as rebuilt and
 * the run refuses. So the preview names no refusal; the run's own answer does
 * (spec: LA-46).
 */
export interface DeletePreview {
  /** The folders it would delete, in Entry Path order; empty where it names files only. */
  folders: string[];
  /** The files it names, in Entry Path order. */
  paths: string[];
  /** How many files would leave the Library. */
  entries: number;
  /** How many bytes those files come to. */
  bytes: number;
  /** How many Containers would be removed outright. */
  removed: number;
  /** How many Packs would be rebuilt around the files they keep. */
  rebuilt: number;
  /** How many bytes those rebuilds read from Storage: each Pack whole. */
  rebuild_read: number;
  /** How many bytes the rebuilt Packs would weigh on Storage. */
  rebuild_written: number;
  /** Named files the Library holds nothing at. */
  missing: string[];
  /** Whether a deletion is already running, so this one would wait its turn. */
  after_current: boolean;
}

/**
 * Asks what deleting `target` would do, without arming anything.
 *
 * Refused where {@link startDelete} is: a locked Library, the Library root as
 * a whole, and a target under which the Library holds nothing.
 */
export async function previewDelete(
  target: DeleteTarget,
  signal?: AbortSignal,
): Promise<DeletePreview> {
  return askedForJson<DeletePreview>(deleteUrl(target), signal);
}

/**
 * Takes `target` out of the Library — `POST /api/delete`.
 *
 * What "Delete…" arms once the person has seen what {@link previewDelete}
 * counted and said yes. It touches no file on this device. It answers with the
 * work answer as it stands the moment the deletion is armed rather than
 * waiting for it, which is why the caller goes on polling.
 */
export async function startDelete(target: DeleteTarget, signal?: AbortSignal): Promise<Work> {
  return workOf(await askedForJson<unknown>(deleteUrl(target), signal, 'POST'));
}

/**
 * The work answer as the server sent it, before its refusals and findings are
 * read.
 *
 * The rest of the answer is taken as the server's serialization, the way every
 * other answer of this package is. What is not taken on trust is the vocabulary
 * inside it: the refusals and the findings name kinds, reasons and findings out
 * of unions a screen branches on, and those go through the one narrowing a
 * refused request goes through.
 */
interface WorkSent {
  server: string;
  library: LibraryState;
  /** Absent from a server older than this field. */
  lock?: unknown;
  catalog: { state: CatalogState; stopped: unknown };
  turn: TurnTaker | null;
  fill: FillSent | null;
  sync: SyncSent | null;
  freeze: FreezeSent | null;
  delete: DeleteSent | null;
  moves?: PendingMove[];
  reconnect: Reconnect | null;
  log?: LoggedSent[];
  adds?: AddUnderWay[];
  findings?: ({ id: number; at: string } & Record<string, unknown>)[];
}

/** One entry of the log as sent: its run or its refusal not read yet. */
type LoggedSent = { id: number; at: string; settled: boolean } & (
  | { kind: 'fill'; run: FillSent }
  | { kind: 'sync'; run: SyncSent }
  | { kind: 'freeze'; run: FreezeSent }
  | { kind: 'delete'; run: DeleteSent }
  | { kind: 'move'; run: MoveSent }
  | { kind: 'catch_up'; refreshed: Refreshed | null; refused: unknown }
  | { kind: 'discarded'; queue: QueueFlow; folder: string }
  | { kind: 'fetch'; path: string; refused: unknown }
  | { kind: 'add'; add: StoppedAdd }
);

/** A run as sent: its refusal and its findings not read yet. */
type Sent<Run> = Omit<Run, 'status' | 'stopped' | 'declined' | 'findings' | 'displaced'> & {
  status: string;
  stopped: unknown;
  declined?: unknown[];
  findings?: unknown[];
  displaced?: unknown[];
};
type FillSent = Sent<FillOfItsOwn & FillQueue>;
type SyncSent = Sent<SyncOfItsOwn>;
type FreezeSent = Sent<FreezeOfItsOwn & FreezeQueue>;
type DeleteSent = Sent<DeleteOfItsOwn>;
/** A move as sent: its refusals and its findings not read yet. */
export type MoveSent = Sent<Omit<MoveOfItsOwn, 'unrelocated'>> & { unrelocated: unknown };

/**
 * One work answer, read.
 *
 * Every refusal in it — what stopped each run, what stopped the catalog, each
 * Entry a fill declined, and the same of every displaced run — is read by
 * {@link refusedOf}, so a kind this client has not heard of is `unrecognized`
 * and a reason or a finding name it has not heard of is `null`, exactly where a
 * refused request would put them. Each finding's reason and name are read the
 * same way.
 *
 * It never throws over a value it does not know. A status and its refusal are
 * paired as the types pair them: the server sends a refusal exactly where a run
 * stopped, and this reads the refusal off that pairing rather than off whether
 * the field happened to be there.
 */
export function workOf(sent: unknown): Work {
  const work = sent as WorkSent;
  return {
    server: work.server,
    library: work.library,
    // The reason only where the state says locked, so a page is never told why
    // an open Library is locked.
    lock: work.library === 'locked' ? lockReasonOf(work.lock) : null,
    catalog: catalogOf(work.catalog),
    turn: work.turn,
    fill: work.fill === null ? null : fillOf(work.fill),
    sync: work.sync === null ? null : syncOf(work.sync),
    freeze: work.freeze === null ? null : freezeOf(work.freeze),
    delete: work.delete === null ? null : deleteOf(work.delete),
    moves: work.moves ?? [],
    reconnect: work.reconnect,
    log: (work.log ?? []).map(loggedOf),
    adds: work.adds ?? [],
    findings: (work.findings ?? []).map((found) => ({ id: found.id, at: found.at, ...findingOf(found) })),
  };
}

/** One entry of the log, its run read as the work answer's own runs are. */
function loggedOf(sent: LoggedSent): Logged {
  const { id, at, settled } = sent;
  switch (sent.kind) {
    case 'fill':
      return { id, at, settled, kind: 'fill', run: fillOf(sent.run) };
    case 'sync':
      return { id, at, settled, kind: 'sync', run: syncOf(sent.run) };
    case 'freeze':
      return { id, at, settled, kind: 'freeze', run: freezeOf(sent.run) };
    case 'delete':
      return { id, at, settled, kind: 'delete', run: deleteOf(sent.run) };
    case 'move':
      return { id, at, settled, kind: 'move', run: moveOf(sent.run) };
    case 'catch_up':
      // Paired as the types pair them: the server sends a refusal exactly
      // where the catch-up did not land.
      return sent.refreshed === null
        ? { id, at, settled, kind: 'catch_up', refreshed: null, refused: refusedOf(sent.refused) }
        : { id, at, settled, kind: 'catch_up', refreshed: sent.refreshed, refused: null };
    case 'discarded':
      return { id, at, settled, kind: 'discarded', queue: sent.queue, folder: sent.folder };
    case 'fetch':
      return { id, at, settled, kind: 'fetch', path: sent.path, refused: refusedOf(sent.refused) };
    case 'add':
      return { id, at, settled, kind: 'add', add: sent.add };
  }
}

function catalogOf(catalog: WorkSent['catalog']): Catalog {
  return catalog.state === 'behind'
    ? { state: 'behind', stopped: refusedOf(catalog.stopped) }
    : { state: catalog.state, stopped: null };
}

/** A status and its refusal, in the pair the types hold them to. */
function standingOf<Status extends string>(run: {
  status: string;
  stopped: unknown;
}): Standing<Status> {
  return run.status === 'stopped'
    ? { status: 'stopped', stopped: refusedOf(run.stopped) }
    : { status: run.status as Exclude<Status, 'stopped'>, stopped: null };
}

function fillOf(fill: FillSent): Fill {
  return {
    ...fillOfItsOwn(fill),
    waiting: fill.waiting,
    discarded: fill.discarded,
    stop: fill.stop ?? null,
    displaced: (fill.displaced ?? []).map((run) => displacedFillOf(run as FillSent)),
    ...standingOf<FillStatus>(fill),
  };
}

function displacedFillOf(run: FillSent): DisplacedFill {
  return { ...fillOfItsOwn(run), status: 'stopped', stopped: refusedOf(run.stopped) };
}

function fillOfItsOwn(run: FillSent): FillOfItsOwn {
  return {
    run: run.run,
    folder: run.folder,
    total: run.total,
    done: run.done,
    declined: (run.declined ?? []).map(declinedOf),
    findings: (run.findings ?? []).map(findingOf),
  };
}

function declinedOf(entry: unknown): DeclinedEntry {
  return { path: (entry as { path: string }).path, ...refusedOf(entry) };
}

function syncOf(sync: SyncSent): Sync {
  return {
    run: sync.run,
    added: sync.added,
    findings: (sync.findings ?? []).map(findingOf),
    step: sync.step,
    waits: sync.waits,
    stop: sync.stop ?? null,
    ...standingOf<SyncStatus>(sync),
  };
}

function freezeOf(freeze: FreezeSent): Freeze {
  return {
    ...freezeOfItsOwn(freeze),
    waits: freeze.waits,
    waiting: freeze.waiting,
    stopping: freeze.stopping,
    discarded: freeze.discarded,
    stop: freeze.stop ?? null,
    displaced: (freeze.displaced ?? []).map((run) => displacedFreezeOf(run as FreezeSent)),
    ...standingOf<FreezeStatus>(freeze),
  };
}

function displacedFreezeOf(run: FreezeSent): DisplacedFreeze {
  return { ...freezeOfItsOwn(run), status: 'stopped', stopped: refusedOf(run.stopped) };
}

function freezeOfItsOwn(run: FreezeSent): FreezeOfItsOwn {
  return {
    run: run.run,
    folder: run.folder,
    packs: run.packs,
    entries: run.entries,
    findings: (run.findings ?? []).map(findingOf),
    step: run.step,
  };
}

const PACK_REFUSAL_REASONS: readonly string[] = ['key_lost', 'unverified'];

/** One refused Pack, its reason narrowed as a refusal's is. */
function refusedPackOf(sent: RefusedPack): RefusedPack {
  return {
    ...sent,
    reason:
      typeof sent.reason === 'string' && PACK_REFUSAL_REASONS.includes(sent.reason)
        ? sent.reason
        : null,
  };
}

function deleteOf(run: DeleteSent): Delete {
  return {
    run: run.run,
    folders: run.folders,
    paths: run.paths,
    entries: run.entries,
    bytes: run.bytes,
    removed: run.removed,
    rebuilt: run.rebuilt,
    rebuild_read: run.rebuild_read,
    rebuild_written: run.rebuild_written,
    refused: run.refused.map(refusedPackOf),
    missing: run.missing,
    findings: (run.findings ?? []).map(findingOf),
    step: run.step,
    waits: run.waits,
    waiting: run.waiting,
    ...standingOf<DeleteStatus>(run),
  };
}

/** One move, its refusals and findings read as every run's are. */
export function moveOf(run: MoveSent): Move {
  return {
    run: run.run,
    pairs: run.pairs,
    entries: run.entries,
    relocated: run.relocated,
    left: run.left,
    unrelocated: run.unrelocated == null ? null : refusedOf(run.unrelocated),
    findings: (run.findings ?? []).map(findingOf),
    ...standingOf<MoveStatus>(run),
  };
}

/**
 * The finding reasons the server can send, read from the file its cases hold
 * to what it builds — the list {@link FindingReason} is held to as well.
 */
const FINDING_REASONS: readonly string[] = findingReasons;

/**
 * One finding, read: its reason and its name narrowed as a refusal's are, so
 * one this client has not heard of is `null` rather than a string claiming a
 * union.
 */
function findingOf(sent: unknown): Finding {
  const finding = sent as {
    path: string | null;
    message: string;
    reason?: unknown;
    surfaced?: unknown;
  };
  return {
    path: finding.path,
    message: finding.message,
    reason:
      typeof finding.reason === 'string' && FINDING_REASONS.includes(finding.reason)
        ? (finding.reason as FindingReason)
        : null,
    surfaced: surfacedOf(finding.surfaced),
  };
}
