use serde::{Deserialize, Serialize};

/**
Mcdoc2rust isn't used here as servers may use custom fields for custom tools and mods that we do not want to remove.
*/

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

// Versions are now decimal numbers, we can use either integer or two integers
// for the number before the decimal point and the number after the decimal point.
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

        // Using vanilla_mcdoc's implementation of clean_json_numbers, it is more tested and does not require a dependency.
        vanilla_mcdoc_rs::clean_json_numbers(&mut val);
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

    /// Returns the `(min_major, max_major)` pack format range declared in `pack.mcmeta`, if any.
    pub fn format_range(&self) -> Option<(i32, i32)> {
        let pack = self.extra.get("pack")?;
        let mut min_fmt: Option<i32> = None;
        let mut max_fmt: Option<i32> = None;
        let mut extend = |lo: i32, hi: i32| {
            min_fmt = Some(min_fmt.map_or(lo, |cur| cur.min(lo)));
            max_fmt = Some(max_fmt.map_or(hi, |cur| cur.max(hi)));
        };

        if let Some(pf) = pack.get("pack_format").and_then(parse_format_major) {
            extend(pf, pf);
        }
        if let Some((lo, hi)) = pack
            .get("supported_formats")
            .and_then(parse_supported_formats)
        {
            extend(lo, hi);
        }
        if let Some(min_f) = pack.get("min_format").and_then(parse_format_major) {
            extend(min_f, min_f);
        }
        if let Some(max_f) = pack.get("max_format").and_then(parse_format_major) {
            extend(max_f, max_f);
        }

        min_fmt.zip(max_fmt)
    }
}

fn parse_format_major(value: &serde_json::Value) -> Option<i32> {
    match value {
        serde_json::Value::Number(n) => n.as_i64().and_then(|v| i32::try_from(v).ok()),
        serde_json::Value::Array(arr) => arr.first().and_then(parse_format_major),
        _ => None,
    }
}

fn parse_supported_formats(value: &serde_json::Value) -> Option<(i32, i32)> {
    match value {
        serde_json::Value::Number(_) => {
            let v = parse_format_major(value)?;
            Some((v, v))
        }
        serde_json::Value::Array(arr) if arr.len() == 2 => {
            Some((parse_format_major(&arr[0])?, parse_format_major(&arr[1])?))
        }
        serde_json::Value::Object(obj) => {
            let min = obj.get("min_inclusive").and_then(parse_format_major)?;
            let max = obj.get("max_inclusive").and_then(parse_format_major)?;
            Some((min, max))
        }
        _ => None,
    }
}
