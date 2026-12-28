//! Keeping values short enough for a log line.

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
}
