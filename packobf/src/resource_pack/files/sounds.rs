use crate::resource_pack::files::{format_mcdoc_asset, parse_mcdoc_object};
use vanilla_mcdoc_rs::AssetKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoundDefinitions {
    #[serde(skip)]
    pub overlay: String,
    #[serde(skip)]
    pub namespace: String,

    #[serde(flatten)]
    pub json: Value,
}

impl std::fmt::Display for SoundDefinitions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        format_mcdoc_asset(AssetKind::Sounds, &self.json, f)
    }
}

impl SoundDefinitions {
    pub fn from_json(
        overlay: impl Into<String>,
        namespace: impl Into<String>,
        json: &str,
    ) -> Result<Self, vanilla_mcdoc_rs::Error> {
        let json = parse_mcdoc_object(AssetKind::Sounds, json)?;

        Ok(Self {
            overlay: overlay.into(),
            namespace: namespace.into(),
            json,
        })
    }

    pub fn path(&self) -> String {
        let prefix = match self.overlay.as_str() {
            "" => String::new(),
            x => format!("{x}/"),
        };
        format!("{}assets/{}/sounds.json", prefix, self.namespace)
    }
}
