//! The bank PIN rule (Plan/12 §9.4, WP-AUTH-01; VR-083): exactly four ASCII digits and not `0000`.
//!
//! The legacy server accepted any integer 0..9999 including 0 (**FIX** VR-083); the client checked the format
//! (`TID_2ND_PASSWORD_INPUT_ERROR02`) and the all-zero PIN (`…03`). The confirmation field and the empty check
//! (`…01`, `…04`, `…05`) are client-only.

use flyff_common::defs::text::{TID_2ND_PASSWORD_INPUT_ERROR02, TID_2ND_PASSWORD_INPUT_ERROR03};

/// Why a PIN is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PinError {
    /// Not exactly four bytes, or a byte outside `'0'..='9'` (`TID_2ND_PASSWORD_INPUT_ERROR02`, "The Bank PIN
    /// should be a %d digit number.", argument [`PIN_DIGITS`]).
    Format,
    /// `"0000"` (`TID_2ND_PASSWORD_INPUT_ERROR03`, "Invalid Bank PIN.").
    AllZero,
}

/// The PIN length (the `%d` argument of the format text).
pub const PIN_DIGITS: usize = 4;

impl PinError {
    /// The client text id: 4296 for [`PinError::Format`], 4297 for [`PinError::AllZero`].
    pub const fn tid(self) -> i32 {
        let tid = match self {
            PinError::Format => TID_2ND_PASSWORD_INPUT_ERROR02,
            PinError::AllZero => TID_2ND_PASSWORD_INPUT_ERROR03,
        };
        tid as i32
    }
}

impl std::fmt::Display for PinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PinError::Format => write!(f, "The Bank PIN should be a {PIN_DIGITS} digit number."),
            PinError::AllZero => f.write_str("Invalid Bank PIN."),
        }
    }
}

impl std::error::Error for PinError {}

/// Validates a bank PIN and returns its four ASCII digits (the form `banks.pin` stores).
pub fn validate_bank_pin(pin: &str) -> Result<[u8; 4], PinError> {
    let digits: [u8; 4] = pin.as_bytes().try_into().map_err(|_| PinError::Format)?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return Err(PinError::Format);
    }
    if digits == *b"0000" {
        return Err(PinError::AllZero);
    }
    Ok(digits)
}

/// The PIN of a character that has none yet: the first visit to the bank asks for a new one (`BankWindow.mode` 0).
pub const UNSET_PIN: [u8; 4] = *b"0000";

/// The first version whose character creation asks for the bank PIN (`__2ND_PASSWORD_SYSTEM`, `#if __VER >= 15`).
pub const CREATION_PIN_VERSION: u32 = 15;

/// The PIN a new character gets: from v15 on the typed one ([`validate_bank_pin`]), before [`UNSET_PIN`] whatever was sent.
pub fn creation_pin(game_version: u32, pin: &str) -> Result<[u8; 4], PinError> {
    if game_version < CREATION_PIN_VERSION {
        return Ok(UNSET_PIN);
    }
    validate_bank_pin(pin)
}

/// The PIN of a creation request the lobby has already checked: four digits, [`UNSET_PIN`] included.
pub fn request_pin(pin: &[u8; 4]) -> Result<[u8; 4], PinError> {
    if pin.iter().all(u8::is_ascii_digit) {
        Ok(*pin)
    } else {
        Err(PinError::Format)
    }
}

#[cfg(test)]
mod creation_tests {
    use super::*;

    #[test]
    fn only_v15_asks_for_a_pin() {
        assert_eq!(creation_pin(6, ""), Ok(UNSET_PIN));
        assert_eq!(creation_pin(14, "1234"), Ok(UNSET_PIN));
        assert_eq!(creation_pin(15, "1234"), Ok(*b"1234"));
        assert_eq!(creation_pin(15, "0000"), Err(PinError::AllZero));
        assert_eq!(creation_pin(15, ""), Err(PinError::Format));
        assert_eq!(request_pin(b"0000"), Ok(UNSET_PIN));
        assert_eq!(request_pin(b"12a4"), Err(PinError::Format));
    }
}
