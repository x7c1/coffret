//! How a coffret process starts.
//!
//! Two things happen before any binary over [`coffret_device`] does what it was
//! run for: the events it is about to emit are pointed at a file, and — for
//! anything that opens a Library — a Passphrase is asked for. Both are the same
//! in every binary, and neither belongs to any of them.
//!
//! They were the command line's until there was a second binary. Two copies
//! would drift the first time either changed, and what they would drift about is
//! not cosmetic: where a run's evidence is kept, and how a Passphrase is read
//! from a terminal without echoing it or leaving it in a shell history.
//!
//! It is above the domain rather than in it, for the reason the binaries are.
//! [`logging`] installs a subscriber, which only whatever *builds* an
//! application may do — a library crate emits and never installs. [`passphrase`]
//! reads a terminal, which is the shell's half of the callback
//! [`open_library`](coffret_device::open_library) takes: the device layer calls
//! it only once every refusal that needs no key has passed, so a Library that is
//! not on this device costs nobody a prompt. [`recovery_code`] is that same
//! half of the callback [`join_library`](coffret_device::join_library) takes,
//! and a module of its own rather than a second reader inside [`passphrase`]
//! because the two secrets are bounded and refused differently.
//!
//! Guarding those two secrets against the command line takes two modules,
//! because a secret can be typed into it in two shapes and the argument parser
//! would quote either. [`stdin_flags`] runs before a single argument has been
//! parsed: the flags that select those readers take no value, and a value typed
//! after one is recognised by the flag standing in front of it.
//! [`parser_refusal`] runs on the other side of parsing, where a secret typed
//! as a bare argument — with no flag in front of it to recognise — can only be
//! caught in what the parser answered. Both say what to give instead, and
//! neither repeats what was typed.
//!
//! What the readers and the log can fail at is [`Error`], this crate's own: a
//! secret that was not given, named by the check it failed, and a log that
//! could not be started. A reader hands it to the device layer whole, as the
//! cause of the refusal that layer has for a secret nobody gave.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod error;
pub use error::{Error, Result, Secret, Source};

pub mod logging;

pub mod parser_refusal;
pub mod passphrase;
pub mod recovery_code;
pub mod stdin_flags;
#[cfg(test)]
mod terminal_prompts;
pub mod which_library;
