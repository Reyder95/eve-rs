//! Values as text: short enough for a log line, or as hex.

/// The first `longest` characters of the text, and how many more there were.
pub fn shorten(text: &str, longest: usize) -> String {
    let length = text.chars().count();

    if length <= longest {
        return text.to_string();
    }

    let mut start = String::new();

    for character in text.chars().take(longest) {
        start.push(character);
    }

    format!("{start}... ({} more characters)", length - longest)
}

/// The first 16 bytes as hex, so a message that can't be decoded can still be recognised.
pub fn hex_start(bytes: &[u8]) -> String {
    let mut out = String::new();

    for byte in bytes.iter().take(16) {
        out.push_str(&format!("{byte:02x} "));
    }

    out.trim_end().to_string()
}

/// Bytes as hex, with nothing between them.
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::new();

    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }

    out
}

/// The bytes that hex stands for, or `None` if the text isn't hex.
pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }

    let mut bytes = Vec::new();

    for pair in text.as_bytes().chunks(2) {
        let high = hex_digit(pair[0])?;
        let low = hex_digit(pair[1])?;

        bytes.push(high << 4 | low);
    }

    Some(bytes)
}

fn hex_digit(character: u8) -> Option<u8> {
    let digit = char::from(character).to_digit(16)?;
    Some(digit as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut() {
        assert_eq!(shorten("abcdef", 3), "abc... (3 more characters)");
        assert_eq!(shorten("abc", 3), "abc");
    }

    #[test]
    fn hex_shows_the_first_bytes() {
        assert_eq!(hex_start(&[0x7e, 0x00, 0xff]), "7e 00 ff");
        assert_eq!(hex_start(&[0; 20]).split(' ').count(), 16);
    }

    #[test]
    fn hex_reads_back() {
        assert_eq!(hex(&[0x7e, 0x00, 0xff]), "7e00ff");
        assert_eq!(from_hex("7e00FF"), Some(vec![0x7e, 0x00, 0xff]));
        assert_eq!(from_hex(""), Some(vec![]));

        assert_eq!(from_hex("7e0"), None);
        assert_eq!(from_hex("zz"), None);
        assert_eq!(from_hex("+1"), None);
    }
}
