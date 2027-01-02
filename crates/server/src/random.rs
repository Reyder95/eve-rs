//! Random values that can't be guessed, for keys, codes and IDs.

use aws_lc_rs::rand;

use crate::text;

pub fn bytes(count: usize) -> Result<Vec<u8>, String> {
    let mut random = vec![0; count];

    match rand::fill(&mut random) {
        Ok(()) => Ok(random),
        Err(_) => Err("couldn't get random bytes from the system".to_string()),
    }
}

/// `count` random bytes as hex, so twice as many characters.
pub fn hex(count: usize) -> Result<String, String> {
    let random = bytes(count)?;
    Ok(text::hex(&random))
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
