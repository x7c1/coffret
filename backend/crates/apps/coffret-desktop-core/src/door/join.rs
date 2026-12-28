//! What a window joins a Library through (spec: LA-50): the submission, which
//! is answered as soon as the join has begun, and the calls it then makes while
//! the join goes on.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::Json;
use zeroize::Zeroizing;

use super::fences::presented_token;
use super::{Door, JoinSubmission, Refusal};
use crate::join::begin;
use crate::Event;

/// `POST /join`: begins a join, and answers with where it stands.
///
/// It passes what `POST /submit` does, in the same order, and a submission
/// refused here counts against the window's token as one refused there does
/// (spec: LA-24). What the join meets once it has begun is no refusal of the
/// submission: the window learns of it from [`stands`], and it counts against
/// nothing.
pub(super) async fn submit(State(door): State<Arc<Door>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let token = match door.admits_call(&parts.headers) {
        Ok(token) => token,
        Err((refusal, reason, ended)) => return refusal.answer(reason, ended),
    };
    let submission = match JoinSubmission::read(&parts.headers, body).await {
        Ok(submission) => submission,
        Err((refusal, reason)) => return refusal.answer(reason, door.refused(token)),
    };
    let begun = match submission.into_request() {
        Err(refused) => Err(refused),
        Ok(request) => {
            let _turn = door.shared.opening.lock().await;
            // Looked at again once the turn is taken, as `POST /submit` does.
            // The window's mode is not checked: one opened to unlock is refused
            // by `begin`, since the Library it would unlock is on this device.
            if door.shared.windows.admit(token).is_none() {
                return Refusal::AuthenticationRequired.answer("token", true);
            }
            begin(&door.shared, Zeroizing::new(token.to_owned()), request)
        }
    };
    match begun {
        Ok(()) => door.stands(),
        Err(refused) => {
            let word = refused.word();
            Refusal::Join(refused).answer(word, door.refused(token))
        }
    }
}

/// `GET /join`: where the join stands. A look, and counts as no attempt.
pub(super) async fn stands(State(door): State<Arc<Door>>, request: Request) -> Response {
    let headers = request.headers();
    if let Err(fence) = door.admits_look(headers) {
        return Refusal::OriginRefused.answer(fence, false);
    }
    if door.admitted(headers).is_none() {
        return Refusal::AuthenticationRequired.answer("token", true);
    }
    door.stands()
}

/// `POST /join/consent`: has the shell open the consent page again, where the
/// join waits for the consent. The window is never given its URL
/// (spec: LA-51).
pub(super) async fn show_consent(State(door): State<Arc<Door>>, request: Request) -> Response {
    if let Err((refusal, reason, ended)) = door.admits_call(request.headers()) {
        return refusal.answer(reason, ended);
    }
    if door.shared.joins.consent().is_some() {
        door.shared.events.send(Event::ConsentWaiting);
    }
    door.stands()
}

/// `POST /join/acknowledge`: the person has read what the join had to tell
/// them, and the Library is to be opened.
pub(super) async fn acknowledge(State(door): State<Arc<Door>>, request: Request) -> Response {
    if let Err((refusal, reason, ended)) = door.admits_call(request.headers()) {
        return refusal.answer(reason, ended);
    }
    door.shared.joins.acknowledge();
    door.stands()
}

/// `POST /join/cancel`: gives the join up, and answers once nothing of it is
/// left on the device.
pub(super) async fn cancel(State(door): State<Arc<Door>>, request: Request) -> Response {
    if let Err((refusal, reason, ended)) = door.admits_call(request.headers()) {
        return refusal.answer(reason, ended);
    }
    door.shared.joins.cancel().await;
    door.stands()
}

impl Door {
    /// The token of the window that makes a call, where the call passes the
    /// fences every submission does up to its body: the door's own `Origin`,
    /// `Sec-Fetch-Site: same-origin`, and a token the door holds. What it is
    /// refused with otherwise, for which reason, and whether the token is gone;
    /// none of these counts against a window.
    fn admits_call<'a>(
        &self,
        headers: &'a HeaderMap,
    ) -> Result<&'a str, (Refusal, &'static str, bool)> {
        self.admits_submission(headers)
            .map_err(|fence| (Refusal::OriginRefused, fence, false))?;
        self.admitted(headers)
            .ok_or((Refusal::AuthenticationRequired, "token", true))
    }

    /// The token `headers` present, where it is one the door holds.
    fn admitted<'a>(&self, headers: &'a HeaderMap) -> Option<&'a str> {
        let token = presented_token(headers)?;
        self.shared.windows.admit(token).map(|_| token)
    }

    /// Where the join stands, as an answer.
    fn stands(&self) -> Response {
        Json(self.shared.joins.stage()).into_response()
    }
}
