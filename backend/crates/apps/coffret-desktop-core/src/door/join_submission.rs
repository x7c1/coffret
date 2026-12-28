use axum::body::Body;
use axum::http::HeaderMap;
use serde::Deserialize;

use super::read_body::read_body;
use super::{Refusal, RefusalReason};
use crate::join::{folder_id, EnteredClientSecret, JoinRefused, JoinRequest};
use crate::{EnteredPassphrase, EnteredRecoveryCode};

/// What a Passphrase window submits to join a Library kept in Google Drive.
///
/// The Recovery Code and the Passphrase, typed twice, are each read from the
/// body straight into the type that wipes it, through its own visitor, with no
/// `String` in between (spec: DK-7).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct JoinSubmission {
    /// The folder's address, or its ID; empty or left out where the Library is
    /// to be found by its Recovery Code.
    #[serde(default)]
    folder: String,
    client_id: String,
    client_secret: EnteredClientSecret,
    recovery_code: EnteredRecoveryCode,
    passphrase: EnteredPassphrase,
    passphrase_again: EnteredPassphrase,
}

impl JoinSubmission {
    /// The submission `body` brings ([`read_body`]).
    pub(super) async fn read(
        headers: &HeaderMap,
        body: Body,
    ) -> Result<Self, (Refusal, RefusalReason)> {
        read_body(headers, body).await
    }

    /// What the join is asked for, once everything that can be checked without
    /// asking anybody has been: the folder and the client first, and only then
    /// the secrets.
    ///
    /// Whether the Recovery Code is one is left to the join itself, which reads
    /// it before it asks for a consent.
    pub(super) fn into_request(self) -> Result<JoinRequest, JoinRefused> {
        let folder_id = match self.folder.trim() {
            "" => None,
            typed => Some(folder_id(typed).ok_or(JoinRefused::NotAFolder)?),
        };
        let client_id = self.client_id.trim();
        if client_id.is_empty() {
            return Err(JoinRefused::NoClient);
        }
        let recovery_code = self
            .recovery_code
            .into_text()
            .map_err(JoinRefused::RecoveryCode)?;
        let passphrase = self.passphrase.into_passphrase();
        let opening = self.passphrase_again.into_passphrase();
        if passphrase.is_empty() {
            return Err(JoinRefused::EmptyPassphrase);
        }
        if passphrase.as_bytes() != opening.as_bytes() {
            return Err(JoinRefused::PassphrasesDiffer);
        }
        Ok(JoinRequest {
            folder_id,
            client_id: client_id.to_owned(),
            client_secret: self.client_secret.into_secret(),
            recovery_code,
            passphrase,
            opening,
        })
    }
}
