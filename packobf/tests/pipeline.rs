#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{
    GlobalStateGuard, build_input_zip, make_png, resolve_id_to_path, resolve_sprite_via_atlas,
    run_pipeline, unique_temp_path,
};
use packobf::options::{Compression, Options, ShaderCompression};
use packobf::version::MinecraftVersion;
use packobf::{LogLevel, Progress, process_zip};
use std::collections::BTreeMap;
use tokio::sync::{mpsc, watch};

#[test]
fn test_pipeline_basic_full_pack_without_renaming() {
    let _guard = GlobalStateGuard::new();

    let pack_png = make_png(8, 8, 1);
    let block_png = make_png(16, 16, 2);
    let item_png = make_png(16, 16, 3);
    let font_png = make_png(8, 8, 4);
    let ogg_bytes = common::make_ogg(22050, 2, 0.15, 440.0);

    #[allow(unused_mut)]
    let mut files: Vec<(&str, &[u8])> = vec![
        (
            "pack.mcmeta",
            br#"{ "pack": { "pack_format": 46, "description": "Basic" }, "extra": { "num": 5.0 } }"#,
        ),
        ("pack.png", &pack_png),
        (
            "assets/minecraft/blockstates/custom_block.json",
            br#"{ "variants": { "": { "model": "custom:block/ore" } } }"#,
        ),
        (
            "assets/custom/models/block/ore.json",
            br#"{ "parent": "minecraft:block/cube_all", "textures": { "all": "custom:block/ore" } }"#,
        ),
        ("assets/custom/textures/block/ore.png", &block_png),
        (
            "assets/custom/textures/block/ore.png.mcmeta",
            br#"{ "animation": { "frametime": 4 } }"#,
        ),
        (
            "assets/custom/items/blade.json",
            br#"{ "model": { "type": "minecraft:model", "model": "custom:item/blade" } }"#,
        ),
        (
            "assets/custom/models/item/blade.json",
            br#"{ "parent": "minecraft:item/generated", "textures": { "layer0": "custom:item/blade" } }"#,
        ),
        ("assets/custom/textures/item/blade.png", &item_png),
        (
            "assets/custom/font/hud.json",
            br#"{ "providers": [{ "type": "bitmap", "file": "custom:font/icons.png", "ascent": 7, "chars": ["A"] }] }"#,
        ),
        ("assets/custom/textures/font/icons.png", &font_png),
        (
            "assets/custom/lang/en_us.json",
            br#"{ "item.custom.blade": "Blade" }"#,
        ),
        ("assets/custom/misc/info.json", br#"{ "hello": "world" }"#),
        ("LICENSE.txt", b"MIT License\n"),
    ];
    {
        files.push((
            "assets/custom/sounds.json",
            br#"{ "sfx.slash": { "sounds": ["custom:sfx/slash"] } }"#,
        ));
        files.push(("assets/custom/sounds/sfx/slash.ogg", &ogg_bytes));
    }

    let input_zip = build_input_zip(&files, &["assets/", "assets/custom/"]);
    let (out, logs, final_progress) = run_pipeline(input_zip, &Options::fast(), &None);

    assert!(matches!(final_progress, Progress::Done));
    assert!(
        logs.is_empty(),
        "expected no warnings or errors for clean pack, got: {logs:?}"
    );

    let mcmeta_text = out.text("pack.mcmeta");
    assert!(!mcmeta_text.contains('\n'));
    assert!(mcmeta_text.contains("\"num\":5"));
    assert_eq!(
        out.json("assets/custom/lang/en_us.json")["item.custom.blade"],
        "Blade"
    );
    assert_eq!(out.get("LICENSE.txt").unwrap().data, b"MIT License\n");

    assert_eq!(
        &out.get("pack.png").unwrap().data[..8],
        b"\x89PNG\r\n\x1a\n"
    );
    assert_eq!(
        &out.get("assets/custom/textures/block/ore.png")
            .unwrap()
            .data[..8],
        b"\x89PNG\r\n\x1a\n"
    );

    let sound_data = &out.get("assets/custom/sounds/sfx/slash.ogg").unwrap().data;
    let dec = vorbis_rs::VorbisDecoder::new(std::io::Cursor::new(sound_data)).unwrap();
    assert_eq!(dec.channels().get(), 2);
}

#[test]
fn test_pipeline_rename_files_preserves_cross_asset_referential_integrity() {
    let _guard = GlobalStateGuard::new();

    let ore_png = make_png(8, 8, 10);
    let sword_png = make_png(8, 8, 11);
    let font_png = make_png(8, 8, 12);
    let stone_png = make_png(8, 8, 13);
    let golem_png = make_png(8, 8, 14);
    let gem_png = make_png(8, 8, 15);
    let swing_ogg = common::make_ogg(22050, 1, 0.15, 330.0);
    let crit_ogg = common::make_ogg(22050, 1, 0.15, 660.0);
    let vanilla_ogg = common::make_ogg(22050, 1, 0.15, 220.0);

    #[allow(unused_mut)]
    let mut files: Vec<(&str, &[u8])> = vec![
        (
            "pack.mcmeta",
            br#"{
                "pack": {"pack_format": 46, "description": "Rename test"},
                "overlays": {
                    "entries": [
                        {"directory": "overlay_v1", "formats": [34, 46]},
                        {"directory": "overlay_v2", "formats": [55, 75]}
                    ]
                }
            }"#,
        ),
        (
            "assets/minecraft/atlases/blocks.json",
            br#"{"sources":[{"type":"single","resource":"custom:raw/gem","sprite":"custom:gem_sprite"}]}"#,
        ),
        (
            "assets/minecraft/blockstates/custom_ore.json",
            br#"{"variants":{"":{"model":"custom:block/ore"}}}"#,
        ),
        (
            "assets/custom/models/block/ore.json",
            br#"{"parent":"minecraft:block/cube_all","textures":{"all":"custom:block/ore","particle":"custom:gem_sprite"}}"#,
        ),
        ("assets/custom/textures/block/ore.png", &ore_png),
        (
            "assets/custom/textures/block/ore.png.mcmeta",
            br#"{"animation":{"frametime":2}}"#,
        ),
        ("assets/custom/textures/raw/gem.png", &gem_png),
        (
            "assets/custom/items/ruby_sword.json",
            br#"{"model":{"type":"minecraft:model","model":"custom:item/ruby_sword"}}"#,
        ),
        (
            "assets/custom/models/item/ruby_sword.json",
            br#"{"parent":"minecraft:item/generated","textures":{"layer0":"custom:item/ruby_sword"}}"#,
        ),
        ("assets/custom/textures/item/ruby_sword.png", &sword_png),
        (
            "assets/custom/font/hud.json",
            br#"{"providers":[{"type":"bitmap","file":"custom:font/icons.png","ascent":8,"chars":["X"]}]}"#,
        ),
        ("assets/custom/textures/font/icons.png", &font_png),
        // Vanilla overrides (must keep original paths)
        (
            "assets/minecraft/models/block/stone.json",
            br#"{"parent":"minecraft:block/cube_all","textures":{"all":"minecraft:block/stone"}}"#,
        ),
        ("assets/minecraft/textures/block/stone.png", &stone_png),
        // Non-atlas entity texture (must keep original path)
        ("assets/custom/textures/entity/golem.png", &golem_png),
        // Overlay files (must relocate under renamed overlay folder)
        (
            "overlay_v1/assets/custom/models/block/ore.json",
            br#"{"parent":"minecraft:block/cube_all","textures":{"all":"custom:block/ore"}}"#,
        ),
        (
            "overlay_v1/assets/custom/textures/block/ore.png.mcmeta",
            br#"{"animation":{"frametime":4}}"#,
        ),
    ];
    {
        files.push((
            "assets/custom/sounds.json",
            br#"{
                "sfx.attack": {
                    "sounds": [
                        "custom:sfx/swing",
                        {"name": "custom:sfx/crit", "volume": 0.9},
                        {"type": "event", "name": "custom:sfx.chain"}
                    ]
                }
            }"#,
        ));
        files.push(("assets/custom/sounds/sfx/swing.ogg", &swing_ogg));
        files.push(("assets/custom/sounds/sfx/crit.ogg", &crit_ogg));
        files.push(("assets/minecraft/sounds/dig/stone1.ogg", &vanilla_ogg));
    }

    let input_zip = build_input_zip(&files, &[]);
    let mut opts = Options::fast();
    opts.rename_files = true;

    let (out, _logs, final_progress) = run_pipeline(input_zip.clone(), &opts, &None);
    assert!(matches!(final_progress, Progress::Done));

    let blocks_atlas = out.json("assets/minecraft/atlases/blocks.json");
    let items_atlas = out.json("assets/minecraft/atlases/items.json");

    // 1. Blockstate -> mapped Model -> mapped Block Texture + co-relocated .png.mcmeta + Single alias sprite
    let bs = out.json("assets/minecraft/blockstates/custom_ore.json");
    let mapped_block_model = bs["variants"][""]["model"].as_str().unwrap();
    assert!(mapped_block_model.starts_with("_:"));
    let mapped_block_model_path = resolve_id_to_path(mapped_block_model, "models", "json");
    let block_model_json = out.json(&mapped_block_model_path);

    let mapped_ore_sprite = block_model_json["textures"]["all"].as_str().unwrap();
    assert!(mapped_ore_sprite.starts_with("_:_/"));
    let ore_tex_path = resolve_sprite_via_atlas(&blocks_atlas, mapped_ore_sprite).unwrap();
    assert!(out.get(&ore_tex_path).is_some());
    let ore_mcmeta_path = format!("{ore_tex_path}.mcmeta");
    assert!(out.get(&ore_mcmeta_path).is_some());

    let mapped_gem_sprite = block_model_json["textures"]["particle"].as_str().unwrap();
    let gem_tex_path = resolve_sprite_via_atlas(&blocks_atlas, mapped_gem_sprite).unwrap();
    assert!(out.get(&gem_tex_path).is_some());

    // 2. Item -> mapped Model -> mapped Item Texture via items atlas (and blocks atlas for pre-1.21.11)
    let item_json = out.json("assets/custom/items/ruby_sword.json");
    let mapped_item_model = item_json["model"]["model"].as_str().unwrap();
    assert!(mapped_item_model.starts_with("_:"));
    let item_model_json = out.json(&resolve_id_to_path(mapped_item_model, "models", "json"));
    let mapped_sword_sprite = item_model_json["textures"]["layer0"].as_str().unwrap();
    assert!(mapped_sword_sprite.starts_with("_:-/"));
    let sword_tex_path = resolve_sprite_via_atlas(&items_atlas, mapped_sword_sprite).unwrap();
    assert!(out.get(&sword_tex_path).is_some());
    assert_eq!(
        resolve_sprite_via_atlas(&blocks_atlas, mapped_sword_sprite).as_deref(),
        Some(sword_tex_path.as_str())
    );

    // 3. Font bitmap -> mapped font texture with .png preserved
    let font_json = out.json("assets/custom/font/hud.json");
    let font_file = font_json["providers"][0]["file"].as_str().unwrap();
    assert!(font_file.starts_with("_:") && font_file.ends_with(".png"));
    let font_id = font_file.strip_suffix(".png").unwrap();
    assert!(
        out.get(&resolve_id_to_path(font_id, "textures", "png"))
            .is_some()
    );

    // 4. Sounds: file sounds mapped & present, event reference untouched
    {
        let sounds_json = out.json("assets/custom/sounds.json");
        let list = sounds_json["sfx.attack"]["sounds"].as_array().unwrap();
        let s0 = list[0].as_str().unwrap();
        let s1 = list[1]["name"].as_str().unwrap();
        assert!(s0.starts_with("_:"));
        assert!(s1.starts_with("_:"));
        assert!(out.get(&resolve_id_to_path(s0, "sounds", "ogg")).is_some());
        assert!(out.get(&resolve_id_to_path(s1, "sounds", "ogg")).is_some());
        assert_eq!(list[2]["type"], "event");
        assert_eq!(list[2]["name"], "custom:sfx.chain");
        assert!(out.get("assets/minecraft/sounds/dig/stone1.ogg").is_some());
    }

    // 5. Vanilla & non-atlas files remain at original paths
    assert!(
        out.get("assets/minecraft/models/block/stone.json")
            .is_some()
    );
    assert!(
        out.get("assets/minecraft/textures/block/stone.png")
            .is_some()
    );
    assert!(out.get("assets/custom/textures/entity/golem.png").is_some());

    // 6. Overlays renamed in pack.mcmeta and overlay files relocated under the new overlay dir
    let mcmeta = out.json("pack.mcmeta");
    let ov1_new = mcmeta["overlays"]["entries"][0]["directory"]
        .as_str()
        .unwrap();
    assert_ne!(ov1_new, "overlay_v1");
    assert!(
        out.get(&format!("{ov1_new}/{mapped_block_model_path}"))
            .is_some()
    );
    assert!(out.get(&format!("{ov1_new}/{ore_mcmeta_path}")).is_some());

    // 7. Determinism across repeated runs
    let (out2, _, _) = run_pipeline(input_zip, &opts, &None);
    let map1: BTreeMap<String, Vec<u8>> = out
        .entries
        .into_iter()
        .map(|e| (e.filename, e.data))
        .collect();
    let map2: BTreeMap<String, Vec<u8>> = out2
        .entries
        .into_iter()
        .map(|e| (e.filename, e.data))
        .collect();
    assert_eq!(map1, map2);
}

#[test]
fn test_pipeline_target_version_resolves_overlays_and_strips_incompatible_content() {
    let _guard = GlobalStateGuard::new();

    let tex = make_png(4, 4, 21);
    let files: Vec<(&str, &[u8])> = vec![
        (
            "pack.mcmeta",
            br#"{
                "pack": {"pack_format": 34, "description": "Multi-version"},
                "overlays": {
                    "entries": [
                        {"directory": "ov_old", "formats": [34, 45]},
                        {"directory": "ov_mid", "formats": [46, 64]},
                        {"directory": "ov_new", "min_format": 75}
                    ]
                }
            }"#,
        ),
        (
            "assets/custom/models/item/tool.json",
            br##"{
                "parent": "minecraft:item/generated",
                "textures": {"layer0": "custom:item/tool"},
                "elements": [{
                    "from": [0, 0, 0], "to": [16, 16, 16],
                    "light_emission": 10,
                    "faces": {"up": {"texture": "#layer0"}}
                }],
                "overrides": [{"predicate": {"custom_model_data": 1}, "model": "custom:item/tool"}]
            }"##,
        ),
        ("assets/custom/textures/item/tool.png", &tex),
        (
            "assets/minecraft/blockstates/custom_lamp.json",
            br#"{"variants":{"":{"model":"custom:item/tool","x":90,"z":180}}}"#,
        ),
        (
            "assets/custom/items/tool.json",
            br#"{
                "model": {"type": "minecraft:model", "model": "custom:item/tool"},
                "oversized_in_gui": true,
                "swap_animation_scale": 1.25
            }"#,
        ),
        ("assets/custom/lang/en_us.json", br#"{"k":"base"}"#),
        ("ov_old/assets/custom/lang/en_us.json", br#"{"k":"old"}"#),
        ("ov_mid/assets/custom/lang/en_us.json", br#"{"k":"mid"}"#),
        ("ov_new/assets/custom/lang/en_us.json", br#"{"k":"new"}"#),
    ];

    let input_zip = build_input_zip(&files, &[]);

    // Target 1.21.1 (< 1.21.4): ov_old active, items/ stripped, overrides kept, light_emission & z stripped
    let mut opts_old = Options::fast();
    opts_old.target_version = Some(MinecraftVersion::V1_21_1);
    let (out_old, _, _) = run_pipeline(input_zip.clone(), &opts_old, &None);
    assert!(out_old.json("pack.mcmeta").get("overlays").is_none());
    assert!(
        !out_old
            .entries
            .iter()
            .any(|e| e.filename.starts_with("ov_"))
    );
    assert_eq!(out_old.json("assets/custom/lang/en_us.json")["k"], "old");
    assert!(out_old.get("assets/custom/items/tool.json").is_none());
    let model_old = out_old.json("assets/custom/models/item/tool.json");
    assert!(model_old.get("overrides").is_some());
    assert!(model_old["elements"][0].get("light_emission").is_none());
    assert!(
        out_old.json("assets/minecraft/blockstates/custom_lamp.json")["variants"][""]
            .get("z")
            .is_none()
    );

    // Target 1.21.5 (>= 1.21.4) + rename_files: ov_mid active, items/ kept & renamed, overrides stripped
    let mut opts_mid = Options::fast();
    opts_mid.target_version = Some(MinecraftVersion::V1_21_5);
    opts_mid.rename_files = true;
    let (out_mid, _, _) = run_pipeline(input_zip.clone(), &opts_mid, &None);
    assert!(out_mid.json("pack.mcmeta").get("overlays").is_none());
    assert_eq!(out_mid.json("assets/custom/lang/en_us.json")["k"], "mid");
    let item_mid = out_mid.json("assets/custom/items/tool.json");
    assert!(item_mid.get("oversized_in_gui").is_none());
    assert!(item_mid.get("swap_animation_scale").is_none());
    let mapped_model_id = item_mid["model"]["model"].as_str().unwrap();
    assert!(mapped_model_id.starts_with("_:"));
    let model_mid = out_mid.json(&resolve_id_to_path(mapped_model_id, "models", "json"));
    assert!(model_mid.get("overrides").is_none());
    assert_eq!(model_mid["elements"][0]["light_emission"], 10);

    // Target 1.21.11: ov_new active, blockstate z and item oversized_in_gui / swap_animation_scale kept
    let mut opts_new = Options::fast();
    opts_new.target_version = Some(MinecraftVersion::V1_21_11);
    let (out_new, _, _) = run_pipeline(input_zip, &opts_new, &None);
    assert_eq!(out_new.json("assets/custom/lang/en_us.json")["k"], "new");
    assert_eq!(
        out_new.json("assets/minecraft/blockstates/custom_lamp.json")["variants"][""]["z"],
        180
    );
    let item_new = out_new.json("assets/custom/items/tool.json");
    assert_eq!(item_new["oversized_in_gui"], true);
    assert_eq!(item_new["swap_animation_scale"], 1.25);
}

#[test]
fn test_pipeline_block_unzipping_and_corrupt_png_files() {
    let _guard = GlobalStateGuard::new();

    let png = make_png(8, 8, 30);
    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"pack_format":46,"description":""}}"#,
            ),
            ("pack.png", &png),
        ],
        &[],
    );

    let mut protected_opts = Options::fast();
    protected_opts.block_unzipping = true;
    protected_opts.corrupt_png_files = true;
    let (out_protected, _, _) = run_pipeline(input_zip.clone(), &protected_opts, &None);

    assert_eq!(out_protected.entries[0].filename, "\0");
    assert!(out_protected.entries[0].data.is_empty());
    let corrupt_png = &out_protected.get("pack.png").unwrap().data;
    assert!(corrupt_png.ends_with(b"\x00\x00\x00\x00IEND"));

    let mut clean_opts = Options::fast();
    clean_opts.corrupt_png_files = false;
    let (out_clean, _, _) = run_pipeline(input_zip, &clean_opts, &None);
    assert!(out_clean.get("\0").is_none());
    let clean_png = &out_clean.get("pack.png").unwrap().data;
    assert_eq!(
        &clean_png[clean_png.len() - 8..clean_png.len() - 4],
        b"IEND"
    );
}

#[test]
fn test_pipeline_shader_compression_preserves_shader_json_names() {
    let _guard = GlobalStateGuard::new();

    let shader_src = br#"#version 150
// Strip me in minify/obfuscate
uniform sampler2D CustomSampler;
uniform float CustomUniform;
in vec2 texCoord0;
out vec4 fragColor;

float privateScaleValue(float rawValue) {
    float intermediateScalar = rawValue * CustomUniform;
    return intermediateScalar * 0.5;
}

void main() {
    vec4 texel = texture(CustomSampler, texCoord0);
    fragColor = vec4(texel.rgb * privateScaleValue(texel.a), texel.a);
}
"#;
    let shader_json = br#"{
        "vertex": "custom:core/effect",
        "fragment": "custom:core/effect",
        "samplers": [{"name": "CustomSampler"}],
        "uniforms": [{"name": "CustomUniform", "type": "float", "count": 1, "values": [1.0]}]
    }"#;

    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"pack_format":46,"description":""}}"#,
            ),
            ("assets/custom/shaders/core/effect.fsh", shader_src),
            ("assets/custom/shaders/core/effect.json", shader_json),
        ],
        &[],
    );

    let (out_none, _, _) = run_pipeline(input_zip.clone(), &Options::fast(), &None);
    assert_ne!(
        out_none
            .get("assets/custom/shaders/core/effect.fsh")
            .unwrap()
            .data,
        shader_src // In fast mode, shaders should be minified
    );

    let mut minify_opts = Options::fast();
    minify_opts.shader_compression = ShaderCompression::Minify;
    minify_opts.target_version = Some(MinecraftVersion::V1_21_4);
    let (out_min, _, _) = run_pipeline(input_zip.clone(), &minify_opts, &None);
    let min_text = out_min.text("assets/custom/shaders/core/effect.fsh");
    assert!(!min_text.contains("Strip me"));
    assert!(min_text.contains("privateScaleValue"));

    let mut balanced_opts = Options::fast();
    balanced_opts.shader_compression = ShaderCompression::Balanced;
    balanced_opts.target_version = Some(MinecraftVersion::V1_21_4);
    let (out_bal, _, _) = run_pipeline(input_zip, &balanced_opts, &None);
    let bal_text = out_bal.text("assets/custom/shaders/core/effect.fsh");
    assert!(bal_text.contains("CustomSampler"));
    assert!(bal_text.contains("CustomUniform"));
    assert!(!bal_text.contains("intermediateScalar"));
}

#[test]
fn test_pipeline_deduplication_and_persistent_cache_roundtrip() {
    let _guard = GlobalStateGuard::new();

    let cache_path = unique_temp_path("pipeline_cache");
    let cache_arg = Some(cache_path.to_str().unwrap().to_string());

    let shared_png = make_png(8, 8, 42);
    let shared_txt = b"duplicated text payload duplicated text payload duplicated text payload";
    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"pack_format":46,"description":""}}"#,
            ),
            ("assets/custom/textures/block/a.png", &shared_png),
            ("assets/custom/textures/block/b.png", &shared_png),
            ("notes_1.txt", shared_txt),
            ("notes_2.txt", shared_txt),
        ],
        &[],
    );

    let mut opts = Options::fast();
    opts.compression = Compression::Fast;

    let (out1, _logs1, _) = run_pipeline(input_zip.clone(), &opts, &cache_arg);
    assert!(cache_path.exists());
    assert_eq!(
        out1.get("assets/custom/textures/block/a.png")
            .unwrap()
            .header_offset,
        out1.get("assets/custom/textures/block/b.png")
            .unwrap()
            .header_offset
    );
    assert_eq!(
        out1.get("notes_1.txt").unwrap().header_offset,
        out1.get("notes_2.txt").unwrap().header_offset
    );

    let (out2, logs2, _) = run_pipeline(input_zip.clone(), &opts, &cache_arg);
    assert!(logs2.iter().any(|l| l.message.contains("Cache loaded:")));
    assert!(
        logs2
            .iter()
            .any(|l| l.message.contains("was loaded from cache."))
    );
    assert_eq!(
        out1.get("assets/custom/textures/block/a.png").unwrap().data,
        out2.get("assets/custom/textures/block/a.png").unwrap().data
    );

    std::fs::write(&cache_path, b"CORRUPT_CACHE").unwrap();
    let (out3, logs3, _) = run_pipeline(input_zip, &opts, &cache_arg);
    assert!(logs3.iter().any(|l| {
        matches!(l.level, LogLevel::Warning) && l.message.contains("Invalid cache file")
    }));
    assert_eq!(out3.get("notes_1.txt").unwrap().data, shared_txt);

    let _ = std::fs::remove_file(&cache_path);
}

#[test]
fn test_pipeline_graceful_error_and_diagnostic_handling() {
    let _guard = GlobalStateGuard::new();

    let png = make_png(4, 4, 99);
    let broken_json = b"{broken json";
    let bad_utf8 = &[0xFF, 0xFE, 0xFD][..];
    let bad_png = b"not a real png";
    let bad_ogg = b"not a real ogg";

    let input_zip = build_input_zip(
        &[
            ("pack.mcmeta", br#"{"pack":{"pack_format":46,"description":""}}"#),
            (
                "assets/minecraft/blockstates/broken_ref.json",
                br#"{"variants":{"":{"model":"custom:block/missing_model"}}}"#,
            ),
            (
                "assets/custom/models/block/unused_model.json",
                br#"{"parent":"minecraft:block/cube_all","textures":{"all":"custom:block/missing_tex"}}"#,
            ),
            ("assets/custom/textures/block/unused_tex.png", &png),
            ("assets/custom/models/block/malformed.json", broken_json),
            ("assets/custom/lang/bad.json", bad_utf8),
            ("assets/custom/textures/block/bad.png", bad_png),
            ("assets/custom/sounds/sfx/bad.ogg", bad_ogg),
        ],
        &[],
    );

    let (out, logs, final_progress) = run_pipeline(input_zip, &Options::fast(), &None);
    assert!(matches!(final_progress, Progress::Done));

    assert_eq!(
        out.get("assets/custom/models/block/malformed.json")
            .unwrap()
            .data,
        broken_json
    );
    assert_eq!(
        out.get("assets/custom/lang/bad.json").unwrap().data,
        bad_utf8
    );
    assert_eq!(
        out.get("assets/custom/textures/block/bad.png")
            .unwrap()
            .data,
        bad_png
    );
    assert_eq!(
        out.get("assets/custom/sounds/sfx/bad.ogg").unwrap().data,
        bad_ogg
    );

    assert!(
        logs.iter().any(|l| {
            matches!(l.level, LogLevel::Error) && l.message.contains("Could not parse")
        })
    );
    assert!(
        logs.iter()
            .any(|l| { matches!(l.level, LogLevel::Error) && l.message.contains("Invalid UTF-8") })
    );
    assert!(logs.iter().any(|l| {
        matches!(l.level, LogLevel::Warning)
            && l.message
                .contains("Unused Model: custom:block/unused_model")
    }));
    assert!(logs.iter().any(|l| {
        matches!(l.level, LogLevel::Warning)
            && l.message
                .contains("Unused Texture: custom:block/unused_tex")
    }));
    assert!(logs.iter().any(|l| {
        matches!(l.level, LogLevel::Warning)
            && l.message
                .contains("Broken Model Reference: 'custom:block/missing_model'")
    }));
    assert!(logs.iter().any(|l| {
        matches!(l.level, LogLevel::Warning)
            && l.message
                .contains("Broken Texture Reference: 'custom:block/missing_tex'")
    }));

    let (progress_tx, _progress_rx) = watch::channel(Progress::Idle);
    let (log_tx, _log_rx) = mpsc::unbounded_channel();
    assert!(
        process_zip(
            b"not a zip archive".to_vec(),
            &Options::fast(),
            progress_tx,
            &log_tx,
            &None
        )
        .is_err()
    );
}

#[test]
fn test_pipeline_rename_files_handles_directory_atlas_without_trailing_slash() {
    let _guard = GlobalStateGuard::new();

    let tex = make_png(8, 8, 60);
    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"pack_format":46,"description":""}}"#,
            ),
            (
                "assets/minecraft/atlases/blocks.json",
                br#"{"sources":[{"type":"directory","source":"custom_dir","prefix":"spr/"}]}"#,
            ),
            (
                "assets/minecraft/blockstates/my_block.json",
                br#"{"variants":{"":{"model":"custom:block/my_block"}}}"#,
            ),
            (
                "assets/custom/models/block/my_block.json",
                br#"{"parent":"minecraft:block/cube_all","textures":{"all":"custom:spr/tile"}}"#,
            ),
            ("assets/custom/textures/custom_dir/tile.png", &tex),
        ],
        &[],
    );

    let mut opts = Options::fast();
    opts.rename_files = true;
    let (out, _logs, _) = run_pipeline(input_zip, &opts, &None);

    let bs = out.json("assets/minecraft/blockstates/my_block.json");
    let mapped_model = bs["variants"][""]["model"].as_str().unwrap();
    let model_json = out.json(&resolve_id_to_path(mapped_model, "models", "json"));
    let sprite = model_json["textures"]["all"].as_str().unwrap();
    let blocks_atlas = out.json("assets/minecraft/atlases/blocks.json");
    let resolved_path = resolve_sprite_via_atlas(&blocks_atlas, sprite).unwrap_or_else(|| {
        panic!("sprite '{sprite}' does not resolve through rebuilt blocks atlas")
    });
    assert!(
        out.get(&resolved_path).is_some(),
        "resolved texture '{resolved_path}' missing from output ZIP"
    );
}

#[test]
fn test_pipeline_rename_files_preserves_unstitch_distinct_regions() {
    let _guard = GlobalStateGuard::new();

    let sheet_png = make_png(16, 16, 61);
    let input_zip = build_input_zip(
        &[
            ("pack.mcmeta", br#"{"pack":{"pack_format":46,"description":""}}"#),
            (
                "assets/minecraft/atlases/blocks.json",
                br#"{
                    "sources": [{
                        "type": "unstitch",
                        "resource": "custom:sheets/icons",
                        "divisor_x": 16,
                        "divisor_y": 16,
                        "regions": [
                            {"sprite": "custom:icon/left", "x": 0, "y": 0, "width": 8, "height": 16},
                            {"sprite": "custom:icon/right", "x": 8, "y": 0, "width": 8, "height": 16}
                        ]
                    }]
                }"#,
            ),
            (
                "assets/minecraft/blockstates/dual.json",
                br#"{"variants":{"":{"model":"custom:block/dual"}}}"#,
            ),
            (
                "assets/custom/models/block/dual.json",
                br#"{"parent":"minecraft:block/cube","textures":{"north":"custom:icon/left","south":"custom:icon/right"}}"#,
            ),
            ("assets/custom/textures/sheets/icons.png", &sheet_png),
        ],
        &[],
    );

    let mut opts = Options::fast();
    opts.rename_files = true;
    let (out, _logs, _) = run_pipeline(input_zip, &opts, &None);

    let bs = out.json("assets/minecraft/blockstates/dual.json");
    let mapped_model = bs["variants"][""]["model"].as_str().unwrap();
    let model_json = out.json(&resolve_id_to_path(mapped_model, "models", "json"));

    let north = model_json["textures"]["north"].as_str().unwrap();
    let south = model_json["textures"]["south"].as_str().unwrap();
    assert_ne!(
        north, south,
        "distinct unstitch regions must not collapse onto the same sprite '{north}'"
    );

    // The unstitch source's resource in blocks.json must point to an existing texture in the output ZIP
    let blocks_atlas = out.json("assets/minecraft/atlases/blocks.json");
    let unstitch_res = blocks_atlas["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["type"] == "unstitch")
        .and_then(|s| s["resource"].as_str())
        .expect("unstitch source should remain in blocks atlas");
    let sheet_path = resolve_id_to_path(unstitch_res, "textures", "png");
    assert!(
        out.get(&sheet_path).is_some(),
        "unstitch resource '{unstitch_res}' ({sheet_path}) missing from output ZIP"
    );
}

#[test]
fn test_pipeline_nested_overlay_directory_without_target_version() {
    let _guard = GlobalStateGuard::new();

    let tex = make_png(8, 8, 62);
    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{
                    "pack": {"pack_format": 46, "description": ""},
                    "overlays": {
                        "entries": [
                            {"directory": "overlays/v1", "formats": [46, 75]}
                        ]
                    }
                }"#,
            ),
            (
                "assets/minecraft/blockstates/nested.json",
                br#"{"variants":{"":{"model":"custom:block/nested"}}}"#,
            ),
            (
                "overlays/v1/assets/custom/models/block/nested.json",
                br#"{"parent":"minecraft:block/cube_all","textures":{"all":"custom:block/nested"}}"#,
            ),
            ("overlays/v1/assets/custom/textures/block/nested.png", &tex),
        ],
        &[],
    );

    let mut opts = Options::fast();
    opts.rename_files = true;
    let (out, _logs, _) = run_pipeline(input_zip, &opts, &None);

    let mcmeta = out.json("pack.mcmeta");
    let new_ov_dir = mcmeta["overlays"]["entries"][0]["directory"]
        .as_str()
        .unwrap();
    let bs = out.json("assets/minecraft/blockstates/nested.json");
    let mapped_model = bs["variants"][""]["model"].as_str().unwrap();
    assert!(
        mapped_model.starts_with("_:"),
        "model inside nested overlay should be parsed and renamed, got '{mapped_model}'"
    );
    let expected_model_path = format!(
        "{new_ov_dir}/{}",
        resolve_id_to_path(mapped_model, "models", "json")
    );
    assert!(
        out.get(&expected_model_path).is_some(),
        "nested overlay model should be relocated to '{expected_model_path}'"
    );
}

#[test]
fn test_pipeline_sounds_default_type_and_font_png_suffix_regression() {
    let _guard = GlobalStateGuard::new();

    let font_png = make_png(8, 8, 70);
    let default_ogg = common::make_ogg(22050, 1, 0.15, 440.0);
    let explicit_ogg = common::make_ogg(22050, 1, 0.15, 550.0);
    let namespaced_ogg = common::make_ogg(22050, 1, 0.15, 660.0);

    #[allow(unused_mut)]
    let mut files: Vec<(&str, &[u8])> = vec![
        (
            "pack.mcmeta",
            br#"{"pack":{"pack_format":46,"description":"Regression"}}"#,
        ),
        (
            "assets/custom/font/icons.json",
            br#"{
                "providers": [
                    {"type": "bitmap", "file": "custom:font/glyphs.png", "ascent": 7, "chars": ["A"]}
                ]
            }"#,
        ),
        ("assets/custom/textures/font/glyphs.png", &font_png),
    ];
    {
        files.push((
            "assets/custom/sounds.json",
            br#"{
                "sfx.combo": {
                    "sounds": [
                        {"name": "custom:sfx/default_file", "volume": 0.75},
                        {"type": "file", "name": "custom:sfx/explicit_file"},
                        {"type": "minecraft:file", "name": "custom:sfx/namespaced_file"},
                        {"type": "event", "name": "custom:sfx.event_ref"},
                        {"type": "minecraft:event", "name": "custom:sfx.namespaced_event_ref"}
                    ]
                }
            }"#,
        ));
        files.push(("assets/custom/sounds/sfx/default_file.ogg", &default_ogg));
        files.push(("assets/custom/sounds/sfx/explicit_file.ogg", &explicit_ogg));
        files.push((
            "assets/custom/sounds/sfx/namespaced_file.ogg",
            &namespaced_ogg,
        ));
    }

    let input_zip = build_input_zip(&files, &[]);
    let mut opts = Options::fast();
    opts.rename_files = true;

    let (out, _logs, final_progress) = run_pipeline(input_zip, &opts, &None);
    assert!(matches!(final_progress, Progress::Done));

    let font_json = out.json("assets/custom/font/icons.json");
    let font_file = font_json["providers"][0]["file"].as_str().unwrap();
    assert!(
        font_file.starts_with("_:") && font_file.ends_with(".png"),
        "expected renamed font bitmap with .png suffix, got '{font_file}'"
    );
    let font_tex_id = font_file.strip_suffix(".png").unwrap();
    assert!(
        out.get(&resolve_id_to_path(font_tex_id, "textures", "png"))
            .is_some()
    );

    {
        let sounds_json = out.json("assets/custom/sounds.json");
        let list = sounds_json["sfx.combo"]["sounds"].as_array().unwrap();
        for idx in 0..3 {
            let mapped = list[idx]["name"].as_str().unwrap();
            assert!(
                mapped.starts_with("_:"),
                "sound entry {idx} should be remapped, got '{mapped}'"
            );
            assert!(
                out.get(&resolve_id_to_path(mapped, "sounds", "ogg"))
                    .is_some(),
                "remapped sound '{mapped}' missing from output ZIP"
            );
        }
        assert_eq!(list[3]["type"], "event");
        assert_eq!(list[3]["name"], "custom:sfx.event_ref");
        assert_eq!(list[4]["type"], "minecraft:event");
        assert_eq!(list[4]["name"], "custom:sfx.namespaced_event_ref");
    }
}

#[test]
fn test_pipeline_raw_json_disables_rename_and_preserves_version_fields() {
    let _guard = GlobalStateGuard::new();

    let tex = make_png(8, 8, 71);
    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{ "pack": { "pack_format": 46, "description": "Raw JSON test" } }"#,
            ),
            (
                "assets/custom/models/item/legacy_tool.json",
                br##"{
                    "parent": "minecraft:item/generated",
                    "textures": { "layer0": "custom:item/legacy_tool" },
                    "elements": [{
                        "from": [0.0, 0.0, 0.0],
                        "to": [16.0, 16.0, 16.0],
                        "faces": { "up": { "texture": "#layer0" } }
                    }],
                    "overrides": [
                        { "predicate": { "custom_model_data": 1.0 }, "model": "custom:item/legacy_tool" }
                    ]
                }"##,
            ),
            (
                "assets/custom/items/legacy_tool.json",
                br#"{ "model": { "type": "minecraft:model", "model": "custom:item/legacy_tool" } }"#,
            ),
            ("assets/custom/textures/item/legacy_tool.png", &tex),
        ],
        &[],
    );

    let mut opts = Options::fast();
    opts.raw_json = true;
    opts.rename_files = true;
    opts.target_version = Some(MinecraftVersion::V1_21_4);

    let (out, logs, final_progress) = run_pipeline(input_zip, &opts, &None);
    assert!(matches!(final_progress, Progress::Done));

    assert!(
        logs.iter().any(|l| {
            matches!(l.level, LogLevel::Warning)
                && l.message.contains("rename_files")
                && l.message.contains("raw-json")
        }),
        "expected warning about disabling rename_files in raw JSON mode, got: {logs:?}"
    );

    // No files should be renamed
    assert!(
        !out.entries
            .iter()
            .any(|e| e.filename.starts_with("assets/_/")),
        "raw_json mode must not rename files"
    );
    assert!(
        out.get("assets/custom/models/item/legacy_tool.json")
            .is_some()
    );
    assert!(
        out.get("assets/custom/textures/item/legacy_tool.png")
            .is_some()
    );
    assert!(out.get("assets/custom/items/legacy_tool.json").is_some());

    // Model JSON is still minified and number-cleaned, while version-gated `overrides` is preserved
    let model_text = out.text("assets/custom/models/item/legacy_tool.json");
    assert!(!model_text.contains('\n'));
    assert!(model_text.contains("[16,16,16]"));
    let model_json = out.json("assets/custom/models/item/legacy_tool.json");
    assert!(model_json.get("overrides").is_some());
    assert_eq!(
        model_json["overrides"][0]["predicate"]["custom_model_data"],
        1
    );
}

#[test]
fn test_pipeline_strip_unknown_fields_default_and_keep_unknown_fields_flag() {
    let _guard = GlobalStateGuard::new();

    let tex = make_png(8, 8, 72);
    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{
                    "pack": { "pack_format": 46, "description": "Unknown fields test" },
                    "custom_mod_meta": { "enabled": true, "num": 2.0 }
                }"#,
            ),
            (
                "assets/custom/models/block/bench.json",
                br##"{
                    "credit": "Made with Blockbench",
                    "groups": [0],
                    "textures": { "all": "custom:block/bench" },
                    "elements": [{
                        "name": "cube",
                        "from": [0.0, 0.0, 0.0],
                        "to": [16.0, 16.0, 16.0],
                        "faces": { "up": { "texture": "#all" } }
                    }]
                }"##,
            ),
            (
                "assets/minecraft/atlases/blocks.json",
                br#"{
                    "custom_atlas_meta": true,
                    "sources": [
                        { "type": "single", "resource": "custom:block/bench", "note": "keep_me" },
                        { "type": "mod:custom_source", "value": 42 }
                    ]
                }"#,
            ),
            (
                "assets/custom/models/equipment/legacy_armor.json",
                br#"{
                    "layers": {
                        "humanoid": [{ "texture": "custom:legacy_armor" }]
                    },
                    "custom_eq_note": "bench"
                }"#,
            ),
            ("assets/custom/textures/block/bench.png", &tex),
        ],
        &[],
    );

    // Default (keep_unknown_fields: false): strip unknown fields from models, atlases, and
    // equipment, while always preserving custom fields in pack.mcmeta.
    let (out_stripped, _, final_progress) =
        run_pipeline(input_zip.clone(), &Options::fast(), &None);
    assert!(matches!(final_progress, Progress::Done));

    let mcmeta_stripped = out_stripped.json("pack.mcmeta");
    assert_eq!(mcmeta_stripped["custom_mod_meta"]["enabled"], true);
    assert_eq!(mcmeta_stripped["custom_mod_meta"]["num"], 2);

    let model_stripped = out_stripped.json("assets/custom/models/block/bench.json");
    assert!(model_stripped.get("credit").is_none());
    assert!(model_stripped.get("groups").is_none());
    assert!(model_stripped["elements"][0].get("name").is_none());
    assert_eq!(model_stripped["textures"]["all"], "custom:block/bench");

    let atlas_stripped = out_stripped.json("assets/minecraft/atlases/blocks.json");
    assert!(atlas_stripped.get("custom_atlas_meta").is_none());
    let sources_stripped = atlas_stripped["sources"].as_array().unwrap();
    assert_eq!(sources_stripped.len(), 1);
    assert_eq!(sources_stripped[0]["type"], "single");
    assert!(sources_stripped[0].get("note").is_none());

    // Legacy 1.21.2-1.21.3 equipment path round-trips under models/equipment/
    let eq_stripped = out_stripped.json("assets/custom/models/equipment/legacy_armor.json");
    assert!(
        out_stripped
            .get("assets/custom/equipment/legacy_armor.json")
            .is_none()
    );
    assert_eq!(
        eq_stripped["layers"]["humanoid"][0]["texture"],
        "custom:legacy_armor"
    );
    assert!(eq_stripped.get("custom_eq_note").is_none());

    // With keep_unknown_fields: true, custom fields in models, atlases, and equipment are preserved.
    let mut keep_opts = Options::fast();
    keep_opts.keep_unknown_fields = true;
    let (out_kept, _, final_progress) = run_pipeline(input_zip, &keep_opts, &None);
    assert!(matches!(final_progress, Progress::Done));

    let mcmeta_kept = out_kept.json("pack.mcmeta");
    assert_eq!(mcmeta_kept["custom_mod_meta"]["enabled"], true);

    let model_kept = out_kept.json("assets/custom/models/block/bench.json");
    assert_eq!(model_kept["credit"], "Made with Blockbench");
    assert_eq!(model_kept["groups"], serde_json::json!([0]));
    assert_eq!(model_kept["elements"][0]["name"], "cube");

    let atlas_kept = out_kept.json("assets/minecraft/atlases/blocks.json");
    assert_eq!(atlas_kept["custom_atlas_meta"], true);
    let sources_kept = atlas_kept["sources"].as_array().unwrap();
    assert_eq!(sources_kept.len(), 2);
    assert_eq!(sources_kept[0]["note"], "keep_me");
    assert_eq!(sources_kept[1]["type"], "mod:custom_source");
    assert_eq!(sources_kept[1]["value"], 42);

    let eq_kept = out_kept.json("assets/custom/models/equipment/legacy_armor.json");
    assert_eq!(eq_kept["custom_eq_note"], "bench");
}

#[test]
fn test_pipeline_rename_files_version_aware_item_atlas_compatibility() {
    let _guard = GlobalStateGuard::new();

    let item_png = make_png(8, 8, 81);
    let legacy_pack = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"pack_format":46,"description":"1.21.4"}}"#,
            ),
            (
                "assets/custom/items/wand.json",
                br#"{"model":{"type":"minecraft:model","model":"custom:item/wand"}}"#,
            ),
            (
                "assets/custom/models/item/wand.json",
                br#"{"parent":"minecraft:item/generated","textures":{"layer0":"custom:item/wand"}}"#,
            ),
            ("assets/custom/textures/item/wand.png", &item_png),
        ],
        &[],
    );

    // 1. Targeted pre-1.21.11: item textures resolve through blocks.json and no items.json is emitted
    let mut target_legacy_opts = Options::fast();
    target_legacy_opts.rename_files = true;
    target_legacy_opts.target_version = Some(MinecraftVersion::V1_21_4);
    let (out_target_legacy, _, _) = run_pipeline(legacy_pack.clone(), &target_legacy_opts, &None);
    assert!(
        out_target_legacy
            .get("assets/minecraft/atlases/items.json")
            .is_none()
    );
    let blocks_atlas = out_target_legacy.json("assets/minecraft/atlases/blocks.json");
    let item_json = out_target_legacy.json("assets/custom/items/wand.json");
    let mapped_model = item_json["model"]["model"].as_str().unwrap();
    let model_json = out_target_legacy.json(&resolve_id_to_path(mapped_model, "models", "json"));
    let sprite = model_json["textures"]["layer0"].as_str().unwrap();
    let resolved = resolve_sprite_via_atlas(&blocks_atlas, sprite)
        .expect("pre-1.21.11 item sprite must resolve via blocks.json");
    assert!(out_target_legacy.get(&resolved).is_some());

    // 2. Untargeted pre-1.21.11 pack: item textures resolve through BOTH blocks.json and items.json
    //    (and blocks.json only includes the items directory since there are no block textures)
    let mut untargeted_opts = Options::fast();
    untargeted_opts.rename_files = true;
    let (out_untargeted, _, _) = run_pipeline(legacy_pack, &untargeted_opts, &None);
    let blocks_atlas = out_untargeted.json("assets/minecraft/atlases/blocks.json");
    let items_atlas = out_untargeted.json("assets/minecraft/atlases/items.json");
    assert_eq!(blocks_atlas["sources"].as_array().unwrap().len(), 1);
    let item_json = out_untargeted.json("assets/custom/items/wand.json");
    let mapped_model = item_json["model"]["model"].as_str().unwrap();
    let model_json = out_untargeted.json(&resolve_id_to_path(mapped_model, "models", "json"));
    let sprite = model_json["textures"]["layer0"].as_str().unwrap();
    let via_blocks = resolve_sprite_via_atlas(&blocks_atlas, sprite)
        .expect("untargeted pre-1.21.11 item sprite must resolve via blocks.json");
    let via_items = resolve_sprite_via_atlas(&items_atlas, sprite)
        .expect("untargeted pre-1.21.11 item sprite must also resolve via items.json");
    assert_eq!(via_blocks, via_items);
    assert!(out_untargeted.get(&via_blocks).is_some());

    // 3. Modern-only pack (min_format >= 75) with only item textures: items.json is generated
    //    and blocks.json is omitted because no files are in the blocks atlas
    let modern_pack = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"min_format":75,"max_format":88,"description":"1.21.11+"}}"#,
            ),
            (
                "assets/custom/items/wand.json",
                br#"{"model":{"type":"minecraft:model","model":"custom:item/wand"}}"#,
            ),
            (
                "assets/custom/models/item/wand.json",
                br#"{"parent":"minecraft:item/generated","textures":{"layer0":"custom:item/wand"}}"#,
            ),
            ("assets/custom/textures/item/wand.png", &item_png),
        ],
        &[],
    );
    let (out_modern, _, _) = run_pipeline(modern_pack, &untargeted_opts, &None);
    assert!(
        out_modern
            .get("assets/minecraft/atlases/blocks.json")
            .is_none()
    );
    let modern_items = out_modern.json("assets/minecraft/atlases/items.json");
    let item_json = out_modern.json("assets/custom/items/wand.json");
    let mapped_model = item_json["model"]["model"].as_str().unwrap();
    let model_json = out_modern.json(&resolve_id_to_path(mapped_model, "models", "json"));
    let sprite = model_json["textures"]["layer0"].as_str().unwrap();
    let via_items = resolve_sprite_via_atlas(&modern_items, sprite)
        .expect("1.21.11+ item sprite must resolve via items.json");
    assert!(out_modern.get(&via_items).is_some());

    // 4. Modern-only pack with both block and item textures: items stay only in items.json,
    //    not duplicated in blocks.json
    let block_png = make_png(8, 8, 82);
    let modern_both_pack = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"min_format":75,"max_format":88,"description":"1.21.11+"}}"#,
            ),
            (
                "assets/custom/items/wand.json",
                br#"{"model":{"type":"minecraft:model","model":"custom:item/wand"}}"#,
            ),
            (
                "assets/custom/models/item/wand.json",
                br#"{"parent":"minecraft:item/generated","textures":{"layer0":"custom:item/wand"}}"#,
            ),
            ("assets/custom/textures/item/wand.png", &item_png),
            ("assets/custom/textures/block/ore.png", &block_png),
        ],
        &[],
    );
    let (out_modern_both, _, _) = run_pipeline(modern_both_pack, &untargeted_opts, &None);
    let modern_blocks = out_modern_both.json("assets/minecraft/atlases/blocks.json");
    let modern_items = out_modern_both.json("assets/minecraft/atlases/items.json");
    let item_json = out_modern_both.json("assets/custom/items/wand.json");
    let mapped_model = item_json["model"]["model"].as_str().unwrap();
    let model_json = out_modern_both.json(&resolve_id_to_path(mapped_model, "models", "json"));
    let sprite = model_json["textures"]["layer0"].as_str().unwrap();
    assert!(resolve_sprite_via_atlas(&modern_blocks, sprite).is_none());
    let via_items = resolve_sprite_via_atlas(&modern_items, sprite)
        .expect("1.21.11+ item sprite must resolve via items.json");
    assert!(out_modern_both.get(&via_items).is_some());
}

#[test]
fn test_pipeline_rename_files_updates_paletted_permutations_and_sprites() {
    let _guard = GlobalStateGuard::new();

    let base_png = make_png(8, 8, 82);
    let key_png = make_png(4, 1, 83);
    let gold_png = make_png(4, 1, 84);
    let aqua_png = make_png(4, 1, 85);

    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"pack_format":64,"description":"Paletted permutations"}}"#,
            ),
            (
                "assets/minecraft/atlases/blocks.json",
                br#"{
                    "sources": [{
                        "type": "paletted_permutations",
                        "textures": ["atlasdemo:trim/base_crest"],
                        "palette_key": "atlasdemo:palettes/key",
                        "separator": "__",
                        "permutations": {
                            "gold": "atlasdemo:palettes/gold",
                            "aqua": "atlasdemo:palettes/aqua"
                        }
                    }]
                }"#,
            ),
            (
                "assets/minecraft/blockstates/stone.json",
                br#"{"variants":{"":{"model":"atlasdemo:block/crest"}}}"#,
            ),
            (
                "assets/atlasdemo/models/block/crest.json",
                br#"{
                    "parent": "minecraft:block/cube",
                    "textures": {
                        "down": "atlasdemo:trim/base_crest__gold",
                        "up": "atlasdemo:trim/base_crest__aqua"
                    }
                }"#,
            ),
            ("assets/atlasdemo/textures/trim/base_crest.png", &base_png),
            ("assets/atlasdemo/textures/palettes/key.png", &key_png),
            ("assets/atlasdemo/textures/palettes/gold.png", &gold_png),
            ("assets/atlasdemo/textures/palettes/aqua.png", &aqua_png),
        ],
        &[],
    );

    let mut opts = Options::fast();
    opts.rename_files = true;
    let (out, logs, _) = run_pipeline(input_zip, &opts, &None);

    assert!(
        logs.iter()
            .all(|l| !matches!(l.level, LogLevel::Warning | LogLevel::Error)),
        "expected no warnings or errors for valid paletted_permutations pack, got: {logs:?}"
    );

    assert!(out.get("assets/minecraft/atlases/items.json").is_none());

    let blocks_atlas = out.json("assets/minecraft/atlases/blocks.json");
    let sources = blocks_atlas["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 1);
    let paletted = sources
        .iter()
        .find(|s| s["type"] == "paletted_permutations")
        .expect("paletted_permutations source should remain in blocks atlas");

    let tex_id = paletted["textures"][0].as_str().unwrap();
    let key_id = paletted["palette_key"].as_str().unwrap();
    let gold_id = paletted["permutations"]["gold"].as_str().unwrap();
    let aqua_id = paletted["permutations"]["aqua"].as_str().unwrap();

    for id in [tex_id, key_id, gold_id, aqua_id] {
        assert!(id.starts_with("_:"), "expected relocated id, got '{id}'");
        assert!(
            out.get(&resolve_id_to_path(id, "textures", "png"))
                .is_some(),
            "relocated texture '{id}' missing from output ZIP"
        );
    }

    let bs = out.json("assets/minecraft/blockstates/stone.json");
    let mapped_model = bs["variants"][""]["model"].as_str().unwrap();
    let model_json = out.json(&resolve_id_to_path(mapped_model, "models", "json"));
    assert_eq!(model_json["textures"]["down"], format!("{tex_id}__gold"));
    assert_eq!(model_json["textures"]["up"], format!("{tex_id}__aqua"));
}
