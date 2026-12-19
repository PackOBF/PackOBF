use crate::resource_pack::identifier::Identifier;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lang {
    #[serde(skip)]
    pub overlay: String,
    #[serde(skip)]
    pub identifier: Identifier,

    #[serde(flatten)]
    pub json: vanilla_mcdoc_rs::Lang,
}

impl std::fmt::Display for Lang {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let out = self.json.to_compact_json().map_err(|_| std::fmt::Error)?;
        f.write_str(&out)
    }
}

impl Lang {
    pub fn from_json(
        overlay: impl Into<String>,
        identifier: Identifier,
        json: &str,
    ) -> Result<Self, vanilla_mcdoc_rs::Error> {
        let json = vanilla_mcdoc_rs::Lang::from_json(json)?;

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
            "{}assets/{}/lang/{}.json",
            prefix, self.identifier.namespace, self.identifier.path
        )
    }
}
