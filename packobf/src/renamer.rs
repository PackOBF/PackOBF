use crate::minecraft::builtin_files;
use crate::minecraft::builtin_files::AtlasType;
use crate::process_runner::ProcessRunner;
use crate::resource_pack::files::atlas::Atlas;
use crate::resource_pack::files::pack_mcmeta::PackMcmeta;
use crate::resource_pack::identifier::Identifier;
use crate::resource_pack::mapping::{self, Mapping, TextureMappings};
use crate::resource_pack::pack::{Asset, ResourcePack};
use crate::version::{self, MinecraftVersion};
use crate::{LogLevel, LogMessage, profile_scope};
use itertools::Itertools;
use std::collections::HashMap;
use tokio::sync::mpsc::UnboundedSender;

// Source is the folder where the assets are located, and Prefix is the prefix that will be added to
// the identifier. Source and Prefix are intentionally different to confuse people trying to extract
// resources from the pack.
const BLOCKS_SOURCE: &str = "-";
const BLOCKS_SOURCE_PATH: &str = "-/";
const BLOCKS_PREFIX: &str = "_/";

const ITEMS_SOURCE: &str = "_";
const ITEMS_SOURCE_PATH: &str = "_/";
const ITEMS_PREFIX: &str = "-/";

#[derive(Clone, Copy, Debug)]
struct AtlasSupport {
    /// Whether `assets/minecraft/atlases/items.json` should be used/emitted (MC 1.21.11+ or untargeted).
    emit_items_atlas: bool,
    /// Whether item textures (when `emit_items_atlas` is true) must also be exposed in `blocks.json`
    /// so MC 1.21.1-1.21.10 clients (which have no `items.json`) can resolve them.
    include_items_in_blocks: bool,
}

impl AtlasSupport {
    fn for_pack(pack: &ResourcePack) -> Self {
        let target = version::get_version();
        let items_atlas_min = MinecraftVersion::V1_21_11 as u8;
        if target == 0 {
            let supports_pre_1_21_11 = pack
                .pack_mcmeta
                .as_ref()
                .and_then(PackMcmeta::format_range)
                .is_none_or(|(min_fmt, _)| min_fmt < i32::from(items_atlas_min));
            Self {
                emit_items_atlas: true,
                include_items_in_blocks: supports_pre_1_21_11,
            }
        } else {
            Self {
                emit_items_atlas: target >= items_atlas_min,
                include_items_in_blocks: false,
            }
        }
    }
}

macro_rules! generate_mappings {
    ($asset:path, $category:expr, $pack:expr, $id_counter:expr, $mapping:expr, $is_in_vanilla:expr) => {
        let mut ids: Vec<&Identifier> = $pack.assets
            .iter()
            .filter_map(|asset| {
                if let $asset(asset) = asset {
                    let id = &asset.identifier;
                    if id.namespace != "minecraft" || !$is_in_vanilla(&id.to_string()) {
                        Some(id)
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();

        ids.sort_by(|a, b| {
            let a_usage = $id_counter.get_usage_count(&a, $category);
            let b_usage = $id_counter.get_usage_count(&b, $category);

            // Higher usage first
            b_usage
                .cmp(&a_usage)
                // Stable deterministic fallback so the same resource pack is generated each time
                .then_with(|| a.to_string().cmp(&b.to_string()))
        });
        let mut count = 0;
        for identifier in ids {
            let id_string = identifier.to_string();
            if !$mapping.contains_key(&id_string) {
                let new_identifier = format!("_:{}", generate_short_name(count, true));
                $mapping.insert(id_string, new_identifier);
                count += 1;
            }
        }
    };
}

pub fn rename_files(
    logger: &UnboundedSender<LogMessage>,
    pack: &mut ResourcePack,
    mapping: &mut Mapping,
    process_runner: &ProcessRunner,
) {
    profile_scope!(std::any::type_name_of_val(&rename_files));
    let id_counter = &mapping::get_id_usage_counter();
    let atlas_support = AtlasSupport::for_pack(pack);
    rename_overlays(pack, &mut mapping.overlay_mappings);

    process_runner.install(|| {
        rayon::scope(|s| {
            s.spawn(|_| {
                profile_scope!("generate_sound_mappings");
                generate_mappings!(Asset::Sound, mapping::IdCategory::Sound, &pack, id_counter, &mut mapping.sound_mappings, builtin_files::is_in_sounds);
            });
            s.spawn(|_| {
                profile_scope!("generate_model_mappings");
                generate_mappings!(Asset::Model, mapping::IdCategory::Model, &pack, id_counter, &mut mapping.model_mappings, builtin_files::is_in_models);
            });
            generate_texture_mappings(
                logger,
                pack,
                id_counter,
                &mut mapping.texture_mappings,
                atlas_support,
            );
        });
    });
    rebuild_atlases(pack, &mapping.texture_mappings, atlas_support);
}

fn rename_overlays(pack: &mut ResourcePack, mapping: &mut HashMap<String, String>) {
    profile_scope!(std::any::type_name_of_val(&rename_overlays));
    if let Some(mcmeta) = pack.pack_mcmeta.as_mut()
        && let Some(overlay) = mcmeta.overlays.as_mut()
        && let Some(entries) = overlay.entries.as_mut()
    {
        let mut count = 0;
        for entry in entries.iter_mut() {
            let new_name = mapping
                .entry(entry.directory.clone())
                .or_insert_with(|| {
                    let name = generate_short_name(count, false);
                    count += 1;
                    name
                })
                .clone();
            entry.directory = new_name;
        }
    }
}

fn generate_texture_mappings(
    logger: &UnboundedSender<LogMessage>,
    pack: &ResourcePack,
    id_counter: &mapping::IdUsageCounter,
    mappings: &mut TextureMappings,
    atlas_support: AtlasSupport,
) {
    profile_scope!(std::any::type_name_of_val(&generate_texture_mappings));
    let mut textures: Vec<&Identifier> = pack.assets
        .iter()
        .filter_map(|asset| {
            if let Asset::AssetTexture(texture) = asset {
                let id = &texture.identifier;
                if id.namespace != "minecraft" ||
                    !builtin_files::is_in_textures(id.to_string().as_str()) {
                    Some(id)
                } else {
                    None
                }
            } else {
                None
            }
        })
        .collect::<Vec<_>>();

    textures.sort_by(|a, b| {
        let a_usage = texture_usage(pack, a, id_counter);
        let b_usage = texture_usage(pack, b, id_counter);

        // Higher usage first
        b_usage
            .cmp(&a_usage)
            // Stable deterministic fallback so the same resource pack is generated each time
            .then_with(|| a.to_string().cmp(&b.to_string()))
    });

    let mut per_folder_count: HashMap<String, usize> = HashMap::new();
    let font_textures: Vec<String> = std::iter::from_fn(|| id_counter.font_textures.pop()).collect();

    for texture in textures {
        if mappings.assets_mapping.contains_key(texture) {
            continue;
        }
        let texture_id = texture.to_string();
        let mut in_items_direct = false;
        let mut in_blocks_direct = false;
        let mut in_indirect_atlas = false;
        let mut in_other_atlas = false;
        let in_font = font_textures.contains(&texture_id);
        let mut aliases = Vec::new();
        let mut paletted_suffixes = Vec::new();

        for asset in &pack.assets {
            if let Asset::Atlas(asset) = asset {
                match asset.atlas_type {
                    AtlasType::Blocks => {
                        let direct = asset.get_direct_sprites(texture);
                        if !direct.is_empty() {
                            in_blocks_direct = true;
                            aliases.extend(direct);
                        }
                        if asset.uses_indirect_texture(texture) {
                            in_indirect_atlas = true;
                            paletted_suffixes
                                .extend(asset.get_paletted_permutation_suffixes(texture));
                        }
                    }
                    AtlasType::Items => {
                        let direct = asset.get_direct_sprites(texture);
                        if !direct.is_empty() {
                            if atlas_support.emit_items_atlas {
                                in_items_direct = true;
                            } else {
                                in_blocks_direct = true;
                            }
                            aliases.extend(direct);
                        }
                        if asset.uses_indirect_texture(texture) {
                            in_indirect_atlas = true;
                            paletted_suffixes
                                .extend(asset.get_paletted_permutation_suffixes(texture));
                        }
                    }
                    _ => {
                        if asset.references_texture(texture) {
                            in_other_atlas = true;
                        }
                    }
                }
            }
        }
        if in_other_atlas {
            continue;
        }
        match builtin_files::get_atlas(texture.path.as_str()) {
            Some(AtlasType::Blocks) => {
                in_blocks_direct = true;
            }
            Some(AtlasType::Items) => {
                if atlas_support.emit_items_atlas {
                    in_items_direct = true;
                } else {
                    in_blocks_direct = true;
                }
            }
            _ => {}
        }
        let (asset_prefix, reference_prefix) = if in_blocks_direct {
            if in_items_direct {
                let _ = logger.send(LogMessage {
                    level: LogLevel::Warning,
                    message: format!(
                        "'{texture_id}' is both in blocks and items atlas. Using blocks atlas.",
                    ),
                });
            }
            (BLOCKS_SOURCE_PATH, BLOCKS_PREFIX)
        } else if in_items_direct {
            (ITEMS_SOURCE_PATH, ITEMS_PREFIX)
        } else if in_font || in_indirect_atlas {
            ("", "")
        } else {
            continue;
        };
        let count = per_folder_count.entry(asset_prefix.to_string()).or_insert(0);

        let name = generate_short_name(*count, true);
        let relocated = Identifier::new("_", format!("{asset_prefix}{name}"));
        mappings.assets_mapping.insert(texture.clone(), relocated.clone());

        if in_blocks_direct || in_items_direct || in_font {
            mappings
                .refenrence_mappings
                .insert(texture_id, format!("_:{reference_prefix}{name}"));
            for alias in aliases {
                mappings
                    .refenrence_mappings
                    .insert(alias.to_string(), format!("_:{reference_prefix}{name}"));
            }
        }
        for (orig_sprite, suffix) in paletted_suffixes {
            mappings
                .refenrence_mappings
                .insert(orig_sprite.to_string(), format!("_:{}{suffix}", relocated.path));
        }
        *count += 1;
    }
}

fn texture_usage(
    pack: &ResourcePack,
    id: &Identifier,
    counter: &mapping::IdUsageCounter,
) -> usize {
    profile_scope!(std::any::type_name_of_val(&texture_usage));
    let direct = counter.get_usage_count(id, mapping::IdCategory::Texture);
    pack.assets
        .iter()
        .filter_map(|asset| {
            if let Asset::Atlas(atlas) = asset {
                Some(atlas)
            } else {
                None
            }
        })
        .flat_map(|atlas| atlas.get_sprites(id))
        .unique()
        .map(|sprite| counter.get_usage_count(&sprite, mapping::IdCategory::Texture))
        .fold(direct, usize::saturating_add)
}

fn rebuild_atlases(
    pack: &mut ResourcePack,
    mappings: &TextureMappings,
    atlas_support: AtlasSupport,
) {
    profile_scope!(std::any::type_name_of_val(&rebuild_atlases));
    let has_blocks_files = mappings
        .assets_mapping
        .values()
        .any(|id| id.path.starts_with(BLOCKS_SOURCE_PATH));
    let has_items_files = mappings
        .assets_mapping
        .values()
        .any(|id| id.path.starts_with(ITEMS_SOURCE_PATH));

    let mut specs = vec![(
        AtlasType::Blocks,
        BLOCKS_SOURCE,
        BLOCKS_SOURCE_PATH,
        BLOCKS_PREFIX,
        has_blocks_files,
        atlas_support.include_items_in_blocks && has_items_files,
    )];
    if atlas_support.emit_items_atlas {
        specs.push((
            AtlasType::Items,
            ITEMS_SOURCE,
            ITEMS_SOURCE_PATH,
            ITEMS_PREFIX,
            has_items_files,
            false,
        ));
    }

    let strip_unknown = crate::resource_pack::files::get_strip_unknown_fields();

    for (
        atlas_type,
        source,
        asset_prefix,
        sprite_prefix,
        include_primary_dir,
        include_extra_items_dir,
    ) in specs
    {
        let directory = || vanilla_mcdoc_rs::SpriteSource::directory(source, sprite_prefix);
        let items_directory =
            || vanilla_mcdoc_rs::SpriteSource::directory(ITEMS_SOURCE, ITEMS_PREFIX);
        let mut base_exists = false;
        pack.assets.retain_mut(|asset| {
            let Asset::Atlas(atlas) = asset else {
                return true;
            };
            if atlas.atlas_type != atlas_type {
                return true;
            }
            base_exists |= atlas.overlay.is_empty();
            atlas.json.sources.retain_mut(|source| match source {
                vanilla_mcdoc_rs::SpriteSource::Directory { .. } => false,
                vanilla_mcdoc_rs::SpriteSource::Single {
                    resource, sprite, ..
                } => {
                    let resource_id = Identifier::from(&*resource);
                    let Some(relocated) = mappings.assets_mapping.get(&resource_id) else {
                        return true;
                    };
                    let original_sprite = sprite.as_ref().unwrap_or(resource);
                    let mapped_sprite = mappings
                        .refenrence_mappings
                        .get(&original_sprite.to_string())
                        .map(|id| vanilla_mcdoc_rs::Identifier::parse(id));
                    if let Some(name) = relocated.path.strip_prefix(asset_prefix)
                        && let Some(mapped_sprite) = &mapped_sprite
                        && mapped_sprite.namespace == relocated.namespace
                        && mapped_sprite.path == format!("{sprite_prefix}{name}")
                    {
                        return false;
                    }

                    *sprite = Some(mapped_sprite.unwrap_or_else(|| original_sprite.clone()));
                    *resource = vanilla_mcdoc_rs::Identifier::from(relocated);
                    true
                }
                vanilla_mcdoc_rs::SpriteSource::Unstitch { resource, .. } => {
                    let resource_id = Identifier::from(&*resource);
                    if let Some(relocated) = mappings.assets_mapping.get(&resource_id) {
                        *resource = vanilla_mcdoc_rs::Identifier::from(relocated);
                    }
                    true
                }
                vanilla_mcdoc_rs::SpriteSource::PalettedPermutations {
                    textures,
                    palette_key,
                    permutations,
                    ..
                } => {
                    for tex in textures.iter_mut() {
                        let tex_id = Identifier::from(&*tex);
                        if let Some(relocated) = mappings.assets_mapping.get(&tex_id) {
                            *tex = vanilla_mcdoc_rs::Identifier::from(relocated);
                        }
                    }
                    let key_id = Identifier::from(&*palette_key);
                    if let Some(relocated) = mappings.assets_mapping.get(&key_id) {
                        *palette_key = vanilla_mcdoc_rs::Identifier::from(relocated);
                    }
                    for palette in permutations.values_mut() {
                        let palette_id = Identifier::from(&*palette);
                        if let Some(relocated) = mappings.assets_mapping.get(&palette_id) {
                            *palette = vanilla_mcdoc_rs::Identifier::from(relocated);
                        }
                    }
                    true
                }
                _ => true,
            });
            if include_primary_dir {
                atlas.json.sources.push(directory());
            }
            if include_extra_items_dir {
                atlas.json.sources.push(items_directory());
            }
            !atlas.json.sources.is_empty() || (!strip_unknown && !atlas.json.extra.is_empty())
        });

        if !base_exists && (include_primary_dir || include_extra_items_dir) {
            let mut sources = Vec::new();
            if include_primary_dir {
                sources.push(directory());
            }
            if include_extra_items_dir {
                sources.push(items_directory());
            }
            pack.assets.push(Asset::Atlas(Atlas {
                overlay: String::new(),
                json: vanilla_mcdoc_rs::Atlas {
                    sources,
                    extra: serde_json::Map::new(),
                },
                atlas_type,
            }));
        }
    }
}

fn generate_short_name(mut id: usize, dots: bool) -> String {
    let charset = format!("abcdefghijklmnopqrstuvwxyz0123456789_-{}", if dots { "." } else { "" });
    let base = charset.len();
    let bytes = charset.as_bytes();

    let mut name = String::new();
    loop {
        let rem = id % base;
        name.push(bytes[rem] as char);
        id /= base;

        if id == 0 {
            break;
        }
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_short_name() {
        assert_eq!(generate_short_name(0, false), "a");
        assert_eq!(generate_short_name(38, true), ".");
        assert_eq!(generate_short_name(38, false), "ab");
    }
}
