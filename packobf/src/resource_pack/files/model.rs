use crate::resource_pack::files::{format_mcdoc_asset, parse_mcdoc_object};
use crate::resource_pack::identifier::Identifier;
use crate::resource_pack::mapping::get_mappings;
use vanilla_mcdoc_rs::AssetKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

// models are referenced in `items` and `blockstates`
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Model {
    #[serde(skip)]
    pub overlay: String,
    #[serde(skip)]
    pub identifier: Identifier,

    #[serde(flatten)]
    pub json: Value,
}

impl Model {
    pub fn from_json(
        overlay: impl Into<String>,
        identifier: Identifier,
        json: &str,
    ) -> Result<Self, vanilla_mcdoc_rs::Error> {
        let json = parse_mcdoc_object(AssetKind::Model, json)?;

        Ok(Self {
            overlay: overlay.into(),
            identifier,
            json,
        })
    }

    pub fn path(&self) -> String {
        let mapped = get_mappings()
            .model_mappings
            .get(&self.identifier.to_string())
            .map_or_else(|| self.identifier.clone(), |id| Identifier::parse(id));
        let prefix = match self.overlay.as_str() {
            "" => String::new(),
            x => format!("{x}/"),
        };
        format!(
            "{}assets/{}/models/{}.json",
            prefix, mapped.namespace, mapped.path
        )
    }
}

impl std::fmt::Display for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        format_mcdoc_asset(AssetKind::Model, &self.json, f)
    }
}
