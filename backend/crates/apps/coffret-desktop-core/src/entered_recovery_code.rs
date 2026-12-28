use std::fmt;

use serde::de::{self, Deserialize, Deserializer, Visitor};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::RecoveryCodeDefect;

/// The most a Recovery Code may be, in bytes, as typed: more than twice the
/// code in its grouped spelling, and what the command line takes on one line
/// (spec: DK-10).
const MAX_BYTES: usize = 256;

/// The Recovery Code as a Passphrase window hands it to the app: the one point
/// where coffret's own code receives it, and so where DK-7's claim over it
/// begins.
///
/// The counterpart of [`EnteredPassphrase`](crate::EnteredPassphrase) for the
/// other secret a window takes, and for the same reasons: it is read from the
/// body of the door's `POST` (spec: LA-22) straight into a buffer that is
/// wiped when it is dropped, with no `String` in between, under the same one
/// exception for what the JSON parser has to unescape. No Recovery Code holds a
/// character JSON escapes.
///
/// One longer than any code is not kept at all: only that it was too long is,
/// so that the refusal can say so (spec: DK-10).
///
/// It is on the secret-bearing inventory in `coffret_model::MasterKey`'s
/// module. It is not `Clone`, and it has no `Debug` or `Display`.
pub struct EnteredRecoveryCode(Entered);

/// What was typed, or why none of it was kept.
enum Entered {
    Typed(Zeroizing<String>),
    TooLong,
}

impl EnteredRecoveryCode {
    /// The text typed, moved out for the join that reads the code from it.
    ///
    /// Whether it *is* a Recovery Code is the join's to say, as it is wherever
    /// a join is asked for (spec: KD-11).
    pub fn into_text(self) -> Result<Zeroizing<String>, RecoveryCodeDefect> {
        match self.0 {
            Entered::TooLong => Err(RecoveryCodeDefect::TooLong),
            Entered::Typed(text) if text.trim().is_empty() => Err(RecoveryCodeDefect::Empty),
            Entered::Typed(text) => Ok(text),
        }
    }
}

// The one variant that holds anything holds it in a buffer that wipes itself.
impl ZeroizeOnDrop for EnteredRecoveryCode {}

impl<'de> Deserialize<'de> for EnteredRecoveryCode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_string(RecoveryCodeVisitor)
    }
}

/// Reads a string argument into an [`EnteredRecoveryCode`].
struct RecoveryCodeVisitor;

impl Visitor<'_> for RecoveryCodeVisitor {
    type Value = EnteredRecoveryCode;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the Recovery Code, as a string")
    }

    // What the door's body offers: a string borrowed from the buffer it was
    // gathered into, copied here into the buffer that is wiped, and only where
    // it is short enough to be a code.
    fn visit_str<E: de::Error>(self, typed: &str) -> Result<Self::Value, E> {
        if typed.len() > MAX_BYTES {
            return Ok(EnteredRecoveryCode(Entered::TooLong));
        }
        Ok(EnteredRecoveryCode(Entered::Typed(Zeroizing::new(
            typed.to_owned(),
        ))))
    }

    // A deserializer that owns its string hands it over whole, and its
    // allocation is the one that is wiped, too long or not.
    fn visit_string<E: de::Error>(self, typed: String) -> Result<Self::Value, E> {
        let typed = Zeroizing::new(typed);
        if typed.len() > MAX_BYTES {
            return Ok(EnteredRecoveryCode(Entered::TooLong));
        }
        Ok(EnteredRecoveryCode(Entered::Typed(typed)))
    }
}

#[cfg(test)]
mod tests {
    use serde::de::value::{Error, StringDeserializer};
    use serde::de::IntoDeserializer;

    use super::*;
    use crate::testing::{zeroizes_on_drop, NotClone, Probe};

    fn read(typed: &str) -> Result<String, RecoveryCodeDefect> {
        let message = serde_json::json!({ "recovery_code": typed });
        let borrowed = EnteredRecoveryCode::deserialize(&message["recovery_code"])
            .unwrap()
            .into_text();
        let owned: StringDeserializer<Error> = typed.to_owned().into_deserializer();
        let owned = EnteredRecoveryCode::deserialize(owned).unwrap().into_text();
        assert_eq!(borrowed, owned, "however the string was handed over");
        borrowed.map(|text| text.to_string())
    }

    #[test]
    fn what_was_typed_is_kept_as_it_was_typed() {
        assert_eq!(
            read("coffret1 abcd efgh").as_deref(),
            Ok("coffret1 abcd efgh"),
            "reading it is the join's"
        );
    }

    // DK-10: bounded in length.
    #[test]
    fn nothing_and_too_much_are_refused() {
        assert_eq!(read(""), Err(RecoveryCodeDefect::Empty));
        assert_eq!(read("  "), Err(RecoveryCodeDefect::Empty));
        assert!(read(&"q".repeat(MAX_BYTES)).is_ok());
        assert_eq!(
            read(&"q".repeat(MAX_BYTES + 1)),
            Err(RecoveryCodeDefect::TooLong)
        );
    }

    #[test]
    fn anything_but_a_string_is_refused() {
        let message = serde_json::json!({ "recovery_code": 7 });
        assert!(EnteredRecoveryCode::deserialize(&message["recovery_code"]).is_err());
    }

    // The testable half of DK-7 for the second inventory type the domain's
    // assertions cannot name, beside the first (`EnteredPassphrase`).
    #[test]
    fn the_entered_recovery_code_is_secret_bearing() {
        zeroizes_on_drop::<EnteredRecoveryCode>();
        assert!(!Probe::<EnteredRecoveryCode>::is_clone());
        assert!(Probe::<String>::is_clone());
    }
}
