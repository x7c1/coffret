use axum::body::Body;
use axum::http::HeaderMap;
use serde::Deserialize;

use super::read_body::read_body;
use super::{Refusal, RefusalReason};
use crate::EnteredPassphrase;

/// What a Passphrase window submits: the Library to open, in the window's open
/// mode, and the Passphrase.
///
/// The Passphrase is read from the body straight into an
/// [`EnteredPassphrase`], through its own visitor, with no `String` in
/// between (spec: DK-7).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Submission {
    #[serde(default)]
    pub(crate) library: Option<String>,
    pub(crate) passphrase: EnteredPassphrase,
}

impl Submission {
    /// The submission `body` brings ([`read_body`]).
    pub(crate) async fn read(
        headers: &HeaderMap,
        body: Body,
    ) -> Result<Self, (Refusal, RefusalReason)> {
        read_body(headers, body).await
    }
}

#[cfg(test)]
mod tests {
    use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE};
    use axum::http::HeaderValue;

    use super::super::read_body::MAX_BODY_BYTES;
    use super::*;

    fn json_headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers
    }

    async fn read(body: &'static str) -> Result<Submission, (Refusal, RefusalReason)> {
        Submission::read(&json_headers(), Body::from(body)).await
    }

    // DK-7: the body is read straight into the inventory type. The field's
    // type is `EnteredPassphrase`, so there is no `String` to have been made on
    // the way; the bytes are the ones the window sent, an escaped one included.
    #[tokio::test]
    async fn the_passphrase_is_read_straight_into_the_inventory_type() {
        let submission = read(r#"{"library":"home","passphrase":"correct \"horse\""}"#)
            .await
            .unwrap();
        assert_eq!(submission.library.as_deref(), Some("home"));
        let entered: EnteredPassphrase = submission.passphrase;
        assert_eq!(entered.into_passphrase().as_bytes(), b"correct \"horse\"");
    }

    // LA-22: a body that says it is too large is refused before it is read,
    // and one that turns out to be is refused where it passes the bound.
    #[tokio::test]
    async fn an_over_limit_body_is_refused() {
        let mut headers = json_headers();
        headers.insert(CONTENT_LENGTH, HeaderValue::from(MAX_BODY_BYTES + 1));
        let declared = Submission::read(&headers, Body::from("{}")).await;
        assert!(matches!(declared, Err((Refusal::BodyTooLarge, _))));

        let long = format!(r#"{{"passphrase":"{}"}}"#, "a".repeat(MAX_BODY_BYTES));
        let undeclared = Submission::read(&json_headers(), Body::from(long)).await;
        assert!(matches!(undeclared, Err((Refusal::BodyTooLarge, _))));
    }

    #[tokio::test]
    async fn anything_but_a_json_submission_is_refused() {
        let plain = Submission::read(&HeaderMap::new(), Body::from("{}")).await;
        assert!(matches!(plain, Err((Refusal::NotJsonContent, _))));
        for body in [
            "",
            "{}",
            r#"{"passphrase":7}"#,
            r#"{"passphrase":"a","extra":1}"#,
        ] {
            assert!(
                matches!(read(body).await, Err((Refusal::NotJson, _))),
                "{body}"
            );
        }
    }
}
