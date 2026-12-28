use super::Desktop;

impl Desktop {
    /// Discards every browser session, launch ticket and door token, and gives
    /// up a join under way: what the shell does as it quits (spec: LA-18,
    /// LA-23, LA-50).
    ///
    /// The tokens first, so that no window begins another join behind it.
    pub fn retire(&self) {
        self.shared.retire();
        self.cancel_join();
    }
}
