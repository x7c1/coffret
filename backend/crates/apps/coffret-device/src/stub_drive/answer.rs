//! What the stub Drive answers each call with.

use google_drive_store::http::{HttpRequest, Method};
use google_drive_store::{DRIVE_API, DRIVE_FILE_SCOPE, GOOGLE_TOKEN_ENDPOINT};

use super::StubFolder;
use crate::stub_bucket::{decoded, objects, range};

/// The status and the body `request` is answered with.
///
/// # Panics
///
/// On a call neither a join nor an open makes, so that a case that came to need
/// one says which.
pub(super) fn answer_to(drive: &StubFolder, request: &HttpRequest) -> (u16, Vec<u8>) {
    let url = request.url.as_str();
    if url.starts_with(GOOGLE_TOKEN_ENDPOINT) {
        let tokens = serde_json::json!({
            "access_token": "ya29.stub-access",
            "expires_in": 3599,
            "refresh_token": "1//stub-refresh",
            "scope": DRIVE_FILE_SCOPE,
        });
        return (200, tokens.to_string().into_bytes());
    }
    let asked = url
        .strip_prefix(DRIVE_API)
        .and_then(|path| path.strip_prefix("/files"))
        .filter(|_| matches!(request.method, Method::Get))
        .unwrap_or_else(|| panic!("the stub Drive does not answer this call: {url}"));
    let (id, query) = asked.split_once('?').unwrap_or((asked, ""));
    match id.strip_prefix('/') {
        None => listing(drive, query),
        Some(id) if id == drive.id() => (
            200,
            serde_json::json!({ "id": id, "name": drive.name() })
                .to_string()
                .into_bytes(),
        ),
        Some(id) if query.contains("alt=media") => content(id, request),
        Some(_) => missing(),
    }
}

/// The objects of the folder a listing asks for, narrowed to the one name it
/// asks for where it asks for one alone.
///
/// Every other narrowing is answered with more than was asked for, which the
/// gateway reads past, as it has to where Drive matches a name loosely.
fn listing(drive: &StubFolder, query: &str) -> (u16, Vec<u8>) {
    let asked = decoded(&query.replace('+', " "));
    let wanted = asked
        .split_once("name = '")
        .and_then(|(_, rest)| rest.split_once('\''))
        .map(|(name, _)| name);
    let objects = objects()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let files: Vec<_> = objects
        .keys()
        .filter_map(|key| Some((key, key.strip_prefix(drive.under())?)))
        .filter(|(_, name)| wanted.is_none_or(|wanted| wanted == *name))
        .map(|(key, name)| serde_json::json!({ "id": id_of(key), "name": name }))
        .collect();
    let answer = serde_json::json!({ "files": files });
    (200, answer.to_string().into_bytes())
}

/// The bytes of the object `id` names, or the range of them asked for.
fn content(id: &str, request: &HttpRequest) -> (u16, Vec<u8>) {
    let objects = objects()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(bytes) = objects
        .iter()
        .find(|(key, _)| id_of(key) == id)
        .map(|(_, bytes)| bytes)
    else {
        return missing();
    };
    let asked = request
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("range"))
        .and_then(|(_, value)| range(value));
    match asked {
        Some((start, end)) => {
            let end = end.min(bytes.len().saturating_sub(1));
            (206, bytes.get(start..=end).unwrap_or_default().to_vec())
        }
        None => (200, bytes.clone()),
    }
}

/// What Drive says of a file that is not there, or that the grant cannot see.
fn missing() -> (u16, Vec<u8>) {
    let refusal = r#"{"error":{"code":404,"message":"File not found."}}"#;
    (404, refusal.as_bytes().to_vec())
}

/// The id the object kept under `key` has here: the key in hex, since an id is
/// one path segment whatever the key holds.
fn id_of(key: &str) -> String {
    key.bytes().map(|byte| format!("{byte:02x}")).collect()
}
