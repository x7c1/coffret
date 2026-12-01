/// One piece the kept manifest lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// The generation of the checkpoint that first wrote it.
    pub generation: u64,
    pub digest: String,
    /// The generation of the checkpoint whose manifest lists it.
    pub list_generation: u64,
}

impl Piece {
    /// Its object name.
    pub fn name(&self) -> String {
        format!("piece-{}-{}.cfrt", self.generation, self.digest)
    }
}
