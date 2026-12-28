use std::future::poll_fn;
use std::pin::Pin;
use std::time::Duration;

use axum::body::Body;
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::HeaderMap;
use http_body::Body as _;
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use super::{Refusal, RefusalReason};

/// How many bytes of body a submission may bring: room for a long Passphrase
/// and a Library's name, or for everything a join asks for, and far short of
/// anything a person types (spec: LA-22).
pub(crate) const MAX_BODY_BYTES: usize = 4 * 1024;

/// How long reading a submission's body may take, as reading a request to the
/// explorer host's `/auth` may (spec: LA-19).
const READ_DEADLINE: Duration = Duration::from_secs(5);

/// The submission `body` brings, refused where `headers` do not say it is
/// JSON, where it says or turns out to be more than [`MAX_BODY_BYTES`],
/// where it takes too long to arrive, and where it is not a `T`.
///
/// The body is gathered into a buffer that is wiped when it is dropped,
/// reserved at its bound so that it never grows and leaves an unwiped copy
/// behind, and read from there. The frames it arrives in are the network
/// stack's, outside the claim (spec: DK-7).
pub(super) async fn read_body<T: DeserializeOwned>(
    headers: &HeaderMap,
    body: Body,
) -> Result<T, (Refusal, RefusalReason)> {
    if !is_json(headers) {
        return Err((Refusal::NotJsonContent, "content_type".into()));
    }
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok())
        .map(|length| length.trim().parse::<u64>());
    match declared {
        Some(Ok(length)) if length <= MAX_BODY_BYTES as u64 => {}
        None => {}
        Some(_) => return Err((Refusal::BodyTooLarge, "body_bytes".into())),
    }
    let gathered = tokio::time::timeout(READ_DEADLINE, gather(body))
        .await
        .map_err(|_| (Refusal::TooSlow, "body_deadline".into()))??;
    // The category the reader filed the failure under (`classify`), and
    // never the error itself: its rendering may quote the body
    // (spec: EL-1, EL-4).
    serde_json::from_slice(&gathered)
        .map_err(|error| (Refusal::NotJson, RefusalReason::unread_json("body", &error)))
}

/// Every byte of `body`, up to [`MAX_BODY_BYTES`], into a buffer that is
/// wiped when it is dropped.
async fn gather(mut body: Body) -> Result<Zeroizing<Vec<u8>>, (Refusal, RefusalReason)> {
    let mut gathered = Zeroizing::new(Vec::with_capacity(MAX_BODY_BYTES));
    while let Some(frame) = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
        let frame = frame.map_err(|error| {
            (
                Refusal::NotJson,
                RefusalReason::broken_frame("body_broken", &error),
            )
        })?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        if gathered.len() + data.len() > MAX_BODY_BYTES {
            return Err((Refusal::BodyTooLarge, "body_bytes".into()));
        }
        gathered.extend_from_slice(&data);
    }
    Ok(gathered)
}

/// Whether `headers` say the body is JSON: `application/json`, with or
/// without parameters.
fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|essence| essence.trim().eq_ignore_ascii_case("application/json"))
}
