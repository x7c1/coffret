//! The refusals nothing the browser did brought about: this process failing,
//! Storage handing over what does not match, and a Master Key this device no
//! longer holds.

use axum::http::StatusCode;

use coffret_device::Redacted;

use super::{redact, ApiError, CONFLICT, SERVER};

impl ApiError {
    /// A local file this device believed it had could not be read.
    pub fn unreadable(cause: std::io::Error) -> Self {
        Self::server(redact::IoFailure(cause))
    }

    /// Something the server itself could not do, whatever it was.
    ///
    /// One constructor rather than one per site, because this is the one refusal
    /// whose body says nothing about what happened — the browser did nothing and
    /// can do nothing, and what actually went wrong travels as the cause to the
    /// log. Three spellings of that sentence would be three chances for one of
    /// them to start saying more.
    pub(crate) fn server(cause: impl Redacted + Send + Sync + 'static) -> Self {
        Self::could_not_answer().caused_by(cause)
    }

    /// The refusal [`server`](Self::server) answers with, before its cause is
    /// kept: for the classifications in [`from_error`](super::from_error),
    /// which decide the answer from a part of the failure and then keep the
    /// whole of it.
    pub(super) fn could_not_answer() -> Self {
        Self::plain(
            StatusCode::INTERNAL_SERVER_ERROR,
            SERVER,
            "the server could not answer".to_owned(),
        )
    }

    /// The consent flow a reconnect asked for ended before it had a page to
    /// show — a loopback listener that would not bind, most likely — and the
    /// log says which.
    pub(crate) fn consent_not_started() -> Self {
        Self::plain(
            StatusCode::INTERNAL_SERVER_ERROR,
            SERVER,
            "the server could not start asking for Google Drive's permission".to_owned(),
        )
    }

    /// A reconnect asked of a Library whose Storage is reached through no
    /// grant: an S3 bucket's credentials are the machine's, and nothing a
    /// consent page gives would change them.
    ///
    /// `bad_request` at `409`, because the request is one this server reads and
    /// will not do, and the Library is what it conflicts with.
    pub(crate) fn nothing_to_reconnect() -> Self {
        Self::plain(
            StatusCode::CONFLICT,
            "bad_request",
            "this Library's Storage is not reached through a Google Drive permission, so there \
             is nothing to reconnect"
                .to_owned(),
        )
    }

    /// This device can no longer read or write the Library as it stands: a
    /// Master Key epoch was activated, and this device holds only the key that
    /// epoch replaced (spec: CP-5, MR-2).
    ///
    /// Its own kind, because it is the one refusal nothing on this device ends
    /// by waiting or by asking again. A writer whose slot an activation took
    /// stops until it is enrolled in the new epoch, and a device replaying past
    /// one is in the same position: everything after it is sealed under a
    /// Master Key this device was never given (spec: MR-4). Filed among
    /// Storage's failures it would be offered a retry that can only meet it
    /// again; filed among this process's it would say the server broke when
    /// nothing did.
    ///
    /// `409`, and for what it is not. Not `502`: Storage answered, and what it
    /// answered with is exactly what the Library holds. Not `500`: this process
    /// did what it was asked and read the answer correctly. Not a status for a
    /// fault in the request either, since the same request from an enrolled
    /// device is answered. What it conflicts with is the Library's current state
    /// as this device stands in it, which is what `409` says. `declined` and
    /// `refused_placement` share the status and not the meaning, and a caller
    /// tells them apart by the kind it branches on anyway. Not `423`, which is
    /// this server's own lock and is ended by the Passphrase — no Passphrase
    /// ends this.
    ///
    /// The sentence says what the person does next and nothing about which
    /// generation the activation took. The generation is Storage evidence, for
    /// the log where the cause takes it (spec: EL-5), and nobody enrolling a
    /// device again needs a number to do it.
    pub(super) fn epoch() -> Self {
        Self::plain(
            StatusCode::CONFLICT,
            "epoch",
            "this device has to be enrolled in the Library again: the Library's Master Key was \
             replaced, and this device holds only the one before it — enroll it again with the \
             new Recovery Code"
                .to_owned(),
        )
    }

    /// The Library was written before the Journal record or Snapshot schema this
    /// build reads, so nothing of it is read or repaired here (spec: FM-15, FM-16).
    ///
    /// Its own kind rather than `unverified`, because that one says what
    /// Storage holds is not what the Library names — a Library to distrust —
    /// where this one is a Library to make again. And no retry mends it, for
    /// the reason [`epoch`](Self::epoch) gives: what stops it is the Library as
    /// it stands, not the run. `409`, for that reason too: Storage answered,
    /// this process read the answer correctly, and what the request conflicts
    /// with is the Library's format.
    ///
    /// The sentence says what to do and names no schema number: that is for
    /// the log, where the cause takes it.
    pub(super) fn library_predates_format() -> Self {
        Self::plain(
            StatusCode::CONFLICT,
            "library_predates_format",
            "this Library predates this app's format, so nothing of it is read — make it again \
             and bring its files in again"
                .to_owned(),
        )
    }

    /// The Library moved underneath a batch while it was being assembled:
    /// another device committed meanwhile, and either what this one planned no
    /// longer fits what is current (spec: CP-7, CP-18) or it lost the commit
    /// slot on every attempt it makes, every rebase clean (spec: CP-3, CP-4).
    ///
    /// Its own kind, because it is the one commit failure a person ends by
    /// doing something rather than by reading the log: nothing was committed,
    /// and running the same thing again catches up first and plans from the
    /// Library as it now stands. Filed as `server` it would say nothing a
    /// person could act on; filed as `storage` it would say Storage did not
    /// answer, which is false — Storage answered, with another device's head.
    ///
    /// `409`, for the reason [`epoch`](Self::epoch) gives: what the request
    /// conflicts with is the Library's current state. The sentence says what
    /// happened and what to do, and names nothing the commit met — the paths
    /// and Containers it collided over go to the log (spec: EL-1).
    pub(super) fn conflict() -> Self {
        Self::plain(
            StatusCode::CONFLICT,
            CONFLICT,
            "another device changed the Library meanwhile, so nothing was changed — running it \
             again plans from the Library as it is now"
                .to_owned(),
        )
    }

    /// Another run owns this device's pending rows, and the use case refused
    /// this one a second ownership of them (spec: OC-2).
    ///
    /// The server's own three flows take turns at those rows and never meet
    /// this from each other, and no second server serves the Library on this
    /// device (spec: LA-8), so what owns them is `coffret sync` or `coffret
    /// freeze` on the command line, run in the same Library while the desktop
    /// app serves it. Filed as `server` it would say the server
    /// could not answer, which is false — the Index answered, and said the rows
    /// were busy.
    ///
    /// `409 conflict`, and deliberately the kind a Library that moved
    /// underneath a commit is: in both the run committed nothing (spec: CP-1),
    /// what it ran into is a state that changes without this server doing
    /// anything, and the same run started again once that is over goes
    /// through. The explorer offers its retry from a stopped run unless what
    /// stopped it is about this device rather than the run (`epoch`,
    /// `locked`), and `conflict` is a kind it already offers it from — so the
    /// refusal keeps that offer without a kind the explorer has never heard of.
    /// Only the sentence differs, naming where the person can see what owns
    /// the rows — the command line — in the words the sibling `conflict`
    /// sentence uses for what happened and what running it again does.
    pub(super) fn pending_rows_busy() -> Self {
        Self::plain(
            StatusCode::CONFLICT,
            CONFLICT,
            "a sync or a freeze run from the command line owns this device's pending work, so \
             nothing was changed — running it again goes through once that finishes"
                .to_owned(),
        )
    }

    /// What arrived from Storage, or reached it, is not what the Library names
    /// or what this device sent: `502 unverified`.
    ///
    /// One constructor for every flow that meets it, so the kind is spelled
    /// once; the sentence differs with which side of the transfer failed to
    /// match, and is the caller's to say.
    pub(super) fn unverified(message: &str) -> Self {
        Self::plain(StatusCode::BAD_GATEWAY, "unverified", message.to_owned())
    }
}
