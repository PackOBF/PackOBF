use crate::resource_pack::files::{format_mcdoc_asset, parse_mcdoc_object};
use crate::resource_pack::identifier::Identifier;
use vanilla_mcdoc_rs::AssetKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Blockstate {
    #[serde(skip)]
    pub overlay: String,
    #[serde(skip)]
    pub identifier: Identifier,

    #[serde(flatten)]
    pub json: Value,
}

impl std::fmt::Display for Blockstate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        format_mcdoc_asset(AssetKind::Blockstate, &self.json, f)
    }
}

impl Blockstate {
    pub fn from_json(
        overlay: impl Into<String>,
        identifier: Identifier,
        json: &str,
    ) -> Result<Self, vanilla_mcdoc_rs::Error> {
        let json = parse_mcdoc_object(AssetKind::Blockstate, json)?;

        Ok(Self {
            overlay: overlay.into(),
            identifier,
            json,
        })
    }

    pub fn path(&self) -> String {
        let prefix = match self.overlay.as_str() {
            "" => String::new(),
            x => format!("{x}/"),
        };
        format!(
            "{}assets/{}/blockstates/{}.json",
            prefix, self.identifier.namespace, self.identifier.path
        )
    }
}
