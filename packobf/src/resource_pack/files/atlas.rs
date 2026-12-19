use crate::minecraft::builtin_files::AtlasType;
use crate::minecraft::json::atlas::*;
use crate::resource_pack::identifier::Identifier;
use crate::utils::{clean_json_numbers, deserialize_json};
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
        let mut val = serde_json::to_value(&self.json).map_err(|_| std::fmt::Error)?;
        clean_json_numbers(&mut val);
        write!(f, "{}", serde_json::to_string(&val).map_err(|_| std::fmt::Error)?)
    }
}

impl Atlas {
    pub fn from_json(
        overlay: impl Into<String>,
        atlas_type: AtlasType,
        json: &str,
    ) -> Result<Self, serde_json::Error> {
        let json = deserialize_json(json)?;

        Ok(Self {
            overlay: overlay.into(),
            atlas_type,
            json,
        })
    }

    pub fn path(&self) -> String {
        let prefix = match self.overlay.as_str() {
            "" => "".to_string(),
            x => format!("{x}/"),
        };
        format!(
            "{prefix}assets/minecraft/atlases/{}.json",
            self.atlas_type
        )
    }


    pub fn get_identifier(&self, texture_id: &Identifier) -> Option<Identifier> {
        let mut result: Option<Identifier> = None;

        for source in &self.json.sources {
            match source {
                java_assets_atlas_SpriteSource::Single { resource, sprite } => {
                    let name = sprite.as_ref().unwrap_or(resource);
                    if name == texture_id && result.is_none() {
                        result = Some(resource.clone());
                    }
                }
                java_assets_atlas_SpriteSource::Directory { source, prefix }
                    if texture_id.path.starts_with(prefix) => {
                    if result.is_none() {
                        let remaining_path = &texture_id.path[prefix.len()..];
                        let source_prefix = directory_source_prefix(source);
                        result = Some(Identifier {
                            namespace: texture_id.namespace.clone(),
                            path: format!("{source_prefix}{remaining_path}"),
                        });
                    }
                }
                java_assets_atlas_SpriteSource::Filter { pattern } if result.is_some() => {
                    if filter_matches(pattern, texture_id) {
                        result = None;
                    }
                }
                _ => {}
            }
        }

        result
    }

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
                    let source_prefix = directory_source_prefix(source);
                    if let Some(path) = texture_id.path.strip_prefix(source_prefix.as_ref()) {
                        sprites.push(Identifier::new(
                            texture_id.namespace.clone(),
                            format!("{prefix}{path}"),
                        ));
                    }
                }
                java_assets_atlas_SpriteSource::Unstitch { resource, regions, .. }
                    if resource == texture_id =>
                {
                    sprites.extend(regions.iter().map(|region| region.sprite.clone()));
                }
                java_assets_atlas_SpriteSource::PalettedPermutations {
                    textures,
                    permutations,
                    separator,
                    ..
                } if textures.contains(texture_id) => {
                    let sep = separator.as_deref().unwrap_or("_");
                    sprites.extend(permutations.keys().map(|permutation| {
                        Identifier::new(
                            texture_id.namespace.clone(),
                            format!("{}{sep}{permutation}", texture_id.path),
                        )
                    }));
                }
                java_assets_atlas_SpriteSource::Filter { pattern } => {
                    sprites.retain(|sprite| !filter_matches(pattern, sprite));
                }
                _ => {}
        }
    }
        sprites
    }

    pub fn get_direct_sprites(&self, texture_id: &Identifier) -> Vec<Identifier> {
        let mut sprites = Vec::new();
        for source in &self.json.sources {
            match source {
                java_assets_atlas_SpriteSource::Single { resource, sprite }
                    if resource == texture_id =>
                {
                    sprites.push(sprite.clone().unwrap_or_else(|| resource.clone()));
                }
                java_assets_atlas_SpriteSource::Directory { source, prefix } => {
                    let source_prefix = directory_source_prefix(source);
                    if let Some(path) = texture_id.path.strip_prefix(source_prefix.as_ref()) {
                        sprites.push(Identifier::new(
                            texture_id.namespace.clone(),
                            format!("{prefix}{path}"),
                        ));
                    }
                }
                java_assets_atlas_SpriteSource::Filter { pattern } => {
                    sprites.retain(|sprite| !filter_matches(pattern, sprite));
                }
                _ => {}
            }
        }
        sprites
    }

pub fn has_declared_sprite(&self, sprite_id: &Identifier) -> bool {
    let mut declared = false;
    for source in &self.json.sources {
        match source {
            java_assets_atlas_SpriteSource::Single { resource, sprite } => {
                if sprite.as_ref().unwrap_or(resource) == sprite_id {
                    declared = true;
                }
            }
            java_assets_atlas_SpriteSource::Unstitch { regions, .. } => {
                if regions.iter().any(|region| &region.sprite == sprite_id) {
                    declared = true;
                }
            }
            java_assets_atlas_SpriteSource::PalettedPermutations {
                textures,
                permutations,
                separator,
                ..
            } => {
                let sep = separator.as_deref().unwrap_or("_");
                if textures.iter().any(|texture| {
                    permutations.keys().any(|permutation| {
                        Identifier::new(
                            texture.namespace.clone(),
                            format!("{}{sep}{permutation}", texture.path),
                        ) == *sprite_id
                    })
                }) {
                    declared = true;
                }
            }
            java_assets_atlas_SpriteSource::Filter { pattern } => {
                if declared && filter_matches(pattern, sprite_id) {
                    declared = false;
                }
            }
            java_assets_atlas_SpriteSource::Directory { .. } => {}
        }
    }
    declared
}
}

/// Returns `source` normalized as a directory prefix with a trailing `'/'`.
///
/// Avoids allocating when `source` is empty or already ends with `'/'`,
/// returning [`Cow::Borrowed`] in those cases and [`Cow::Owned`] otherwise.
///
/// # Examples
///
/// ```
/// use packobf::resource_pack::files::atlas::directory_source_prefix;
///
/// assert_eq!(directory_source_prefix(""), "");
/// assert_eq!(directory_source_prefix("dir/"), "dir/");
/// assert_eq!(directory_source_prefix("dir"), "dir/");
/// ```
pub fn directory_source_prefix(source: &str) -> std::borrow::Cow<'_, str> {
    if source.is_empty() || source.ends_with('/') {
        std::borrow::Cow::Borrowed(source)
    } else {
        std::borrow::Cow::Owned(format!("{source}/"))
    }
}

fn filter_matches(pattern: &java_assets_atlas_FilterPattern, id: &Identifier) -> bool {
    let ns_match = pattern.namespace.as_ref().is_none_or(|regex| {
        Regex::new(regex).is_ok_and(|re| re.is_match(&id.namespace))
    });
    let path_match = pattern.path.as_ref().is_none_or(|regex| {
        Regex::new(regex).is_ok_and(|re| re.is_match(&id.path))
    });
    ns_match && path_match
}
