//! Five embedded MCP Apps views. Static HTML only, no external loads.
//! Served immutably from the binary via `ui://beacon/v1/*`; never upstream.
//! Design follows beacon-web: dark tokens, dense mono tables, filter bar,
//! detail panel, empty/loading/error states, explicit uncertainty notes.
//! Interaction is host-bridge only: spec-conformant JSON-RPC 2.0 over
//! postMessage (`ui/initialize`, `tools/call`, `ui/notifications/tool-result`;
//! hand-rolled, no SDK). No fixtures in production bundles.

/// (view id, uri, title, primary tool, allowlisted host tools)
const VIEWS: &[(&str, &str, &str, &str, &[&str])] = &[
    (
        "node-dashboard",
        "ui://beacon/v1/node-dashboard",
        "Node Dashboard",
        "beacon_node_status",
        &["beacon_node_status", "beacon_search", "beacon_capabilities"],
    ),
    (
        "telemetry-explorer",
        "ui://beacon/v1/telemetry-explorer",
        "Telemetry Explorer",
        "beacon_history",
        &["beacon_history", "beacon_search", "beacon_capabilities"],
    ),
    (
        "network-topology",
        "ui://beacon/v1/network-topology",
        "Network Topology",
        "beacon_network_status",
        &[
            "beacon_network_status",
            "beacon_search",
            "beacon_capabilities",
        ],
    ),
    (
        "route-inspector",
        "ui://beacon/v1/route-inspector",
        "Route Inspector",
        "beacon_routes",
        &["beacon_routes", "beacon_search", "beacon_capabilities"],
    ),
    (
        "polling-overview",
        "ui://beacon/v1/polling-overview",
        "Polling Overview",
        "beacon_polling",
        &["beacon_polling", "beacon_search", "beacon_capabilities"],
    ),
];

pub const APPS_EXTENSION_ID: &str = "io.modelcontextprotocol/ui";
pub const APPS_MIME: &str = "text/html;profile=mcp-app";
pub const APPS_VERSION: &str = "v1";

fn html(view: &str) -> &'static str {
    match view {
        "node-dashboard" => include_str!("../apps/node-dashboard.html"),
        "telemetry-explorer" => include_str!("../apps/telemetry-explorer.html"),
        "network-topology" => include_str!("../apps/network-topology.html"),
        "route-inspector" => include_str!("../apps/route-inspector.html"),
        "polling-overview" => include_str!("../apps/polling-overview.html"),
        _ => "",
    }
}

fn digest(content: &str) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    format!("{:016x}{:016x}", hasher.finish(), content.len())
}

pub fn views() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    VIEWS
        .iter()
        .map(|(id, uri, title, tool, _)| (*id, *uri, *title, *tool))
        .collect()
}

pub fn view_uris() -> Vec<&'static str> {
    VIEWS.iter().map(|(_, uri, _, _, _)| *uri).collect()
}

pub fn file_bytes(uri: &str) -> Option<(&'static str, &'static str)> {
    VIEWS
        .iter()
        .find(|(_, known, _, _, _)| *known == uri)
        .map(|(id, _, _, _, _)| (html(id), APPS_MIME))
}

pub fn view_for_tool(tool: &str) -> Option<&'static str> {
    VIEWS
        .iter()
        .find(|(_, _, _, primary, _)| *primary == tool)
        .map(|(_, uri, _, _, _)| *uri)
}

pub fn allowed_tools(view: &str) -> &'static [&'static str] {
    VIEWS
        .iter()
        .find(|(id, _, _, _, _)| *id == view)
        .map(|(_, _, _, _, tools)| *tools)
        .unwrap_or(&[])
}

/// Association metadata for a `ui://` resource: presentation and sandbox
/// prefs under `_meta.ui` (SEP-1865 `ext-apps`, stable 2026-01-26).
/// No tool name is carried here; the tool->view link lives in `tool_meta`.
/// `primary_tool` is kept as a parameter for call-site stability and is
/// intentionally unused.
pub fn resource_meta(_primary_tool: &str) -> serde_json::Value {
    serde_json::json!({
        APPS_EXTENSION_ID: {
            "csp": {
                "default-src": ["'none'"],
                "script-src": ["'unsafe-inline'"],
                "style-src": ["'unsafe-inline'"],
                "img-src": ["'none'"],
                "connect-src": ["'none'"],
            },
            "permissions": {
                "clipboard": false,
                "camera": false,
                "microphone": false,
                "geolocation": false,
            },
            "domain": "beacon.local",
            "prefersBorder": false,
        }
    })
}

/// Association metadata for a tool: the `ui://` view rendering it, with
/// model/app visibility (SEP-1865 `ext-apps`, stable 2026-01-26).
pub fn tool_meta(view_uri: &str) -> serde_json::Value {
    serde_json::json!({
        APPS_EXTENSION_ID: {
            "resourceUri": view_uri,
            "visibility": ["model", "app"],
        }
    })
}

/// Byte-identity check: embedded bytes hash to the recorded digest.
pub fn verify(view: &str, expected: &str) -> bool {
    digest(html(view)) == expected
}

pub fn digests() -> Vec<(&'static str, String)> {
    VIEWS
        .iter()
        .map(|(id, _, _, _, _)| (*id, digest(html(id))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{allowed_tools, digest, file_bytes, html, view_uris};

    #[test]
    fn five_views_unique_uris() {
        let uris = view_uris();
        assert_eq!(uris.len(), 5);
        let mut sorted = uris.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 5);
        for uri in &uris {
            assert!(uri.starts_with("ui://beacon/v1/"));
            let (content, mime) = file_bytes(uri).expect("view bytes");
            assert_eq!(mime, super::APPS_MIME);
            assert!(!content.is_empty());
        }
    }

    #[test]
    fn digests_stable() {
        for (view, expected) in super::digests() {
            assert!(super::verify(view, &expected), "{view}");
        }
        assert_eq!(digest(html("nope")), digest(""));
    }

    #[test]
    fn allowlist_bounded_read_only() {
        for (id, _, _, _, _) in super::VIEWS {
            let tools = allowed_tools(id);
            assert!(!tools.is_empty() && tools.len() <= 3, "{id}");
            for tool in tools {
                assert!(
                    [
                        "beacon_node_status",
                        "beacon_history",
                        "beacon_network_status",
                        "beacon_routes",
                        "beacon_polling",
                        "beacon_search",
                        "beacon_capabilities"
                    ]
                    .contains(tool),
                    "{tool}"
                );
            }
        }
    }
}
