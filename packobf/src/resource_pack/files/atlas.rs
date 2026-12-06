use crate::minecraft::builtin_files::AtlasType;
use crate::minecraft::json::atlas::*;
use crate::resource_pack::identifier::Identifier;
use crate::utils::clean_json_numbers;
use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Atlas {
    #[serde(skip)]
    pub overlay: String,
    #[serde(skip)]
    pub atlas_type: AtlasType,

    #[serde(flatten)]
    pub json: java_assets_atlas_Atlas,
}

impl std::fmt::Display for Atlas {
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

impl Atlas {
    pub fn from_json(
        overlay: impl Into<String>,
        atlas_type: AtlasType,
        json: &str,
    ) -> Result<Self, serde_json::Error> {
        let mut atlas: Self = serde_json::from_str(json)?;

        atlas.overlay = overlay.into();
        atlas.atlas_type = atlas_type;

        Ok(atlas)
    }

    pub fn path(&self) -> String {
        let prefix = match self.overlay.as_str() {
            "" => "".to_string(),
            x => format!("{x}/"),
        };
        format!("{prefix}assets/minecraft/atlases/{}.json", self.atlas_type)
    }

    /// Resolves a sprite name to its backing texture through the first matching
    /// single or directory source. Atlas filters apply to the sprite name.
    pub fn get_identifier(&self, sprite_id: &Identifier) -> Option<Identifier> {
        let resource = self.json.sources.iter().find_map(|source| match source {
            java_assets_atlas_SpriteSource::Single { resource, sprite }
                if sprite.as_ref().unwrap_or(resource) == sprite_id =>
            {
                Some(resource.clone())
            }
            java_assets_atlas_SpriteSource::Directory { source, prefix } => {
                let remainder = sprite_id.path.strip_prefix(prefix)?;
                Some(Identifier::new(
                    &sprite_id.namespace,
                    format!("{source}{remainder}"),
                ))
            }
            _ => None,
        })?;

        (!self.is_filtered(sprite_id)).then_some(resource)
    }

    /// Lists sprite names produced by this texture, excluding names matched by
    /// an atlas filter. Permutation names have no guaranteed order.
    pub fn get_sprites(&self, texture_id: &Identifier) -> Vec<Identifier> {
        let mut sprites = Vec::new();
        for source in &self.json.sources {
            match source {
                java_assets_atlas_SpriteSource::Single { resource, sprite }
                    if resource == texture_id =>
                {
                    sprites.push(sprite.clone().unwrap_or_else(|| resource.clone()));
                }
                java_assets_atlas_SpriteSource::Directory { source, prefix } => {
                    if let Some(path) = texture_id.path.strip_prefix(source) {
                        sprites.push(Identifier::new(
                            texture_id.namespace.clone(),
                            format!("{prefix}{path}"),
                        ));
                    }
                }
                java_assets_atlas_SpriteSource::Unstitch {
                    resource, regions, ..
                } if resource == texture_id => {
                    sprites.extend(regions.iter().map(|region| region.sprite.clone()));
                }
                java_assets_atlas_SpriteSource::PalettedPermutations {
                    textures,
                    permutations,
                    separator,
                    ..
                } if textures.contains(texture_id) => {
                    sprites.extend(permutations.keys().map(|permutation| {
                        Identifier::new(
                            texture_id.namespace.clone(),
                            format!(
                                "{}{}{permutation}",
                                texture_id.path,
                                separator.as_deref().unwrap_or_default()
                            ),
                        )
                    }));
                }
                _ => {}
            }
        }

        sprites.retain(|sprite| !self.is_filtered(sprite));
        sprites
    }

    /// Checks sources that can declare a sprite without scanning the pack's
    /// textures. Directory sources need a texture to expand their prefix.
    pub fn has_declared_sprite(&self, sprite_id: &Identifier) -> bool {
        self.json.sources.iter().any(|source| match source {
            java_assets_atlas_SpriteSource::Single { resource, sprite } => {
                sprite.as_ref().unwrap_or(resource) == sprite_id
            }
            java_assets_atlas_SpriteSource::Unstitch { regions, .. } => {
                regions.iter().any(|region| &region.sprite == sprite_id)
            }
            java_assets_atlas_SpriteSource::PalettedPermutations {
                textures,
                permutations,
                separator,
                ..
            } => textures.iter().any(|texture| {
                permutations.keys().any(|permutation| {
                    Identifier::new(
                        texture.namespace.clone(),
                        format!(
                            "{}{}{permutation}",
                            texture.path,
                            separator.as_deref().unwrap_or_default()
                        ),
                    ) == *sprite_id
                })
            }),
            java_assets_atlas_SpriteSource::Directory { .. }
            | java_assets_atlas_SpriteSource::Filter { .. } => false,
        }) && !self.is_filtered(sprite_id)
    }

    fn is_filtered(&self, sprite: &Identifier) -> bool {
        self.json.sources.iter().any(|source| {
            let java_assets_atlas_SpriteSource::Filter { pattern } = source else {
                return false;
            };
            let matches = |pattern: &Option<String>, value: &str| {
                pattern.as_ref().is_none_or(|pattern| {
                    Regex::new(pattern).is_ok_and(|regex| regex.is_match(value))
                })
            };
            let namespace_matches = matches(&pattern.namespace, &sprite.namespace);
            let path_matches = matches(&pattern.path, &sprite.path);
            namespace_matches && path_matches
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_identifier_resolves_single_and_directory_sprite_names() -> Result<(), serde_json::Error>
    {
        let atlas = Atlas::from_json(
            "",
            AtlasType::Blocks,
            r#"{"sources":[
            {"type":"single","resource":"demo:raw/stone","sprite":"demo:icon/stone"},
            {"type":"directory","source":"block","prefix":"tile"},
            {"type":"filter","pattern":{"namespace":"demo","path":"^tile/hidden$"}}
        ]}"#,
        )?;

        for (sprite, resource) in [
            ("demo:icon/stone", Some("demo:raw/stone")),
            ("demo:tile/stone", Some("demo:block/stone")),
            ("demo:tile/hidden", None),
            ("other:tile/hidden", Some("other:block/hidden")),
            ("demo:unlisted", None),
        ] {
            assert_eq!(
                atlas.get_identifier(&Identifier::parse(sprite)),
                resource.map(Identifier::parse)
            );
        }
        Ok(())
    }

    #[test]
    fn get_sprites_lists_unstitch_regions_that_pass_filters() -> Result<(), serde_json::Error> {
        let atlas = Atlas::from_json(
            "",
            AtlasType::Blocks,
            r#"{"sources":[
            {"type":"unstitch","resource":"demo:sheet","regions":[
                {"sprite":"demo:visible","x":0,"y":0,"width":0.5,"height":1},
                {"sprite":"demo:hidden","x":0.5,"y":0,"width":0.5,"height":1}
            ]},
            {"type":"filter","pattern":{"path":"^hidden$"}},
            {"type":"filter","pattern":{"path":"["}}
        ]}"#,
        )?;

        assert_eq!(
            atlas.get_sprites(&Identifier::parse("demo:sheet")),
            [Identifier::parse("demo:visible")]
        );
        assert!(
            atlas
                .get_sprites(&Identifier::parse("demo:other"))
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn has_declared_sprite_uses_palette_separator_and_filters() -> Result<(), serde_json::Error> {
        let atlas = Atlas::from_json(
            "",
            AtlasType::Blocks,
            r#"{"sources":[
            {"type":"paletted_permutations","textures":["demo:stone"],"palette_key":"demo:base",
             "permutations":{"red":"demo:red","blue":"demo:blue"},"separator":"-"},
            {"type":"filter","pattern":{"path":"-blue$"}}
        ]}"#,
        )?;

        assert!(atlas.has_declared_sprite(&Identifier::parse("demo:stone-red")));
        assert!(!atlas.has_declared_sprite(&Identifier::parse("demo:stone-blue")));
        assert!(!atlas.has_declared_sprite(&Identifier::parse("demo:stone_red")));
        Ok(())
    }

    #[test]
    fn get_sprites_uses_underscore_when_palette_separator_is_omitted()
    -> Result<(), serde_json::Error> {
        let atlas = Atlas::from_json(
            "",
            AtlasType::Blocks,
            r#"{"sources":[
            {"type":"paletted_permutations","textures":["demo:stone"],"palette_key":"demo:base",
             "permutations":{"red":"demo:red"}}
        ]}"#,
        )?;

        assert_eq!(
            atlas.get_sprites(&Identifier::parse("demo:stone")),
            [Identifier::parse("demo:stone_red")]
        );
        Ok(())
    }
}
