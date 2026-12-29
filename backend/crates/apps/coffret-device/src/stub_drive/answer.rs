//! What the stub Drive answers each call with.

use google_drive_store::http::{HttpRequest, Method};
use google_drive_store::{DRIVE_API, DRIVE_FILE_SCOPE, GOOGLE_TOKEN_ENDPOINT};

use super::{StubDrive, StubFolder};
use crate::stub_bucket::{decoded, objects, range};

/// The status and the body `request` is answered with.
///
/// # Panics
///
/// On a call neither a join nor an open makes, so that a case that came to need
/// one says which.
pub(super) fn answer_to(drive: &StubDrive, request: &HttpRequest) -> (u16, Vec<u8>) {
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
    let Some(id) = id.strip_prefix('/') else {
        return listing(drive, query);
    };
    if let Some(folder) = drive.folders().iter().find(|folder| folder.id() == id) {
        return (200, described(folder).to_string().into_bytes());
    }
    if !query.contains("alt=media") {
        return missing();
    }
    let withheld = key_of(id).is_some_and(|key| {
        drive.folders().iter().any(|folder| {
            key.strip_prefix(folder.under())
                .is_some_and(|name| folder.withholds(name))
        })
    });
    if withheld {
        return refused();
    }
    content(id, request)
}

/// The page a listing asks for: of one folder's objects where it names a
/// parent, and of the account's folders where it names none.
fn listing(drive: &StubDrive, query: &str) -> (u16, Vec<u8>) {
    let parameter = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| decoded(&value.replace('+', " ")))
    };
    let asked = parameter("q").expect("every listing coffret asks for has a query");
    match asked.split_once(" in parents") {
        Some((parent, _)) => {
            let parent = parent.trim_matches('\'');
            match drive.folders().iter().find(|folder| folder.id() == parent) {
                Some(folder) => objects_of(folder, &asked),
                None => missing(),
            }
        }
        None => folders(drive, &asked, parameter("pageToken")),
    }
}

/// One page of the account's folders, carrying on from `page`.
///
/// The trash is left out where the listing leaves it out. The name it narrows
/// by is not looked at: Drive matches one loosely, and what is listed for no
/// reason is what the caller has to pass over.
fn folders(drive: &StubDrive, asked: &str, page: Option<String>) -> (u16, Vec<u8>) {
    let start: usize = page.map_or(0, |token| {
        token.parse().expect("a page token is one this Drive gave")
    });
    let listed: Vec<_> = drive
        .folders()
        .iter()
        .filter(|folder| !(folder.is_trashed() && asked.contains("trashed = false")))
        .collect();
    let end = start.saturating_add(drive.page_size()).min(listed.len());
    let files: Vec<_> = listed[start..end]
        .iter()
        .map(|folder| described(folder))
        .collect();
    let mut answer = serde_json::json!({ "files": files });
    if end < listed.len() {
        answer["nextPageToken"] = serde_json::json!(end.to_string());
    }
    (200, answer.to_string().into_bytes())
}

/// A folder as Drive describes it.
fn described(folder: &StubFolder) -> serde_json::Value {
    serde_json::json!({ "id": folder.id(), "name": folder.name() })
}

/// The objects of `folder`, narrowed to the one name the listing asks for where
/// it asks for one alone.
///
/// Every other narrowing is answered with more than was asked for, which the
/// gateway reads past, as it has to where Drive matches a name loosely.
fn objects_of(folder: &StubFolder, asked: &str) -> (u16, Vec<u8>) {
    let wanted = asked
        .split_once("name = '")
        .and_then(|(_, rest)| rest.split_once('\''))
        .map(|(name, _)| name);
    let objects = objects()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let files: Vec<_> = objects
        .keys()
        .filter_map(|key| Some((key, key.strip_prefix(folder.under())?)))
        .filter(|(_, name)| folder.has(name))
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

/// What Drive says of a file it will not hand over.
fn refused() -> (u16, Vec<u8>) {
    let refusal = r#"{"error":{"code":403,"message":"The file is withheld."}}"#;
    (403, refusal.as_bytes().to_vec())
}

/// The id the object kept under `key` has here: the key in hex, since an id is
/// one path segment whatever the key holds.
fn id_of(key: &str) -> String {
    key.bytes().map(|byte| format!("{byte:02x}")).collect()
}

/// The key of the object `id` names ([`id_of`]), where the bucket holds one.
fn key_of(id: &str) -> Option<String> {
    let objects = objects()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    objects.keys().find(|key| id_of(key) == id).cloned()
}
