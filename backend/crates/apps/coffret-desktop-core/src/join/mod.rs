//! Joining a Library kept in Google Drive from the Passphrase window, where the
//! device holds none (spec: LA-50).
//!
//! The flow is the device crate's `join_library`, the one the command line
//! runs. What is here is what a window needs around it: a submission answered
//! at once while the join goes on ([`begin()`]), where it stands for the window
//! to ask after ([`Joins`]), its consent page held for the shell to open, and
//! its end: the Library opened with the Passphrase just chosen, or a sentence
//! that names no place and nothing entered.

mod begin;
pub(crate) use begin::begin;

mod consent_url;
pub use consent_url::ConsentUrl;

mod entered_client_secret;
pub(crate) use entered_client_secret::EnteredClientSecret;

mod folder_address;
pub(crate) use folder_address::folder_id;

mod join_refused;
pub(crate) use join_refused::JoinRefused;

mod join_request;
pub(crate) use join_request::JoinRequest;

mod join_stage;
pub(crate) use join_stage::JoinStage;

mod join_turn;
use join_turn::JoinTurn;

mod joins;
pub(crate) use joins::Joins;

mod refused_line;
use refused_line::refused_line;

mod run;
use run::run;

mod signal;
use signal::Signal;
