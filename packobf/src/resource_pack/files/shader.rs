use std::collections::{BTreeMap, BTreeSet, HashMap};

use clap::ValueEnum;
use mcglsl::pack::{FileResult, PackOptions, PackShader, Vanilla};
use mcglsl::{McVersion, ObfuscateOptions};
use rayon::prelude::*;

use crate::LogLevel::{Info, Warning};
use crate::LogMessage;
use crate::options::{Options, ShaderCompression};
use crate::overlay_remover::{entry_matches, overlay_priorities};
use crate::resource_pack::files::pack_mcmeta::{OverlayEntry, PackMcmeta};
use crate::version::MinecraftVersion;
use mcglsl::pack::metadata::{FileStatus, embedded_for};

const DIFFERS: &str = "output differs between versions";

#[derive(Clone, Debug)]
pub struct Shader {
    pub path: String,
    pub content: String,
    pub parsed: Option<PackShader>,
}

impl Shader {
    /// Store a shader and, if `parse` is set, parse it with `mcglsl` (the
    /// result does not depend on the Minecraft version).
    pub fn new(path: impl Into<String>, content: impl Into<String>, parse: bool) -> Self {
        let path = path.into();
        let content = content.into();
        let parsed = if parse {
            split_path(&path).map(|(_, id)| PackShader::parse(id, &content))
        } else {
            None
        };
        Self {
            path,
            content,
            parsed,
        }
    }
}

/// `[<overlay>/]assets/<ns>/shaders/<rest>` → (overlay directory, `<ns>:shaders/<rest>`).
/// The overlay directory is empty for base files.
fn split_path(path: &str) -> Option<(&str, String)> {
    let start = if path.starts_with("assets/") {
        0
    } else {
        path.find("/assets/")? + 1
    };
    let rest = &path[start + "assets/".len()..];
    let (namespace, rel) = rest.split_once('/')?;
    (!namespace.is_empty() && rel.starts_with("shaders/")).then(|| {
        (
            path[..start].trim_end_matches('/'),
            format!("{namespace}:{rel}"),
        )
    })
}

/// The versions the pack is processed for, with their pack format.
fn versions(options: &Options) -> Vec<(MinecraftVersion, McVersion)> {
    let all = options.target_version.map_or_else(
        || MinecraftVersion::value_variants().to_vec(),
        |version| vec![version],
    );
    all.into_iter()
        .filter_map(|version| {
            Some((
                version,
                version.to_possible_value()?.get_name().parse().ok()?,
            ))
        })
        .collect()
}

fn pack_options(
    mc: &McVersion,
    keep_importers: bool,
    obfuscate: Option<&ObfuscateOptions>,
) -> PackOptions {
    PackOptions {
        minecraft: Some(mc.clone()),
        has_overlays: keep_importers,
        style: mcglsl::PrintStyle::Minified,
        obfuscate: obfuscate.cloned(),
        cost: None,
    }
}

/// Symbol spellings of the vanilla shaders of every version in `versions`.
fn reserved_spellings(versions: &[(MinecraftVersion, McVersion)]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for export in versions.iter().filter_map(|(_, mc)| embedded_for(mc)?.ok()) {
        for file in export.files.into_values() {
            if let FileStatus::Parsed(summary) = file {
                out.extend(summary.identifiers);
            }
        }
    }
    out
}

/// What one version loads: indices into the pack's shaders, one per
/// resource id, the base file or the copy of the highest-priority active overlay.
fn view(
    files: &[(usize, &str, &str)],
    overlays: &[OverlayEntry],
    version: MinecraftVersion,
) -> Vec<usize> {
    let priorities = overlay_priorities(overlays, version as i32);
    let mut chosen: HashMap<&str, (usize, usize)> = HashMap::new();
    for &(index, dir, id) in files {
        let priority = if dir.is_empty() {
            Some(0)
        } else {
            priorities.get(dir).copied().flatten()
        };
        if let Some(priority) = priority
            && chosen.get(id).is_none_or(|&(p, _)| priority >= p)
        {
            chosen.insert(id, (priority, index));
        }
    }
    let mut out: Vec<usize> = chosen.into_values().map(|(_, index)| index).collect();
    out.sort_unstable();
    out
}

/// New text of a shader, or why it is kept.
type Outcome = Result<String, String>;

/// A version, the outcome of every shader it loads, and the full result.
type VersionResult = (McVersion, Vec<(usize, Outcome)>, mcglsl::pack::PackResult);

/// Process every version's view in parallel.
fn run(
    shaders: &[Shader],
    views: &[(McVersion, Vec<usize>)],
    externals: &mcglsl::Externals,
    keep_importers: bool,
    obfuscate: Option<&ObfuscateOptions>,
) -> Vec<VersionResult> {
    views
        .par_iter()
        .map(|(mc, indices)| {
            let pack: Vec<PackShader> = indices
                .iter()
                .filter_map(|&i| shaders[i].parsed.clone())
                .collect();
            let vanilla = Vanilla::embedded(Some(mc));
            let opts = pack_options(mc, keep_importers, obfuscate);
            let mut result = mcglsl::pack::process_overrides(&pack, &vanilla, externals, &opts);
            let by_id: HashMap<&str, usize> = indices
                .iter()
                .filter_map(|&i| Some((shaders[i].parsed.as_ref()?.id.as_str(), i)))
                .collect();
            let outcomes = std::mem::take(&mut result.files)
                .into_iter()
                .filter_map(|FileResult { id, output, kept }| {
                    let index = *by_id.get(id.as_str())?;
                    let outcome = output.ok_or_else(|| {
                        if kept.is_empty() {
                            "does not parse".to_owned()
                        } else {
                            kept.join("; ")
                        }
                    });
                    Some((index, outcome))
                })
                .collect();
            (mc.clone(), outcomes, result)
        })
        .collect()
}

/// Per shader index: the text every version that loads it agrees on, or the
/// first reason one of them keeps it.
fn agree(results: &[VersionResult]) -> BTreeMap<usize, Outcome> {
    let mut merged: BTreeMap<usize, Outcome> = BTreeMap::new();
    for (mc, outcomes, _) in results {
        for (index, this) in outcomes {
            let this = this.clone().map_err(|why| {
                if results.len() > 1 {
                    format!("{why} (Minecraft {mc})")
                } else {
                    why
                }
            });
            match merged.get(index) {
                None => {
                    merged.insert(*index, this);
                }
                Some(Ok(text)) => match this {
                    Ok(other) if other == *text => {}
                    Ok(_) => {
                        merged.insert(*index, Err(format!("{DIFFERS} (Minecraft {mc})")));
                    }
                    Err(why) => {
                        merged.insert(*index, Err(why));
                    }
                },
                Some(Err(_)) => {}
            }
        }
    }
    merged
}

/// Minify or obfuscate the pack's shaders, base and overlay files alike.
/// Returns `(zip path, bytes)` for every shader, in input order. `json_names`
/// holds identifier-like strings of the pack's shader and post-effect JSON
/// (looked up by string).
pub fn optimize_shaders(
    shaders: Vec<Shader>,
    mut json_names: BTreeSet<String>,
    mcmeta: Option<&PackMcmeta>,
    options: &Options,
    logger: &tokio::sync::mpsc::UnboundedSender<LogMessage>,
) -> Vec<(String, Vec<u8>)> {
    let log = |level, message: String| {
        let _ = logger.send(LogMessage { level, message });
    };
    if options.shader_compression == ShaderCompression::None {
        return shaders
            .into_iter()
            .map(|s| (s.path, s.content.into_bytes()))
            .collect();
    }
    let versions = versions(options);
    let overlays = mcmeta.map_or(&[][..], PackMcmeta::overlay_entries);
    let keep_importers = mcmeta.is_some_and(PackMcmeta::has_resource_filters);
    // Overlays outside the supported range are only checked where they overlap it.
    let (lowest, highest) = (
        versions.first().map_or(0, |(v, _)| *v as i32),
        versions.last().map_or(0, |(v, _)| *v as i32),
    );
    for overlay in overlays {
        if options.target_version.is_none()
            && (entry_matches(overlay, lowest - 1)
            || entry_matches(overlay, highest + 1)
            || entry_matches(overlay, i32::MAX))
        {
            log(
                Info,
                format!(
                    "Shaders: overlay '{}' also applies outside 1.21.1-26.3; its shaders are only checked for supported versions",
                    overlay.directory
                ),
            );
        }
    }

    // Base files and files of declared overlay directories; anything else is never loaded.
    let files: Vec<(usize, &str, &str)> = shaders
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let (dir, _) = split_path(&s.path)?;
            let id = s.parsed.as_ref()?.id.as_str();
            (dir.is_empty() || overlays.iter().any(|o| o.directory == dir)).then_some((i, dir, id))
        })
        .collect();
    let views: Vec<(McVersion, Vec<usize>)> = versions
        .iter()
        .map(|(version, mc)| (mc.clone(), view(&files, overlays, *version)))
        .collect();

    let (mut externals, _) = mcglsl::pack::metadata::embedded_context();
    externals.names.append(&mut json_names);
    if versions.len() > 1 {
        // Each version keeps new names away from its own vanilla spellings.
        // Reserving all of them makes the versions pick the same names.
        externals.reserved = reserved_spellings(&versions);
    }

    let obfuscate = options
        .shader_compression
        .profile()
        .map(ObfuscateOptions::for_profile);
    let results = run(
        &shaders,
        &views,
        &externals,
        keep_importers,
        obfuscate.as_ref(),
    );
    let mut merged = agree(&results);
    // Obfuscation may rename differently per version (each version reserves
    // the names of its own vanilla shaders); fall back to the lossless
    // minified text where the versions agree on that.
    let differs = |entry: &Outcome| entry.as_ref().is_err_and(|why| why.starts_with(DIFFERS));
    if obfuscate.is_some() && merged.values().any(differs) {
        let minified = agree(&run(&shaders, &views, &externals, keep_importers, None));
        for (index, entry) in &mut merged {
            if differs(entry)
                && let Some(Ok(text)) = minified.get(index)
            {
                log(
                    Info,
                    format!(
                        "Shader '{}' is only minified: obfuscated output differs between versions",
                        shaders[*index].path
                    ),
                );
                *entry = Ok(text.clone());
            }
        }
    }

    let mut noted = BTreeSet::new();
    for (_, _, result) in &results {
        for note in &result.notes {
            if noted.insert(note.clone()) {
                log(Info, format!("Shaders: {note}"));
            }
        }
    }
    for shader in &shaders {
        if let Some(Err(e)) = shader.parsed.as_ref().map(|p| &p.shader) {
            let error = e.0.first().map_or_else(String::new, ToString::to_string);
            log(
                Warning,
                format!(
                    "Could not parse shader '{}'. Skipping optimization. Error: {error}",
                    shader.path
                ),
            );
        }
    }
    if obfuscate.is_some() {
        let renamed = results
            .iter()
            .map(|(_, _, r)| r.stats.renamed_identifiers)
            .max()
            .unwrap_or(0);
        log(
            Info,
            format!("Shaders: up to {renamed} identifiers renamed per version"),
        );
    }

    shaders
        .into_iter()
        .enumerate()
        .map(|(index, shader)| {
            let text = match merged.remove(&index) {
                Some(Ok(text)) => text,
                Some(Err(e)) => {
                    if !e.starts_with("does not parse") {
                        log(
                            Warning,
                            format!("Shader '{}' kept unchanged: {e}", shader.path),
                        );
                    }
                    shader.content
                }
                None => {
                    if shader.parsed.as_ref().is_none_or(|p| p.shader.is_ok()) {
                        log(
                            Warning,
                            format!(
                                "Shader '{}' kept unchanged: not loaded by any supported version",
                                shader.path
                            ),
                        );
                    }
                    shader.content
                }
            };
            (shader.path, text.into_bytes())
        })
        .collect()
}
