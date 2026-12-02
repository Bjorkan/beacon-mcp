//! Geography: IATA partition codes, case-sensitive scopes, regions, positions.
//! IATA is a Beacon network partition, not necessarily an airport.

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Iata(String);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Scope(String);

impl Iata {
    pub fn parse(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if trimmed.len() != 3 || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        Some(Self(trimmed.to_ascii_uppercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Scope {
    pub fn parse(input: &str) -> Option<Self> {
        if input.is_empty()
            || input.len() > 128
            || input.chars().any(char::is_control)
            || matches!(input, "." | "..")
            || input.contains('/')
            || input.contains('\\')
            || input.contains('%')
        {
            return None;
        }
        Some(Self(input.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocationSource {
    Advert,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub latitude: f64,
    pub longitude: f64,
    pub source: LocationSource,
    pub possibly_foreign: bool,
}

impl Position {
    pub fn trusted(&self) -> bool {
        !self.possibly_foreign
    }
}

/// Canonical task-facing coordinate projection for documented upstream shapes.
/// Keep provenance unknown if upstream did not supply it; zero is a valid
/// coordinate, and neither an IATA nor a foreign flag proves physical location.
pub fn position_projection(
    entity: &serde_json::Value,
    latitude_field: &str,
    longitude_field: &str,
) -> serde_json::Value {
    use serde_json::{Value, json};
    let lat = entity.get(latitude_field).and_then(Value::as_f64);
    let lng = entity.get(longitude_field).and_then(Value::as_f64);
    let coordinates = match (lat, lng) {
        (Some(lat), Some(lng))
            if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lng) =>
        {
            json!({"latitude": lat, "longitude": lng})
        }
        _ => Value::Null,
    };
    let status = if !coordinates.is_null() {
        "reported"
    } else if [latitude_field, longitude_field]
        .iter()
        .all(|field| entity.get(*field).is_none_or(Value::is_null))
    {
        "missing"
    } else {
        "invalid_or_incomplete"
    };
    json!({
        "coordinates": coordinates,
        "status": status,
        "unit": "decimal_degrees",
        "source": entity.get("locationSource").and_then(Value::as_str)
            .filter(|s| matches!(*s, "advert" | "manual")),
        "possiblyForeign": entity.get("possiblyForeign").and_then(Value::as_bool)
    })
}

#[cfg(test)]
mod tests {
    use super::{Iata, LocationSource, Position, Scope};

    #[test]
    fn iata_uppercase_and_scope_case_sensitive() {
        assert_eq!(Iata::parse("arn").unwrap().as_str(), "ARN");
        assert_eq!(Iata::parse("ARN").unwrap().as_str(), "ARN");
        assert!(Iata::parse("AR/").is_none());
        assert!(Iata::parse("ARNO").is_none());
        assert_eq!(Scope::parse("#bc").unwrap().as_str(), "#bc");
        assert_ne!(
            Scope::parse("#bc").unwrap().as_str(),
            Scope::parse("#BC").unwrap().as_str()
        );
        assert!(Scope::parse("").is_none());
    }

    #[test]
    fn foreign_positions_are_not_trusted() {
        let foreign = Position {
            latitude: 59.3,
            longitude: 18.0,
            source: LocationSource::Advert,
            possibly_foreign: true,
        };
        assert!(!foreign.trusted());
        let manual = Position {
            latitude: 59.3,
            longitude: 18.0,
            source: LocationSource::Manual,
            possibly_foreign: false,
        };
        assert!(manual.trusted());
    }
}

#[cfg(test)]
#[test]
fn coordinate_projection_preserves_missing_provenance_and_zero() {
    use serde_json::json;
    let node = position_projection(
        &json!({"lat": 0.0, "lng": 0.0, "locationSource": "manual"}),
        "lat",
        "lng",
    );
    assert_eq!(
        node["coordinates"],
        json!({"latitude": 0.0, "longitude": 0.0})
    );
    assert_eq!(node["source"], "manual");
    assert!(node["possiblyForeign"].is_null());
    let resolved = position_projection(
        &json!({"latitude": 0.0, "longitude": 0.0}),
        "latitude",
        "longitude",
    );
    assert_eq!(node["coordinates"], resolved["coordinates"]);
    assert!(resolved["source"].is_null());
    for input in [
        json!({"lat": 91, "lng": 0}),
        json!({"lat": 1}),
        json!({"lat": "1", "lng": 2}),
    ] {
        assert_eq!(
            position_projection(&input, "lat", "lng")["status"],
            "invalid_or_incomplete"
        );
        assert!(position_projection(&input, "lat", "lng")["coordinates"].is_null());
    }
    assert_eq!(
        position_projection(&json!({}), "lat", "lng")["status"],
        "missing"
    );
}
