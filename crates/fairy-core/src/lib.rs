use std::fmt;

mod governor;
pub mod hybrid;
pub use governor::{
    Admission, GovernorDecision, ResourceGovernor, ResourceSample, ResourceState, WorkClass,
};

/// Input for the local desktop and CLI worker smoke test.
pub struct SmokeRequest {
    pub text: String,
}

impl SmokeRequest {
    pub fn run(self) -> SmokeResult {
        SmokeResult {
            character_count: self.text.chars().count(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct SmokeResult {
    pub character_count: usize,
}

impl fmt::Display for SmokeResult {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            output,
            "Worker selesai. {} karakter diterima.",
            self.character_count
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_unicode_scalar_values() {
        let result = SmokeRequest {
            text: "Aé😀".into(),
        }
        .run();

        assert_eq!(result.character_count, 3);
        assert_eq!(result.to_string(), "Worker selesai. 3 karakter diterima.");
    }
}
