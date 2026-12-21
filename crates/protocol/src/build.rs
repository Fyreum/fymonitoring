use std::fmt;

use serde::{Deserialize, Serialize};

/// Build-Nummer einer Komponente. Streng monoton steigend; „neuer“ heißt „größer“.
///
/// Wird beim Kompilieren über die Umgebungsvariable `FY_BUILD` gesetzt
/// (lokal Default `0`) und als `b<n>` angezeigt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Build(pub u32);

impl Build {
    /// Parst eine Build-Nummer zur Compile-Zeit:
    /// `const BUILD: Build = Build::parse_const(env!("FY_BUILD"));`
    pub const fn parse_const(s: &str) -> Build {
        match u32::from_str_radix(s, 10) {
            Ok(n) => Build(n),
            Err(_) => panic!("FY_BUILD muss eine nicht-negative Ganzzahl sein"),
        }
    }

    pub fn is_newer_than(self, other: Build) -> bool {
        self > other
    }
}

impl fmt::Display for Build {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "b{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_compares() {
        const B: Build = Build::parse_const("57");
        assert_eq!(B, Build(57));
        assert_eq!(B.to_string(), "b57");
        assert!(Build(58).is_newer_than(B));
        assert!(!B.is_newer_than(B));
    }
}
