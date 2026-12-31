use mendeleev::Element;

/// Parse a chemical symbol or one-based atomic number.
///
/// # Errors
/// Returns an error when the symbol or atomic number is unknown.
pub fn parse_element(e: &str) -> Result<Element, ParseElementError> {
    if let Ok(z0) = e.parse::<usize>() {
        // Atomic numbers are one-based; reject zero before converting to the
        // zero-based index used by `Element::list`.
        let index = z0.checked_sub(1).ok_or(ParseElementError::ZNotFound(z0))?;
        Element::list()
            .get(index)
            .copied()
            .ok_or(ParseElementError::ZNotFound(z0))
    } else {
        Element::iter()
            .find(|element| element.symbol() == e)
            .ok_or(ParseElementError::SymbolNotFound(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::parse_element;

    #[test]
    fn numeric_elements_are_one_based_and_checked() {
        assert!(parse_element("0").is_err());
        assert!(parse_element("119").is_err());
        assert_eq!(parse_element("1").unwrap().symbol(), "H");
        assert_eq!(parse_element("8").unwrap().symbol(), "O");
    }

    #[test]
    fn symbols_remain_case_sensitive_and_numeric_strings_work() {
        assert_eq!(parse_element("8").unwrap(), parse_element("O").unwrap());
        assert!(parse_element("o").is_err());
        assert!(parse_element("1.0").is_err());
    }
}

use std::error::Error;
use std::fmt::{self, Display, Formatter};

#[derive(Debug)]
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
