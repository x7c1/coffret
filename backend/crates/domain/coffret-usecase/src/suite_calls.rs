//! The Storage calls the contract suites make for themselves, made patiently.
//!
//! A case does two kinds of thing with the store it is handed. It drives the
//! code under test, which brings its own retry behaviour, and it reads what that
//! code left — a listing, an object's bytes — or uploads a fixture for it to
//! find. The second kind is the suite's own bookkeeping, and a provider that
//! throttles it says nothing about the contract: Google Drive caps the query
//! cost one user may spend in a minute, and a run whose cases share one account
//! reaches that cap from the suites' reads alone. So those calls wait out a
//! refusal Storage gave as throttling ([`Error::RateLimited`]) and try again, a
//! bounded number of times, and then fail the case.
//!
//! Only throttling, and only these calls. A transport failure or an outage is
//! reported at once, and the code under test keeps whatever its own policy
//! does. Where Storage never throttles, as in memory, the calls behave exactly
//! as plain ones.

use std::future::Future;
use std::time::Duration;

use crate::error::{Error, Result};
use crate::retry::RetryPolicy;

/// How many attempts one of the suite's own calls is worth, the first included.
const ATTEMPTS: u32 = 8;

/// The first wait's upper end, doubling with each wait after it.
const BASE_BACKOFF: Duration = Duration::from_secs(2);

/// The longest single wait: Drive's quota is counted per minute, so a wait of
/// a minute is one that a refused call has every reason to sit out.
const WAIT_CEILING: Duration = Duration::from_secs(60);

/// The longest one call may spend waiting before the case fails.
const TOTAL_WAIT: Duration = Duration::from_secs(300);

/// Runs one of the suite's own Storage calls, trying it again after a wait
/// each time Storage refuses it as throttling, until the bounds run out.
///
/// `operation` names the call for the event the policy emits if it gives up.
/// `attempt` produces a fresh call each time, so an upload hands each attempt
/// a stream of its own.
pub(crate) async fn patiently<T, A, F>(operation: &'static str, attempt: A) -> Result<T>
where
    A: FnMut() -> F,
    F: Future<Output = Result<T>>,
{
    policy().run_while(operation, throttled, attempt).await
}

/// The bounds [`patiently`] keeps to.
fn policy() -> RetryPolicy {
    RetryPolicy::default()
        .with_attempts(ATTEMPTS)
        .with_base_backoff(BASE_BACKOFF)
        .with_wait_ceiling(WAIT_CEILING)
        .with_total_wait(TOTAL_WAIT)
}

/// Whether Storage refused a call as throttling.
fn throttled(error: &Error) -> bool {
    matches!(error, Error::RateLimited { .. })
}

#[cfg(test)]
mod tests;
