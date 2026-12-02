//! What an open found of the committed Keyring, said by the first file
//! request over the Library it opened, whatever that request comes to
//! (spec: KL-15, LA-33).
//!
//! An open that catches its catalog up keeps the envelopes it read, so the
//! fetches after it read no replica, and a set it found short is said by the
//! first run over the Library that says what the Keyring was found to be. On
//! a server that is the first file request: one that places its file, and one
//! whose Entry is declined.

use coffret_model::Generation;
use coffret_usecase::commit::ShortKeyring;
use serde_json::{json, Value};

use crate::support::{bytes, json as body_of, Served};

/// A set of three, one position of it established as lost.
fn short() -> ShortKeyring {
    ShortKeyring::new(Generation::FIRST, 3, 1, 0)
}

/// What the work answer says of [`short`].
fn degraded() -> Value {
    json!({
        "path": null,
        "message": "the Library's Keyring is degraded: some of its replicas are missing or \
                    unreadable. Files still open, and the next run that writes to the \
                    Library repairs it",
        "reason": "keyring_degraded",
    })
}

/// The work answer's own findings, without the number and the moment each
/// was heard under.
async fn found(served: &Served) -> Vec<Value> {
    let (_, work) = body_of(served.get("/api/work").await).await;
    work["findings"]
        .as_array()
        .expect("the work answer carries the findings of reads")
        .iter()
        .map(|finding| {
            let mut finding = finding.clone();
            let fields = finding.as_object_mut().expect("a finding is an object");
            fields.remove("id");
            fields.remove("at");
            finding
        })
        .collect()
}

// KL-15, LA-33: a read ahead that places its file is answered the moment the
// Entry is on disk, before its run ends; what the open found goes with that
// answer, and is said once.
#[tokio::test]
async fn a_read_ahead_placed_says_what_the_open_found() {
    let served = Served::library().await;
    served.reopen_having_found(short());

    let answer = served
        .get("/api/file?path=albums/cover.png&fill=false")
        .await;
    assert_eq!(answer.status(), 200);
    served.fill_idle().await;
    assert_eq!(found(&served).await, [degraded()]);

    let again = served
        .get("/api/file?path=albums/2026/spring.jpg&fill=false")
        .await;
    assert_eq!(again.status(), 200);
    assert_eq!(bytes(again).await, b"spring");
    served.fill_idle().await;
    assert_eq!(found(&served).await, [degraded()], "said once");
}

// KL-15, LA-33: a file request whose Entry is declined is still the
// first fetch over the Library, so the work answer says what the open found;
// the refusal itself is the one a declined Entry is always answered with.
#[tokio::test]
async fn a_declined_file_says_what_the_open_found() {
    let served = Served::library().await;
    let placed = served.get("/api/file?path=books/page-001.png").await;
    assert_eq!(placed.status(), 200);
    served.fill_idle().await;
    std::fs::remove_file(served.local_path("books/page-001.png"))
        .expect("the placed file can be deleted the way a person would");
    served.reopen_having_found(short());

    let (status, refusal) = body_of(served.get("/api/file?path=books/page-001.png").await).await;
    assert_eq!(status, 409, "{refusal}");
    assert_eq!(refusal["error"], "declined");
    assert_eq!(refusal["reason"], "surfaced");
    assert_eq!(refusal["surfaced"], "LocallyChanged");
    assert_eq!(found(&served).await, [degraded()]);

    let (status, _) = body_of(served.get("/api/file?path=books/page-001.png").await).await;
    assert_eq!(status, 409);
    assert_eq!(found(&served).await, [degraded()], "said once");
}
