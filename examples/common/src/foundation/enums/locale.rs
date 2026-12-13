use laravel::Enum;
use serde::{Deserialize, Serialize};

// The languages the example writes in; any other language falls back to English.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    #[default]
    En,
    Fr,
}

impl Locale {
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Fr => "fr",
        }
    }

    // "fr-FR,fr;q=0.9,en;q=0.8" gives Fr: the first language the request asks for.
    pub fn from_accept_language(header: &str) -> Self {
        match header.split([',', ';', '-']).next().map(str::trim) {
            Some("fr") => Self::Fr,
            _ => Self::En,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Locale;

    #[test]
    fn a_browser_asking_for_french_first_gets_french() {
        assert_eq!(Locale::from_accept_language("fr-FR,fr;q=0.9,en;q=0.8"), Locale::Fr);
        assert_eq!(Locale::from_accept_language("fr"), Locale::Fr);
    }

    #[test]
    fn a_language_the_example_does_not_write_in_gets_english() {
        assert_eq!(Locale::from_accept_language("de-DE,de;q=0.9,fr;q=0.8"), Locale::En);
        assert_eq!(Locale::from_accept_language(""), Locale::En);
    }
}
