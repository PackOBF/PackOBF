use crate::resource_pack::files::{format_mcdoc_asset, parse_mcdoc_object};
use crate::resource_pack::identifier::Identifier;
use vanilla_mcdoc_rs::AssetKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    #[serde(skip)]
    pub overlay: String,
    #[serde(skip)]
    pub identifier: Identifier,

    #[serde(flatten)]
    pub json: Value,
}

impl std::fmt::Display for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        format_mcdoc_asset(AssetKind::Item, &self.json, f)
    }
}

impl Item {
    pub fn from_json(
        overlay: impl Into<String>,
        identifier: Identifier,
        json: &str,
    ) -> Result<Self, vanilla_mcdoc_rs::Error> {
        let json = parse_mcdoc_object(AssetKind::Item, json)?;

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
            "{}assets/{}/items/{}.json",
            prefix, self.identifier.namespace, self.identifier.path
        )
    }
}
