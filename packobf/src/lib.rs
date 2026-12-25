pub mod cache;
pub mod deflate;
pub mod file_parser;
pub mod minecraft;
pub mod optimized_zip_writer;
pub mod options;
pub mod overlay_remover;
pub mod profiler;
pub mod renamer;
pub mod resource_pack;
pub mod usage_checker;
pub mod version;
mod process_runner;

use crate::LogLevel::{Info, Warning};
use crate::cache::Cache;
use crate::optimized_zip_writer::OptimizedZipWriter;
use crate::options::Options;
use crate::process_runner::ProcessRunner;
use crate::resource_pack::files::asset_texture::AssetTexture;
use crate::resource_pack::files::atlas::Atlas;
use crate::resource_pack::files::shader::{self, Shader};
use crate::resource_pack::identifier::Identifier;
use crate::resource_pack::mapping;
use crate::resource_pack::mapping::{IdUsageCounter, Mapping};
use crate::resource_pack::pack::{Asset, ResourcePack};
use dashmap::DashMap;
use rayon::prelude::*;
use std::borrow::Cow;
use std::error::Error;
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicU32, Ordering};
use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::watch::Sender;
use zip::ZipArchive;

#[cfg(feature = "dhat-heap")]
#[global_allocator]
static ALLOC: dhat::Alloc = dhat::Alloc;

#[cfg(feature = "profiling")]
use std::sync::Arc;
use crate::minecraft::builtin_files::AtlasType;

pub fn process_zip(
    input_bytes: Vec<u8>,
    options: &Options,
    progress: Sender<Progress>,
    logger: &UnboundedSender<LogMessage>,
    cache_file: &Option<String>,
) -> Result<Vec<u8>, Box<dyn Error + Send + Sync>> {
    #[cfg(feature = "dhat-heap")]
    let _profiler = dhat::Profiler::new_heap();
    let _ = progress.send(Progress::Idle);
    #[cfg(feature = "profiling")]
    profiler::PROFILER.store(Arc::new(profiler::Profiler::new()));

    let mut entries = read_zip_entries(input_bytes, &progress)?;
    version::set_target_version(options.target_version.map_or(0, |version| version as u8));
    resource_pack::files::set_strip_unknown_fields(!options.keep_unknown_fields);
    if let Some(target_version) = options.target_version {
        overlay_remover::resolve_overlays(&mut entries, target_version);
    }

    let id_usage_counter = IdUsageCounter::default();
    mapping::set_id_usage_counter(id_usage_counter);

    let process_runner = ProcessRunner::new(options.num_threads)?;

    let effective_rename_files = if options.raw_json && options.rename_files {
        let _ = logger.send(LogMessage {
            level: Warning,
            message: "Raw JSON mode (--raw-json) skips typed JSON parsing; automatically disabling rename_files.".to_string(),
        });
        false
    } else {
        options.rename_files
    };

    let parse_shaders = options.shader_compression != options::ShaderCompression::None;
    let mut pack = file_parser::parse_resource_pack_files(
        logger,
        entries,
        progress.clone(),
        &process_runner,
        parse_shaders,
        options.raw_json,
    );

    if let Some(target_version) = options.target_version {
        if let Some(mcmeta) = &mut pack.pack_mcmeta {
            mcmeta.overlays = None;
        }
        if target_version < version::MinecraftVersion::V1_21_4 {
            pack.assets.retain(|asset| !matches!(asset, Asset::Item(_)));
        }
        if target_version < version::MinecraftVersion::V1_21_11 {
            pack.assets.retain(|asset| {
                !matches!(
                    asset,
                    Asset::Atlas(atlas)
                        if atlas.atlas_type == AtlasType::Items
                )
            });
        }
    }

    let (textures, sounds, models, atlases) = if options.raw_json {
        (Vec::new(), Vec::new(), Vec::new(), Vec::new())
    } else {
        extract_usage_data(&pack)
    };
    let ((), output) = process_runner.install(|| {
        rayon::join(
            || {
                if !options.raw_json {
                    usage_checker::check_usage(logger, textures, models, sounds, atlases);
                }
            },
            || -> Result<Vec<u8>, Box<dyn Error + Send + Sync>> {
                create_mappings(effective_rename_files, logger, &process_runner, &mut pack);

                let mut output = Cursor::new(Vec::new());
                let writer = OptimizedZipWriter::new(&mut output);

                if options.block_unzipping {
                    // Add this file first to make tools crash before they can read the data
                    writer.add_file("\0", &[], options, &None)?;
                    // `\0` (null) is universally disallowed inside filenames, but Minecraft doesn't care
                }

                let cache = load_cache(logger, cache_file);
                build_pack(
                    options,
                    logger,
                    &process_runner,
                    pack,
                    &writer,
                    &cache,
                    &progress,
                );

                let _ = progress.send(Progress::Finishing);
                writer.finish()?;

                if let (Some(cache), Some(cache_path)) = (cache, cache_file.as_deref()) {
                    let _ = cache.save_to_file(cache_path);
                }

                Ok(output.into_inner())
            },
        )
    });
    let output = output?;

    let _ = progress.send(Progress::Done);
    #[cfg(feature = "profiling")]
    profiler::PROFILER.load().print();
    Ok(output)
}

fn extract_usage_data(
    pack: &ResourcePack,
) -> (
    Vec<Identifier>,
    Vec<Identifier>,
    Vec<Identifier>,
    Vec<Atlas>,
) {
    let mut textures: Vec<Identifier> = Vec::new();
    let mut sounds: Vec<Identifier> = Vec::new();
    let mut models: Vec<Identifier> = Vec::new();
    let mut atlases: Vec<Atlas> = Vec::new();
    for asset in &pack.assets {
        match asset {
            Asset::AssetTexture(x) => textures.push(x.identifier.clone()),
            Asset::Sound(x) => sounds.push(x.identifier.clone()),
            Asset::Model(x) => models.push(x.identifier.clone()),
            Asset::Atlas(x) => atlases.push(x.clone()),
            _ => {}
        }
    }
    (textures, sounds, models, atlases)
}

fn build_pack(
    options: &Options,
    logger: &UnboundedSender<LogMessage>,
    process_runner: &ProcessRunner,
    pack: ResourcePack,
    writer: &OptimizedZipWriter<&mut Cursor<Vec<u8>>>,
    cache: &Option<Cache>,
    progress: &Sender<Progress>,
) {
    macro_rules! json_file {
        ($x:expr) => {{
            let name = resolve_asset_path($x.path());
            send_progress!(name);
            (name, Cow::Owned($x.to_string().into_bytes()))
        }};
    }
    process_runner.install(|| {
        let total_files = pack.assets.len();

        let build_counter = AtomicU32::new(0);

        macro_rules! send_progress {
            ($name:expr) => {
                let _ = progress.send(Progress::Optimizing {
                    current: $name.to_string(),
                    index: build_counter.fetch_add(1, Ordering::Relaxed) + 1,
                    total: total_files as u32,
                });
            };
        }

        let (shaders, assets): (Vec<Asset>, Vec<Asset>) =
            pack.assets.into_iter().partition(|asset| matches!(asset, Asset::Shader(_)));
        let shaders: Vec<Shader> = shaders
            .into_iter()
            .filter_map(|asset| match asset {
                Asset::Shader(mut shader) => {
                    shader.path = resolve_asset_path(shader.path);
                    Some(shader)
                },
                _ => None,
            })
            .collect();
        let json_names = shader_json_names(&assets);
        rayon::join(
            || {
                for (name, bytes) in shader::optimize_shaders(shaders, json_names, pack.pack_mcmeta.as_ref(), options, logger) {
                    send_progress!(name);
                    if let Err(e) = writer.add_file(&name, &bytes, options, cache) {
                        let _ = logger.send(LogMessage {
                            level: LogLevel::Error,
                            message: format!("Failed to add item {name} to archive: {e}"),
                        });
                    }
                }
            },
            || {
                assets.into_par_iter().for_each(|asset: Asset| {
                    let (name, bytes): (String, Cow<'_, [u8]>) = match asset {
                        Asset::AssetTexture(x) => {
                            let name = resolve_asset_path(x.path());
                            send_progress!(name);
                            let bytes = x.texture.optimize(options, logger, cache, &name);
                            (name, Cow::Owned(bytes))
                        }
                        Asset::UnknownTexture(x) => {
                            let name = resolve_asset_path(x.path);
                            send_progress!(name);
                            let bytes = x.texture.optimize(options, logger, cache, &name);
                            (name, Cow::Owned(bytes))
                        }
                        Asset::Sound(x) => {
                            let name = resolve_asset_path(x.path());
                            send_progress!(name);
                            (name, Cow::Owned(x.optimize(options, logger, cache)))
                        }
                        Asset::Shader(x) => {
                            // Shaders were moved out of `assets` above.
                            let name = resolve_asset_path(x.path);
                            send_progress!(name);
                            (name, Cow::Owned(x.content.into_bytes()))
                        }
                        Asset::Model(x) => {
                            json_file!(x)
                        }
                        Asset::Json(mut x) => {
                            let name = resolve_generic_asset_path(x.path);
                            send_progress!(name);

                            // Using vanilla_mcdoc's implementation of clean_json_numbers, it is more tested and does not require a dependency.
                            vanilla_mcdoc_rs::numbers::clean_json_numbers(&mut x.content);

                            (name, Cow::Owned(x.content.to_string().into_bytes()))
                        }
                        Asset::Blockstate(x) => {
                            json_file!(x)
                        }
                        Asset::Equipment(x) => {
                            json_file!(x)
                        }
                        Asset::Font(x) => {
                            json_file!(x)
                        }
                        Asset::Item(x) => {
                            json_file!(x)
                        }
                        Asset::SoundDefinitions(x) => {
                            json_file!(x)
                        }
                        Asset::Atlas(x) => {
                            json_file!(x)
                        }
                        Asset::Lang(x) => {
                            json_file!(x)
                        }
                        Asset::UnknownFile(x) => {
                            let name = resolve_generic_asset_path(x.path);
                            send_progress!(name);
                            (name, Cow::Owned(x.bytes))
                        }
                    };

                    if let Err(e) = writer.add_file(&name, &bytes, options, cache) {
                        let _ = logger.send(LogMessage {
                            level: LogLevel::Error,
                            message: format!("Failed to add item {name} to archive: {e}"),
                        });
                    }
                });
            },
        );

        if let Some(ref mcmeta) = pack.pack_mcmeta {
            let _ = writer.add_file(mcmeta.path(), mcmeta.to_string().as_bytes(), options, cache);
        }
    });
}

/// Identifier-like strings of JSON under `shaders/` and `post_effect/`: the
/// game looks them up by string, so shader obfuscation must keep them.
fn shader_json_names(assets: &[Asset]) -> std::collections::BTreeSet<String> {
    let mut names = std::collections::BTreeSet::new();
    for asset in assets {
        if let Asset::Json(x) = asset
            && matches!(get_type(&x.path), Some("shaders" | "post_effect"))
        {
            mcglsl::pack::add_json_strings(&x.content, &mut names);
        }
    }
    names
}

fn load_cache(logger: &UnboundedSender<LogMessage>, cache_file: &Option<String>) -> Option<Cache> {
    cache_file.as_ref().map_or_else(
        || None,
        |cache| {
            let _ = logger.send(LogMessage {
                level: Info,
                message: format!("Loading cache from {cache}"),
            });
            let cache = match Cache::load_from_file(cache) {
                Ok(cache) => {
                    let _ = logger.send(LogMessage {
                        level: Info,
                        message: format!("Cache loaded: {} items", cache.items.len()),
                    });
                    cache
                }
                Err(e) => {
                    let _ = logger.send(LogMessage {
                        level: Warning,
                        message: format!("Invalid cache file, creating a new one. Error: {e}"),
                    });
                    Cache {
                        items: DashMap::new(),
                    }
                }
            };
            Some(cache)
        },
    )
}

fn create_mappings(
    rename_files: bool,
    logger: &UnboundedSender<LogMessage>,
    process_runner: &ProcessRunner,
    pack: &mut ResourcePack,
) {
    let mut mapping = Mapping::default();
    if rename_files {
        renamer::rename_files(logger, pack, &mut mapping, process_runner);
    }
    mapping::set_mappings(mapping);
}

fn resolve_asset_path(path: String) -> String {
    if !path.starts_with("assets/") {
        let mappings = mapping::get_mappings();
        if !mappings.overlay_mappings.is_empty()
            && let Some((value, rest)) = path.match_indices('/').rev().find_map(|(index, _)| {
                mappings
                    .overlay_mappings
                    .get(&path[..index])
                    .map(|value| (value, &path[index + 1..]))
            })
        {
            return format!("{value}/{rest}");
        }
    }
    path
}

fn resolve_generic_asset_path(path: String) -> String {
    let path = if let Some(png_path) = path.strip_suffix(".mcmeta")
        && png_path.ends_with(".png")
        && get_type(png_path) == Some("textures")
    {
        let (overlay, identifier) = parse_path(png_path);
        format!("{}.mcmeta", AssetTexture::path_for(&overlay, &identifier))
    } else {
        path
    };
    resolve_asset_path(path)
}

fn read_zip_entries(
    input_bytes: Vec<u8>,
    progress: &Sender<Progress>,
) -> Result<Vec<(String, Vec<u8>)>, Box<dyn Error + Send + Sync>> {
    let reader = Cursor::new(input_bytes);
    let mut archive = ZipArchive::new(reader)?;

    let len = archive.len();
    let mut entries = Vec::with_capacity(len);

    for i in 0..len {
        let _ = progress.send(Progress::ReadingZip {
            current: i as u32,
            total: len as u32,
        });
        let mut file = archive.by_index(i)?;

        if file.is_dir() {
            continue;
        }

        let name = file.name()?.to_string();
        let mut content = Vec::with_capacity(file.size() as usize);
        file.read_to_end(&mut content)?;

        entries.push((name, content));
    }

    Ok(entries)
}

#[derive(Clone, Debug, Serialize)]
pub enum Progress {
    Idle,
    ReadingZip {
        current: u32,
        total: u32,
    },
    Parsing {
        current: String,
    },
    Optimizing {
        current: String,
        index: u32,
        total: u32,
    },
    Finishing,
    Done,
}

fn split_overlay_assets(path: &str) -> Option<(&str, &str)> {
    if path.starts_with("assets/") {
        Some(("", path))
    } else {
        let idx = path.find("/assets/")?;
        Some((&path[..idx], &path[idx + 1..]))
    }
}

fn is_sounds_json(path: &str) -> bool {
    let Some((_, assets_path)) = split_overlay_assets(path) else {
        return false;
    };
    let mut parts = assets_path.split('/');
    let _assets = parts.next();
    let namespace = parts.next();
    let file = parts.next();
    namespace.is_some_and(|ns| !ns.is_empty()) && file == Some("sounds.json") && parts.next().is_none()
}

fn get_type(path: &str) -> Option<&str> {
    let (_, assets_path) = split_overlay_assets(path)?;
    assets_path.split('/').nth(2)
}

fn parse_path(path: &str) -> (String, Identifier) {
    let (overlay, rem) = split_overlay_assets(path).unwrap_or(("", path));

    let mut parts = rem.splitn(4, '/');
    parts.next(); // skip assets
    let namespace = parts.next().unwrap_or("");
    parts.next(); // skip type
    let rest = parts.next().unwrap_or("");

    let (path, _) = rest.rsplit_once('.').unwrap_or((rest, ""));

    (
        overlay.to_string(),
        Identifier::new(namespace.to_string(), path.to_string()),
    )
}

#[derive(Clone, Debug, Serialize)]
pub struct LogMessage {
    pub level: LogLevel,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
pub enum LogLevel {
    Info = 0,
    Warning = 1,
    Error = 2,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_type() {
        assert_eq!(
            get_type("assets/minecraft/textures/block/stone.png"),
            Some("textures")
        );
        assert_eq!(
            get_type("assets/minecraft/models/item/tool.json"),
            Some("models")
        );
        assert_eq!(
            get_type("overlay_1/assets/minecraft/textures/block/dirt.png"),
            Some("textures")
        );
        assert_eq!(get_type(""), None);
        assert_eq!(get_type("assets/"), None);
        assert_eq!(get_type("assets/minecraft"), None);
    }

    #[test]
    fn test_parse_path() {
        let (overlay, id) = parse_path("assets/minecraft/textures/block/stone.png");
        assert_eq!(overlay, "");
        assert_eq!(id, Identifier::new("minecraft", "block/stone"));
        let (overlay, id) = parse_path("overlay_1/assets/minecraft/models/item/stick.json");
        assert_eq!(overlay, "overlay_1");
        assert_eq!(
            id,
            Identifier::new("minecraft".to_string(), "item/stick".to_string())
        );
        let (overlay, id) = parse_path("assets/minecraft/textures/block/my.block.png");
        assert_eq!(overlay, "");
        assert_eq!(
            id,
            Identifier::new("minecraft".to_string(), "block/my.block".to_string())
        );
        let (overlay, id) = parse_path("assets/minecraft/textures/no_extension");
        assert_eq!(overlay, "");
        assert_eq!(
            id,
            Identifier::new("minecraft".to_string(), "no_extension".to_string())
        );
    }
}
