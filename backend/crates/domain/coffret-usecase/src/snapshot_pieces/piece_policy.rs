/// Some two thousand Entries a piece on average, the size FM-16 is built
/// around: small enough that a changed range costs a few hundred kilobytes to
/// upload, large enough that a million-Entry manifest lists some five hundred
/// pieces.
///
/// The average is the minimum plus the mean distance to the next boundary
/// past it, `512 + 1,536`, less the little the maximum cuts off.
const DEFAULT_BOUNDARY_DIVISOR: u64 = 1_536;

/// No cut before 512 Entries, so that a run of paths that happen to hash to
/// boundaries close together does not make pieces of a handful of Entries,
/// each a control object of its own to name, upload and read.
const DEFAULT_MIN_ENTRIES: usize = 512;

/// A cut at 8,192 Entries whatever the paths hash to, so that a piece stays
/// far below the 16 MiB a reader accepts (some 110 bytes an Entry, spec:
/// FM-11); a stretch that long without a boundary comes about once in some
/// hundred and fifty pieces.
const DEFAULT_MAX_ENTRIES: usize = 8_192;

/// How a writer cuts the catalog into Index Snapshot pieces (spec: FM-16).
///
/// A piece ends right after an Entry whose path [is a
/// boundary](super::is_boundary) under [`boundary_divisor`](Self::boundary_divisor),
/// once it holds at least [`min_entries`](Self::min_entries); it ends at
/// [`max_entries`](Self::max_entries) whatever the paths say; and the last
/// piece ends with the catalog, however few it holds. These are writer
/// parameters, not format constants: a reader checks only a manifest's order
/// and ranges, and two writers cutting differently write Snapshots that read
/// alike.
///
/// A device that changed them would cut ranges it recuts differently from the
/// pieces it kept, which costs uploads and nothing else: the kept pieces are
/// still valid pieces of their ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PiecePolicy {
    /// The fewest Entries a piece holds before a boundary may end it; the
    /// last piece may hold fewer.
    pub min_entries: usize,
    /// The most Entries a piece holds; at least [`min_entries`](Self::min_entries)
    /// and at least one.
    pub max_entries: usize,
    /// One path in this many is a boundary, on average.
    pub boundary_divisor: u64,
}

impl Default for PiecePolicy {
    fn default() -> Self {
        Self {
            min_entries: DEFAULT_MIN_ENTRIES,
            max_entries: DEFAULT_MAX_ENTRIES,
            boundary_divisor: DEFAULT_BOUNDARY_DIVISOR,
        }
    }
}
