use mendeleev::Element;

/// Parse an exact element symbol or a one-based atomic number.
///
/// # Errors
///
/// Returns an error if the symbol or atomic number does not identify an element.
pub fn parse_element(e: &str) -> Result<Element, ParseElementError> {
    if let Ok(z0) = e.parse::<usize>() {
        z0.checked_sub(1)
            .and_then(|index| Element::list().get(index))
            .copied()
            .ok_or(ParseElementError::ZNotFound(z0))
    } else {
        Element::iter()
            .find(|element| element.symbol() == e)
            .ok_or(ParseElementError::SymbolNotFound(e.to_string()))
    }
}

use std::error::Error;
use std::fmt::{self, Display, Formatter};

#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParseElementError {
    ZNotFound(usize),
    SymbolNotFound(String),
}

impl Display for ParseElementError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            ParseElementError::ZNotFound(z) => {
                write!(f, "Element with atomic number {z} not found.")
            }
            ParseElementError::SymbolNotFound(symbol) => {
                write!(f, "Element with symbol {symbol} not found")
            }
        }
    }
}

impl Error for ParseElementError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[wasm_bindgen_test::wasm_bindgen_test(unsupported = test)]
    fn resolves_symbols_and_atomic_numbers_without_panicking() {
        assert_eq!(parse_element("H"), Ok(Element::H));
        assert_eq!(parse_element("1"), Ok(Element::H));
        assert_eq!(parse_element("8"), Ok(Element::O));
        assert_eq!(parse_element("0"), Err(ParseElementError::ZNotFound(0)));
        assert_eq!(parse_element("119"), Err(ParseElementError::ZNotFound(119)));
        assert!(parse_element("Xx").is_err());
        assert!(parse_element("h").is_err());
    }
}
