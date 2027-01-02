//! The rules for a character's name.

const SHORTEST: usize = 3;
const LONGEST: usize = 37;
const MOST_SPACES: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NameCheck {
    Valid,
    TooShort,
    TooLong,
    /// Something other than a letter, a digit, a space, an apostrophe or a hyphen.
    IllegalCharacter,
    TooManySpaces,
    /// Two or more spaces in a row.
    ConsecutiveSpaces,
    /// Another character has it.
    Unavailable,
}

impl NameCheck {
    /// The number the client has a message for.
    pub fn code(self) -> i64 {
        match self {
            NameCheck::Valid => 1,
            NameCheck::TooShort => -1,
            NameCheck::TooLong => -2,
            NameCheck::IllegalCharacter => -5,
            NameCheck::TooManySpaces => -6,
            NameCheck::ConsecutiveSpaces => -7,
            NameCheck::Unavailable => -101,
        }
    }
}

/// Spaces at the start and end don't count, since they aren't saved.
pub fn check(name: &str) -> NameCheck {
    let name = name.trim();

    // Only English letters: a letter from another alphabet can look the same as one of them, so
    // two names could look alike
    for character in name.chars() {
        if !is_allowed(character) {
            return NameCheck::IllegalCharacter;
        }
    }

    if name.len() < SHORTEST {
        return NameCheck::TooShort;
    }

    if name.len() > LONGEST {
        return NameCheck::TooLong;
    }

    if name.contains("  ") {
        return NameCheck::ConsecutiveSpaces;
    }

    if name.matches(' ').count() > MOST_SPACES {
        return NameCheck::TooManySpaces;
    }

    NameCheck::Valid
}

fn is_allowed(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == ' ' || character == '\'' || character == '-'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_names_are_valid() {
        for name in ["Bob", "Scarlet O'Hara", "Jean-Luc 2", "One Two Three"] {
            assert_eq!(check(name), NameCheck::Valid, "{name}");
        }
    }

    #[test]
    fn the_length_has_limits() {
        assert_eq!(check(""), NameCheck::TooShort);
        assert_eq!(check("Al"), NameCheck::TooShort);
        assert_eq!(check(&"a".repeat(37)), NameCheck::Valid);
        assert_eq!(check(&"a".repeat(38)), NameCheck::TooLong);
    }

    #[test]
    fn spaces_around_the_name_do_not_count() {
        assert_eq!(check("  Bob  "), NameCheck::Valid);
        assert_eq!(check(" Al "), NameCheck::TooShort);
    }

    #[test]
    fn spaces_inside_the_name_have_limits() {
        assert_eq!(check("One  Two"), NameCheck::ConsecutiveSpaces);
        assert_eq!(check("One Two Three Four"), NameCheck::TooManySpaces);
    }

    #[test]
    fn other_characters_are_illegal() {
        // The last one starts with a Cyrillic letter that looks like a B
        for name in ["Bob!", "Bob_2", "Zoë", "Bob\tSmith", "\u{0412}ob"] {
            assert_eq!(check(name), NameCheck::IllegalCharacter, "{name}");
        }
    }
}
