/// Why what was typed is not worth reading as a Recovery Code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryCodeDefect {
    /// Nothing, or nothing but spaces, was typed.
    Empty,
    /// It is longer than any Recovery Code.
    TooLong,
}
