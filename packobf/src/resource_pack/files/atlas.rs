use crate::minecraft::builtin_files::AtlasType;
use crate::resource_pack::identifier::Identifier;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Atlas {
    #[serde(skip)]
    pub overlay: String,
    #[serde(skip)]
    pub atlas_type: AtlasType,

    #[serde(flatten)]
    pub json: vanilla_mcdoc_rs::Atlas,
}

impl std::fmt::Display for Atlas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let out = self
            .json
            .to_compact_json_with_options(super::get_strip_unknown_fields())
            .map_err(|_| std::fmt::Error)?;
        f.write_str(&out)
    }
}

impl Atlas {
    pub fn from_json(
        overlay: impl Into<String>,
        atlas_type: AtlasType,
        json: &str,
    ) -> Result<Self, vanilla_mcdoc_rs::Error> {
        let json = vanilla_mcdoc_rs::Atlas::from_json(json)?;

        Ok(Self {
            overlay: overlay.into(),
            atlas_type,
            json,
        })
    }

    pub fn path(&self) -> String {
        let prefix = match self.overlay.as_str() {
            "" => String::new(),
            x => format!("{x}/"),
        };
        format!(
            "{prefix}assets/minecraft/atlases/{}.json",
            self.atlas_type
        )
    }


    pub fn get_identifier(&self, texture_id: &Identifier) -> Option<Identifier> {
        self.json
            .get_identifier(&vanilla_mcdoc_rs::Identifier::from(texture_id))
            .map(Identifier::from)
    }

    pub fn get_sprites(&self, texture_id: &Identifier) -> Vec<Identifier> {
        self.json
            .get_sprites(&vanilla_mcdoc_rs::Identifier::from(texture_id))
            .into_iter()
            .map(Identifier::from)
            .collect()
    }

    pub fn get_direct_sprites(&self, texture_id: &Identifier) -> Vec<Identifier> {
        self.json
            .get_direct_sprites(&vanilla_mcdoc_rs::Identifier::from(texture_id))
            .into_iter()
            .map(Identifier::from)
            .collect()
    }

    pub fn has_declared_sprite(&self, sprite_id: &Identifier) -> bool {
        self.json
            .has_declared_sprite(&vanilla_mcdoc_rs::Identifier::from(sprite_id))
    }
}
