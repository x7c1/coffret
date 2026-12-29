use std::sync::Arc;

use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use axum::Json;
use coffret_device::LibraryDir;
use serde::Serialize;

use super::fences::presented_token;
use super::{Door, DoorMode, Refusal};
use crate::join::JoinStage;
use crate::{libraries, Error, ListedLibrary, Result};

/// What a window is shown: which mode it was opened in, and the Libraries it
/// may choose between, the one it unlocks, or, on a device that holds none,
/// that it may join one and where a join already under way stands
/// (spec: LA-50).
#[derive(Serialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
enum Described {
    Open { libraries: Vec<ListedLibrary> },
    Unlock { library: Option<ListedLibrary> },
    Join { join: JoinStage },
}

/// `GET /window`: what the window that presents its token is opened to do
/// (spec: LA-22).
///
/// Behind the token, so that what is on this device is told only to a window
/// the shell opened. Looking counts as no attempt.
pub(super) async fn describe(State(door): State<Arc<Door>>, request: Request) -> Response {
    let headers = request.headers();
    if let Err(fence) = door.admits_look(headers) {
        return Refusal::OriginRefused.answer(fence, false);
    }
    let Some(mode) = presented_token(headers).and_then(|token| door.shared.windows.admit(token))
    else {
        return Refusal::AuthenticationRequired.answer("token", true);
    };
    let described = match mode {
        DoorMode::Open => match to_open(&door) {
            Ok(described) => described,
            Err(error) => {
                tracing::warn!(
                    error = %crate::refusal_evidence(&error),
                    "the Libraries on this device could not be listed for a Passphrase window",
                );
                return Refusal::LibrariesUnread.answer("libraries", false);
            }
        },
        DoorMode::Unlock => Described::Unlock {
            library: door.shared.served().map(|opened| ListedLibrary {
                id: opened.state.library_id().to_hex(),
                name: opened.state.name.clone(),
                needs_attention: false,
            }),
        },
    };
    Json(described).into_response()
}

/// What a window opened to open a Library is shown: the Libraries on this
/// device, or the form that joins one where there is none.
///
/// A join under way is shown as one even once it has put its Library here, so
/// that a window loaded afresh meanwhile takes up where the last one was. A
/// device holding a Library none of whose settings can be read has a Library,
/// and is offered no join.
fn to_open(door: &Door) -> Result<Described> {
    let joins = &door.shared.joins;
    let holds_none = || {
        LibraryDir::on_this_device()
            .map(|held| held.is_empty())
            .map_err(|cause| Error::LibrariesUnlisted { cause })
    };
    if joins.under_way() || holds_none()? {
        return Ok(Described::Join {
            join: joins.stage(),
        });
    }
    Ok(Described::Open {
        libraries: libraries()?,
    })
}
