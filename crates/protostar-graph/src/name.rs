// SPDX-License-Identifier: MIT OR Apache-2.0
//! Names: labels such as `Grade1`, unique within one graph level (ADR 0007).

use crate::error::{ErrorCode, ModelError, Result, err};

/// Whether `name` is a valid node or group name: a letter, then letters,
/// digits and `_`.
pub fn is_valid(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Refuses an invalid name with `invalid_value`.
pub fn check(name: &str) -> Result<()> {
    if is_valid(name) { Ok(()) } else { Err(invalid(name)) }
}

fn invalid(name: &str) -> ModelError {
    err(
        ErrorCode::InvalidValue,
        format!("{name:?} can't be a name: a name starts with a letter and holds letters, digits and _."),
    )
    .hint("Try a name such as KeyCore or Grade2.")
}

/// The stem new nodes of a type are named from: the label with everything
/// but letters, digits and `_` taken out, so `Edge Blur` gives `EdgeBlur`.
pub fn stem(label: &str) -> String {
    let s: String = label.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    match s.chars().next() {
        Some(c) if c.is_ascii_alphabetic() => s,
        Some(_) => format!("N{s}"),
        None => "Node".to_string(),
    }
}

/// The first of `stem1`, `stem2`, … that `taken` says is free.
pub fn first_free(stem: &str, taken: impl Fn(&str) -> bool) -> String {
    (1u64..).map(|n| format!("{stem}{n}")).find(|name| !taken(name)).unwrap_or_else(|| stem.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_start_with_a_letter_and_hold_letters_digits_and_underscores() {
        for ok in ["Grade1", "KeyCore", "a", "plate", "Key_core_2"] {
            assert!(is_valid(ok), "{ok}");
        }
        for bad in ["", "1Grade", "_x", "Grade 1", "Grade-1", "Grädé", "Grade.gain"] {
            assert!(!is_valid(bad), "{bad}");
        }
    }

    #[test]
    fn stems_come_from_labels() {
        assert_eq!(stem("Edge Blur"), "EdgeBlur");
        assert_eq!(stem("Grade"), "Grade");
        assert_eq!(stem("3D Card"), "N3DCard");
        assert_eq!(stem("+"), "Node");
    }

    #[test]
    fn the_first_free_name_counts_up() {
        assert_eq!(first_free("Grade", |n| n == "Grade1" || n == "Grade2"), "Grade3");
        assert_eq!(first_free("Blur", |_| false), "Blur1");
    }
}
