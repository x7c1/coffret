/// One live Keyring segment, by the generation and set digest its replicas'
/// names carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub generation: u64,
    pub set_digest: String,
    pub replica_count: u64,
}

impl Segment {
    /// Whether a replica of generation `generation` and digest `set_digest`
    /// is one of this segment's.
    pub fn holds(&self, generation: u64, set_digest: &str) -> bool {
        self.generation == generation && self.set_digest == set_digest
    }
}
