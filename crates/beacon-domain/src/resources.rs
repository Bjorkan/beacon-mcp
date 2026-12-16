//! Canonical, path-injection-safe resource URIs: 7 base types plus
//! node/observer sub-resources, IATA network, server capabilities, versioned docs.

use uuid::{Uuid, Variant};

/// Parse a canonical Beacon resource URI.
/// Returns the template key (e.g. `nodes`, `nodes/status`, `docs`) and the
/// canonical identifier (UUID, IATA, doc path, or `server`).
pub fn parse_uri(uri: &str) -> Option<(&'static str, String)> {
    let rest = uri.strip_prefix("beacon://")?;
    if rest.is_empty() || rest.chars().any(char::is_control) {
        return None;
    }
    let mut parts = rest.split('/');
    let kind = parts.next()?;
    let id_part = parts.next()?;
    let sub = parts.next();
    if parts.next().is_some() {
        return None;
    }
    if sub.is_some_and(|segment| segment.is_empty() || segment.chars().any(char::is_control)) {
        return None;
    }
    match (kind, sub) {
        ("nodes", None) => Some(("nodes", validate_uuid(id_part)?)),
        ("nodes", Some("status")) => Some(("nodes/status", validate_uuid(id_part)?)),
        ("nodes", Some("polling")) => Some(("nodes/polling", validate_uuid(id_part)?)),
        ("nodes", Some("telemetry")) => Some(("nodes/telemetry", validate_uuid(id_part)?)),
        ("nodes", Some("neighbors")) => Some(("nodes/neighbors", validate_uuid(id_part)?)),
        ("observers", None) => Some(("observers", validate_uuid(id_part)?)),
        ("observers", Some("status")) => Some(("observers/status", validate_uuid(id_part)?)),
        ("iatas", None) => Some(("iatas", validate_iata(id_part)?)),
        ("iatas", Some("network")) => Some(("iatas/network", validate_iata(id_part)?)),
        ("packets", None) => Some(("packets", validate_hex(id_part, 16)?)),
        ("traces", None) => Some(("traces", validate_hex(id_part, 8)?)),
        ("channels", None) => Some(("channels", validate_number(id_part)?)),
        ("regions", None) => Some(("regions", validate_number(id_part)?)),
        _ => None,
    }
    .or_else(|| match (kind, id_part, sub) {
        ("server", "capabilities", None) => Some(("server/capabilities", "server".to_owned())),
        ("docs", "v1", Some(name)) => Some(("docs", validate_doc_name(name)?.to_owned())),
        ("docs", "v2", Some(name)) => Some(("docs/v2", validate_doc_name(name)?.to_owned())),
        ("docs", "v3", Some(name)) => Some(("docs/v3", validate_doc_name(name)?.to_owned())),
        _ => None,
    })
}

fn validate_uuid(raw: &str) -> Option<String> {
    if raw.len() != 36
        || raw.as_bytes().get(8) != Some(&b'-')
        || raw.as_bytes().get(13) != Some(&b'-')
        || raw.as_bytes().get(18) != Some(&b'-')
        || raw.as_bytes().get(23) != Some(&b'-')
    {
        return None;
    }
    let uuid = Uuid::parse_str(raw).ok()?;
    if !(1..=8).contains(&uuid.get_version_num()) || uuid.get_variant() != Variant::RFC4122 {
        return None;
    }
    Some(uuid.to_string())
}

fn validate_hex(raw: &str, expected: usize) -> Option<String> {
    if raw.len() != expected || !raw.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(raw.to_ascii_lowercase())
}

fn validate_number(raw: &str) -> Option<String> {
    let number = raw.parse::<u32>().ok()?;
    if number == 0 || number > i32::MAX as u32 {
        return None;
    }
    if raw.len() > 1 && raw.starts_with('0') {
        return None;
    }
    Some(number.to_string())
}

fn validate_iata(raw: &str) -> Option<String> {
    if raw.len() != 3 || !raw.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    Some(raw.to_ascii_uppercase())
}

pub const STATIC_DOCS: &[&str] = &[
    "overview",
    "tools",
    "metrics",
    "polling",
    "telemetry",
    "routing",
    "coverage",
    "examples",
    "operations",
];

fn validate_doc_name(raw: &str) -> Option<&str> {
    if STATIC_DOCS.contains(&raw) {
        Some(raw)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::parse_uri;

    #[test]
    fn valid_canonical_public_resource_uris() {
        for (uri, kind, id) in [
            (
                "beacon://nodes/123E4567-E89B-42D3-A456-426614174000",
                "nodes",
                "123e4567-e89b-42d3-a456-426614174000",
            ),
            (
                "beacon://observers/123e4567-e89b-42d3-a456-426614174000",
                "observers",
                "123e4567-e89b-42d3-a456-426614174000",
            ),
            (
                "beacon://packets/AABBCCDDEEFF0011",
                "packets",
                "aabbccddeeff0011",
            ),
            ("beacon://traces/ABCDEF01", "traces", "abcdef01"),
            ("beacon://channels/25", "channels", "25"),
            ("beacon://regions/3", "regions", "3"),
            ("beacon://iatas/arn", "iatas", "ARN"),
            (
                "beacon://nodes/123e4567-e89b-42d3-a456-426614174000/status",
                "nodes/status",
                "123e4567-e89b-42d3-a456-426614174000",
            ),
            (
                "beacon://nodes/123e4567-e89b-42d3-a456-426614174000/polling",
                "nodes/polling",
                "123e4567-e89b-42d3-a456-426614174000",
            ),
            (
                "beacon://nodes/123e4567-e89b-42d3-a456-426614174000/telemetry",
                "nodes/telemetry",
                "123e4567-e89b-42d3-a456-426614174000",
            ),
            (
                "beacon://nodes/123e4567-e89b-42d3-a456-426614174000/neighbors",
                "nodes/neighbors",
                "123e4567-e89b-42d3-a456-426614174000",
            ),
            (
                "beacon://observers/123e4567-e89b-42d3-a456-426614174000/status",
                "observers/status",
                "123e4567-e89b-42d3-a456-426614174000",
            ),
            ("beacon://iatas/arn/network", "iatas/network", "ARN"),
            (
                "beacon://server/capabilities",
                "server/capabilities",
                "server",
            ),
            ("beacon://docs/v1/overview", "docs", "overview"),
            ("beacon://docs/v1/tools", "docs", "tools"),
            ("beacon://docs/v2/overview", "docs/v2", "overview"),
            ("beacon://docs/v3/overview", "docs/v3", "overview"),
        ] {
            assert_eq!(parse_uri(uri), Some((kind, id.to_owned())), "{uri}");
        }
    }

    #[test]
    fn invalid_uris_cannot_escape_fixed_public_paths() {
        for uri in [
            "beacon://nodes/../admin",
            "beacon://observers/123e4567-e89b-42d3-a456-426614174000/extra",
            "beacon://nodes/00000000-0000-0000-0000-000000000000",
            "beacon://nodes/%2e%2e",
            "beacon://nodes/123e4567-e89b-42d3-a456-426614174000#fragment",
            "beacon://packets/../../admin",
            "beacon://packets/0123",
            "beacon://traces/%2e%2e",
            "beacon://channels/0",
            "beacon://channels/0001",
            "beacon://regions/2147483648",
            "beacon://iatas/ARN?query=1",
            "beacon://iatas/AR/",
            "beacon://scopes/%23bc",
            "beacon://nodes/123e4567-e89b-42d3-a456-426614174000/admin",
            "beacon://server/capabilities/extra",
            "beacon://docs/v1/unknown",
            "beacon://docs/v3/overview",
            "beacon://iatas/ARN/extra",
        ] {
            assert!(parse_uri(uri).is_none(), "{uri}");
        }
    }
}
