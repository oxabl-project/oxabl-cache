//! The program name in the `User-Agent` of every request.

/// Home page named in the header, so an operator who sees the traffic can find what sends it.
const HOME: &str = "https://github.com/oxabl-project/oxabl-cache";
const DEFAULT: &str = "client";
const MAX_LEN: usize = 32;

/// The caller's name, reduced to letters, digits, `.`, `_` and `-`, so that it cannot break the
/// header's format or carry personal data by accident of punctuation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Program(String);

impl Program {
    pub fn new(name: &str) -> Self {
        let kept: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .take(MAX_LEN)
            .collect();
        Self(if kept.is_empty() {
            DEFAULT.to_owned()
        } else {
            kept
        })
    }

    /// `oxabl-cache/<version> (<program>; +<home>)`.
    pub fn user_agent(&self) -> String {
        format!(
            "oxabl-cache/{} ({}; +{HOME})",
            env!("CARGO_PKG_VERSION"),
            self.0
        )
    }
}

impl Default for Program {
    fn default() -> Self {
        Self::new(DEFAULT)
    }
}

#[cfg(test)]
mod tests {
    use super::Program;

    #[test]
    fn a_name_is_reduced_to_a_safe_token() {
        assert_eq!(Program::new("cli").0, "cli");
        assert_eq!(Program::new("my tool; (v2)\r\nX: y").0, "mytoolv2Xy");
        assert_eq!(Program::new("  ").0, "client");
        assert_eq!(Program::new(&"a".repeat(100)).0.len(), 32);
    }

    #[test]
    fn the_header_names_the_crate_version_program_and_home_page() {
        assert_eq!(
            Program::new("cli").user_agent(),
            format!(
                "oxabl-cache/{} (cli; +https://github.com/oxabl-project/oxabl-cache)",
                env!("CARGO_PKG_VERSION")
            )
        );
    }
}
