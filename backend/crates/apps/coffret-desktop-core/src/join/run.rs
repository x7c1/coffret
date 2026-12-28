use std::sync::Arc;

use coffret_device::{
    join_library, FoundOnStorage, JoinLibraryRequest, JoinedLibrary, JoinedProvider, Passphrase,
    Redacted, ReferencingPassphrase,
};
use zeroize::Zeroizing;

use super::{refused_line, ConsentUrl, JoinRequest, JoinStage, JoinTurn};
use crate::attempt::attempt;
use crate::door::DoorMode;
use crate::shared::Shared;
use crate::Event;

/// Runs the join `request` asks for through to its end, telling where it stands
/// on the way, and opens the Library with the Passphrase just chosen
/// (spec: LA-50).
///
/// Cancelling drops the join's future, which clears away what it had built. Its
/// last step puts the Library on the device with no `await` in it, so a cancel
/// leaves either nothing or the whole Library; a Library left that way is not
/// opened.
pub(super) async fn run(turn: JoinTurn, token: Zeroizing<String>, request: JoinRequest) {
    let JoinRequest {
        folder_id,
        client_id,
        client_secret,
        recovery_code,
        passphrase,
        opening,
    } = request;
    // The turn is taken by now, and `Desktop::retire` ends the tokens before it
    // cancels the join under way: where the token still stands, that cancel is
    // yet to come, and will find this join.
    if turn.shared.windows.admit(&token).is_none() {
        return turn.settle(cancelled());
    }
    let provider = JoinedProvider::Drive {
        folder_id,
        client_id,
        client_secret,
        account: None,
    };
    let joined = tokio::select! {
        biased;
        () = turn.cancelled() => None,
        joined = join(&turn.shared, provider, recovery_code, passphrase) => Some(joined),
    };
    let joined = match joined {
        Some(Ok(joined)) => joined,
        Some(Err(refused)) => {
            tracing::warn!(
                error = %refused.redacted(),
                "a Library could not be joined from a Passphrase window",
            );
            return turn.settle(JoinStage::Refused {
                message: refused_line(&refused).to_owned(),
            });
        }
        None => return turn.settle(cancelled()),
    };

    if let Some(message) = notice(&joined) {
        turn.shared.joins.move_to(JoinStage::Notice { message });
        if !turn.acknowledged().await {
            return turn.settle(JoinStage::Idle);
        }
    }
    open(turn, &token, &joined, opening).await;
}

/// Where a join given up with nothing of it left on the device ends.
fn cancelled() -> JoinStage {
    JoinStage::Refused {
        message: "The join was cancelled.".to_owned(),
    }
}

/// The device crate's join, with the consent page's URL held for the shell to
/// ask for while the consent is waited for.
async fn join(
    shared: &Arc<Shared>,
    provider: JoinedProvider,
    recovery_code: Zeroizing<String>,
    passphrase: Passphrase,
) -> coffret_device::Result<JoinedLibrary> {
    let request = JoinLibraryRequest {
        provider,
        // The device holds no Library, so there is none whose Passphrase could
        // be asked for.
        referencing_passphrase: ReferencingPassphrase::unasked(),
    };
    join_library(
        request,
        move || Ok(recovery_code),
        move || Ok(passphrase),
        |url| {
            shared.joins.wait_for_consent(ConsentUrl::new(url));
            // A kind alone: the shell asks for the URL through a call of its
            // own (spec: LA-51).
            shared.events.send(Event::ConsentWaiting);
            Waited(shared)
        },
    )
    .await
}

/// The wait for the consent, which the join lets go of as it ends.
struct Waited<'a>(&'a Shared);

impl Drop for Waited<'_> {
    fn drop(&mut self) {
        self.0.joins.consent_answered();
    }
}

/// What the person has to be told of a Library that was joined, if anything:
/// what the command line says of the same join, and that the folder's objects
/// did not say what the Library is called.
///
/// The last is a Library whose objects could not be read: the join stands, since
/// what stopped the reading may be the network's, and the explorer would open on
/// an empty Library with nobody told why. That the code may be another Library's
/// is said only where it did not open the Keyring: a code that did is the
/// Library's own.
fn notice(joined: &JoinedLibrary) -> Option<String> {
    let nothing_yet = (joined.found == FoundOnStorage::NothingYet).then(|| {
        "The folder holds nothing of this Library yet. That is usual for a Library an earlier \
         version of Coffret created and no device has synced since. If you expected files, check \
         the folder in Google Drive."
            .to_owned()
    });
    let nameless = (joined.found == FoundOnStorage::TheLibrary && joined.settings.name.is_none())
        .then(|| {
            if joined.code_opened {
                "The Library's name could not be read from its folder. Coffret tries again each \
                 time it opens the Library. If the Library goes on having no name and looking \
                 empty, Coffret's log says why."
            } else {
                "The Library's name could not be read from its folder, and the Recovery Code could \
                 not be checked against the Library either. Coffret tries again each time it opens \
                 the Library. If the Library goes on having no name and looking empty, the code \
                 may be another Library's: Coffret's install guide says how to join again."
            }
            .to_owned()
        });
    let found = joined
        .findings
        .iter()
        .map(|finding| crate::refusal_line::as_sentence(&finding.to_string()));
    let lines: Vec<String> = nothing_yet
        .into_iter()
        .chain(nameless)
        .chain(found)
        .collect();
    (!lines.is_empty()).then(|| lines.join(" "))
}

/// Opens the Library just joined, along the path a window's own submission
/// takes, and ends the window's token as that does (spec: LA-24).
async fn open(turn: JoinTurn, token: &str, joined: &JoinedLibrary, passphrase: Passphrase) {
    let shared = Arc::clone(&turn.shared);
    if !shared.joins.opens() {
        return turn.settle(JoinStage::Idle);
    }
    let _opening = shared.opening.lock().await;
    let library = joined.settings.library_id.to_hex();
    match attempt(
        Arc::clone(&shared),
        DoorMode::Open,
        Some(library),
        passphrase,
    )
    .await
    {
        Ok(_) => {
            shared.windows.succeeded(token);
            turn.settle(JoinStage::Ended);
        }
        Err(refused) => {
            tracing::warn!(
                error = %refused.evidence(),
                "a Library was joined from a Passphrase window and could not be opened",
            );
            turn.settle(JoinStage::Unopened {
                message: refused.line(),
            });
        }
    }
}
