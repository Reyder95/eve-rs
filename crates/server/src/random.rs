//! Random values that can't be guessed, for keys, codes and IDs.

use aws_lc_rs::rand;

use crate::text;

/// `bytes` random bytes as hex, so twice as many characters.
pub fn hex(bytes: usize) -> Result<String, String> {
    let mut random = vec![0; bytes];

    match rand::fill(&mut random) {
        Ok(()) => Ok(text::hex(&random)),
        Err(_) => Err("couldn't get random bytes from the system".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_value_is_different() {
        let first = hex(16).unwrap();
        let second = hex(16).unwrap();

        assert_eq!(first.len(), 32);
        assert_ne!(first, second);
    }
}
