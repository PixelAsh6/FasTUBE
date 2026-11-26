//! Room codes: six characters from an alphabet without look-alikes
//! (no 0/O, no 1/I/L), so a code read aloud over a call is unambiguous.

use rand::Rng;

/// Sixty-two... thirty-one characters that survive being read out loud.
pub const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub const CODE_LEN: usize = 6;

/// A code that failed [`validate_code`].
#[derive(Debug, thiserror::Error)]
#[error("invalid room code")]
pub struct InvalidCode;

/// A fresh random room code, e.g. `"7K2M9F"`.
pub fn new_code() -> String {
    let mut rng = rand::rng();
    (0..CODE_LEN)
        .map(|_| CODE_ALPHABET[rng.random_range(0..CODE_ALPHABET.len())] as char)
        .collect()
}

/// Codes are exactly [`CODE_LEN`] uppercase characters from [`CODE_ALPHABET`].
pub fn validate_code(code: &str) -> Result<(), InvalidCode> {
    if code.len() == CODE_LEN && code.bytes().all(|b| CODE_ALPHABET.contains(&b)) {
        Ok(())
    } else {
        Err(InvalidCode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_codes_validate() {
        for _ in 0..1000 {
            let code = new_code();
            validate_code(&code).expect("a generated code must validate");
        }
    }

    #[test]
    fn lookalikes_are_rejected() {
        assert!(validate_code("AB0DEF").is_err());
        assert!(validate_code("AB1DEF").is_err());
        assert!(validate_code("ABODef").is_err());
        assert!(validate_code("AB1DE").is_err());
        assert!(validate_code("ab1def").is_err());
        assert!(validate_code("AB1DEF1").is_err());
        assert!(validate_code("").is_err());
        assert!(validate_code("7K2M9F").is_ok());
    }
}
