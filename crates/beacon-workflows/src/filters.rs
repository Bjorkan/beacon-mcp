//! Shared normalization for set-valued geographic filters.
use beacon_api::client::{ErrorCode, GatewayError};

/// Canonicalize case and whitespace, validate the original list bound, and
/// deduplicate in first-occurrence order. The upstream iatas filter is a set.
pub(crate) fn normalize_iatas<'a>(
    codes: impl IntoIterator<Item = &'a str>,
    max: usize,
) -> Result<Vec<String>, GatewayError> {
    let codes: Vec<_> = codes.into_iter().collect();
    if codes.is_empty() || codes.len() > max {
        return Err(GatewayError::new(
            ErrorCode::InvalidArgument,
            format!("iatas must contain 1-{max} codes"),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();
    for code in codes {
        let code = code.trim().to_ascii_uppercase();
        if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(GatewayError::new(
                ErrorCode::InvalidArgument,
                "invalid IATA code",
            ));
        }
        if seen.insert(code.clone()) {
            result.push(code);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonicalizes_and_deduplicates_before_serialization() {
        assert_eq!(
            normalize_iatas(["jkg", " JKG ", "arn", "jkg"], 20).unwrap(),
            ["JKG", "ARN"]
        );
        assert!(normalize_iatas(["ARN", "arn"], 1).is_err());
        assert!(normalize_iatas(["ARN", "bad!"], 20).is_err());
        assert!(normalize_iatas([], 20).is_err());
    }
}
