use crate::resource_pack::files::{format_mcdoc_asset, parse_mcdoc_object};
use crate::resource_pack::identifier::Identifier;
use vanilla_mcdoc_rs::AssetKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Equipment {
    #[serde(skip)]
    pub overlay: String,
    #[serde(skip)]
    pub identifier: Identifier,
    #[serde(skip)]
    pub legacy_models_dir: bool,

    #[serde(flatten)]
    pub json: Value,
}

impl std::fmt::Display for Equipment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        format_mcdoc_asset(AssetKind::Equipment, &self.json, f)
    }
}

impl Equipment {
    pub fn from_json(
        overlay: impl Into<String>,
        identifier: Identifier,
        json: &str,
    ) -> Result<Self, vanilla_mcdoc_rs::Error> {
        let json = parse_mcdoc_object(AssetKind::Equipment, json)?;

        Ok(Self {
            overlay: overlay.into(),
            identifier,
            legacy_models_dir: false,
            json,
        })
    }

    pub fn from_legacy_models_json(
        overlay: impl Into<String>,
        identifier: Identifier,
        json: &str,
    ) -> Result<Self, vanilla_mcdoc_rs::Error> {
        let json = parse_mcdoc_object(AssetKind::Equipment, json)?;

        Ok(Self {
            overlay: overlay.into(),
            identifier,
            legacy_models_dir: true,
            json,
        })
    }

    pub fn path(&self) -> String {
        let prefix = match self.overlay.as_str() {
            "" => String::new(),
            x => format!("{x}/"),
        };
        let dir = if self.legacy_models_dir {
            "models/equipment"
        } else {
            "equipment"
        };
        format!(
            "{}assets/{}/{}/{}.json",
            prefix, self.identifier.namespace, dir, self.identifier.path
        )
    }
}
