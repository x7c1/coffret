//! What the cases over a secret-bearing type check it with (spec: DK-7).

use std::marker::PhantomData;

use zeroize::ZeroizeOnDrop;

/// Accepts only a type that wipes its bytes when it is dropped.
pub(crate) const fn zeroizes_on_drop<T: ZeroizeOnDrop>() {}

/// Answers whether `T` is `Clone`, the way the inventory's assertions do.
pub(crate) struct Probe<T>(PhantomData<T>);

/// What [`Probe`] answers for a type that is not `Clone`.
pub(crate) trait NotClone {
    fn is_clone() -> bool {
        false
    }
}

impl<T> NotClone for Probe<T> {}

impl<T: Clone> Probe<T> {
    pub(crate) fn is_clone() -> bool {
        true
    }
}
