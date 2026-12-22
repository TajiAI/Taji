//! A venue's own account numbers, kept out of the words Taji logs, journals and answers: [`know`] remembers one for
//! this process, and [`masked`] cuts each in a text to its last four.

use std::borrow::Cow;
use std::sync::{PoisonError, RwLock};

static NUMBERS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Characters of a number a handle and a masked number show.
const SHOWN: usize = 4;

/// Remembers `number` until exit, so [`masked`] cuts it; one no longer than its last four has nothing to hide.
pub fn know(number: &str) {
    if number.chars().count() <= SHOWN || known().iter().any(|held| held == number) {
        return;
    }
    (NUMBERS.write())
        .unwrap_or_else(PoisonError::into_inner)
        .push(number.to_string());
}

/// Every number [`know`] was told.
#[must_use]
pub fn known() -> Vec<String> {
    (NUMBERS.read())
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// `text` with every known number in it as `****` and its last four.
#[must_use]
pub fn masked(text: &str) -> Cow<'_, str> {
    let numbers = NUMBERS.read().unwrap_or_else(PoisonError::into_inner);
    let mut text = Cow::Borrowed(text);
    for number in numbers.iter() {
        if text.contains(number.as_str()) {
            let from = (number.char_indices().rev().nth(SHOWN - 1)).map_or(0, |(at, _)| at);
            text = Cow::Owned(text.replace(number.as_str(), &format!("****{}", &number[from..])));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_number_shows_its_last_four_alone() {
        know("NUM1234567M");
        know("9QZX");
        assert_eq!(
            masked("GET /accounts/NUM1234567M/orders: {\"AccountID\":\"NUM1234567M\"} for 9QZX"),
            "GET /accounts/****567M/orders: {\"AccountID\":\"****567M\"} for 9QZX"
        );
        assert!(matches!(masked("no number"), Cow::Borrowed("no number")));
    }
}
