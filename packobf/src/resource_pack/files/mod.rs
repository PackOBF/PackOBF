pub mod asset_texture;
pub mod atlas;
pub mod blockstate;
pub mod equipment;
pub mod font;
pub mod item;
pub mod json;
pub mod lang;
pub mod model;
pub mod pack_mcmeta;
pub mod shader;
pub mod sound;
pub mod sounds;
pub mod texture;
pub mod unknown_file;
pub mod unknowntexture;

use crate::resource_pack::identifier::Identifier;
use crate::resource_pack::mapping::{IdCategory, get_id_usage_counter, get_mappings};
use crate::version::get_target_mc_version;
use vanilla_mcdoc_rs::{AssetKind, AssetRef, AssetRefKind, Remapper, TransformOptions};
use serde_json::Value;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};

static STRIP_UNKNOWN_FIELDS: AtomicBool = AtomicBool::new(true);

pub fn set_strip_unknown_fields(strip: bool) {
    STRIP_UNKNOWN_FIELDS.store(strip, Ordering::Relaxed);
}

pub fn get_strip_unknown_fields() -> bool {
    STRIP_UNKNOWN_FIELDS.load(Ordering::Relaxed)
}

pub(crate) fn parse_mcdoc_object(kind: AssetKind, json: &str) -> Result<Value, vanilla_mcdoc_rs::Error> {
    let value = vanilla_mcdoc_rs::parse_value(json)?;
    if !value.is_object() {
        return Err(vanilla_mcdoc_rs::Error::InvalidRootType { expected: "object" });
    }
    let target_version = get_target_mc_version();
    vanilla_mcdoc_rs::visit_ids(kind, &value, target_version.as_ref(), &mut record_asset_ref)?;
    Ok(value)
}

pub(crate) fn record_asset_ref(reference: AssetRef) {
    let counter = get_id_usage_counter();
    let id = Identifier::from(&reference.id);
    match reference.kind {
        AssetRefKind::Model => {
            counter.increment_counter(id, IdCategory::Model);
        }
        AssetRefKind::Texture if reference.path_prefix.is_none() => {
            counter.increment_counter(id, IdCategory::Texture);
        }
        AssetRefKind::FontTexture => {
            counter.font_textures.push(id.to_string());
            counter.increment_counter(id, IdCategory::Texture);
        }
        AssetRefKind::Sound => {
            counter.increment_counter(id, IdCategory::Sound);
        }
        _ => {}
    }
}

pub(crate) struct PackObfRemapper;

impl Remapper for PackObfRemapper {
    fn remap(&self, reference: &AssetRef) -> Option<String> {
        let mappings = get_mappings();
        match reference.kind {
            AssetRefKind::Model => {
                Some(mappings.apply_mapping(&reference.id.to_string(), IdCategory::Model))
            }
            AssetRefKind::Texture if reference.path_prefix.is_none() => {
                Some(mappings.apply_mapping(&reference.id.to_string(), IdCategory::Texture))
            }
            AssetRefKind::FontTexture => {
                let id = Identifier::from(&reference.id);
                Some(format!(
                    "{}.png",
                    mappings.texture_mappings.asset_identifier(&id)
                ))
            }
            AssetRefKind::Sound => {
                Some(mappings.apply_mapping(&reference.id.to_string(), IdCategory::Sound))
            }
            _ => None,
        }
    }
}

pub(crate) fn format_mcdoc_asset(
    kind: AssetKind,
    value: &Value,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    let mut val = value.clone();
    let options = TransformOptions {
        target_version: get_target_mc_version(),
        clean_numbers: true,
        strip_unknown_fields: get_strip_unknown_fields(),
    };
    let out = vanilla_mcdoc_rs::transform_to_string(kind, &mut val, &options, &PackObfRemapper)
        .map_err(|_| fmt::Error)?;
    f.write_str(&out)
}
