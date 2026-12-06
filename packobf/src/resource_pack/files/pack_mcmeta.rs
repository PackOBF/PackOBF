use crate::utils::clean_json_numbers;
use serde::{Deserialize, Serialize};

/// Pack metadata with typed overlay declarations. Flattened fields preserve
/// custom metadata used by servers, mods, and external tools.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackMcmeta {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overlays: Option<Overlay>,
    #[serde(flatten)]
    extra: serde_json::Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Overlay {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<OverlayEntry>>,
    #[serde(flatten)]
    extra: serde_json::Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OverlayEntry {
    pub directory: String,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_format: Option<PackVersion>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_format: Option<PackVersion>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub formats: Option<FormatRange>,

    #[serde(flatten)]
    extra: serde_json::Value,
}

/// A pack format written as a major version or a `[major, minor]` pair.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PackVersion {
    Integer(i32),
    Decimal([i32; 2]),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FormatRange {
    Int(i32),
    List([i32; 2]),
    Object {
        min_inclusive: PackVersion,
        max_inclusive: PackVersion,

        #[serde(flatten)]
        extra: serde_json::Value,
    },
}

impl std::fmt::Display for PackMcmeta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut val = serde_json::to_value(self).map_err(|_| std::fmt::Error)?;
        clean_json_numbers(&mut val);
        write!(
            f,
            "{}",
            serde_json::to_string(&val).map_err(|_| std::fmt::Error)?
        )
    }
}

impl PackMcmeta {
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    pub const fn path(&self) -> &'static str {
        "pack.mcmeta"
    }

    pub fn overlay_entries(&self) -> &[OverlayEntry] {
        self.overlays.as_ref().and_then(|o| o.entries.as_deref()).unwrap_or_default()
    }

    pub fn has_resource_filters(&self) -> bool {
        self.extra["filter"]["block"]
            .as_array()
            .is_some_and(|rules| !rules.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn pack_metadata_serialization_preserves_custom_fields() -> Result<(), serde_json::Error> {
        let json = r#"{
            "pack":{"description":"Demo","pack_format":55},
            "overlays":{"tool_data":true,"entries":[
                {"directory":"detail","formats":{
                    "min_inclusive":[55,0],"max_inclusive":[55,2],"tool_note":"keep"
                },"entry_note":"keep too"}
            ]},
            "custom":{"enabled":true}
        }"#;
        let metadata = PackMcmeta::from_json(json)?;

        assert_eq!(
            serde_json::from_str::<Value>(&metadata.to_string())?,
            serde_json::from_str::<Value>(json)?
        );
        Ok(())
    }

    #[test]
    fn has_resource_filters_requires_a_nonempty_block_list() -> Result<(), serde_json::Error> {
        for json in [
            r#"{}"#,
            r#"{"filter":{"block":[]}}"#,
            r#"{"filter":{"block":"invalid"}}"#,
        ] {
            assert!(
                !PackMcmeta::from_json(json)?.has_resource_filters(),
                "{json}"
            );
        }
        assert!(
            PackMcmeta::from_json(r#"{"filter":{"block":[{"namespace":"demo"}]}}"#)?
                .has_resource_filters()
        );
        Ok(())
    }
}
