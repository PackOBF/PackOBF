#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{
    GlobalStateGuard, build_input_zip, drain_logs, make_png, parse_optimized_zip,
    resolve_id_to_path, run_pipeline, test_channels,
};
use dashmap::DashMap;
use packobf::LogLevel;
use packobf::cache::{Cache, ItemType};
use packobf::optimized_zip_writer::OptimizedZipWriter;
use packobf::options::{Compression, Options};
use packobf::overlay_remover::resolve_overlays;
use packobf::resource_pack::files::atlas::Atlas;
use packobf::resource_pack::identifier::Identifier;
use packobf::resource_pack::mapping::{IdCategory, IdUsageCounter, set_id_usage_counter};
use packobf::usage_checker::check_usage;
use packobf::version::MinecraftVersion;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

#[test]
fn test_resolve_overlays_format_variants_priority_and_nested_dirs() {
    let mcmeta = br#"{
        "pack": {"pack_format": 34, "description": "base"},
        "overlays": {
            "entries": [
                {"directory": "ov_exact", "formats": 46},
                {"directory": "ov_list", "formats": [34, 63]},
                {"directory": "ov_nested/obj", "formats": {"min_inclusive": [46, 0], "max_inclusive": [64, 2]}},
                {"directory": "ov_decimal_min", "formats": {"min_inclusive": [46, 1], "max_inclusive": [64, 0]}},
                {"directory": "ov_minmax", "min_format": 75, "max_format": 97}
            ]
        }
    }"#;

    let base_entries = vec![
        ("pack.mcmeta".to_string(), mcmeta.to_vec()),
        (
            "assets/minecraft/models/a.json".to_string(),
            b"base_a".to_vec(),
        ),
        (
            "assets/minecraft/models/b.json".to_string(),
            b"base_b".to_vec(),
        ),
        (
            "ov_exact/assets/minecraft/models/a.json".to_string(),
            b"exact_a".to_vec(),
        ),
        (
            "ov_exact/pack.mcmeta".to_string(),
            b"should_be_ignored".to_vec(),
        ),
        (
            "ov_list/assets/minecraft/models/a.json".to_string(),
            b"list_a".to_vec(),
        ),
        (
            "ov_list/assets/minecraft/models/only_list.json".to_string(),
            b"only_list".to_vec(),
        ),
        (
            "ov_nested/obj/assets/minecraft/models/a.json".to_string(),
            b"nested_a".to_vec(),
        ),
        (
            "ov_decimal_min/assets/minecraft/models/a.json".to_string(),
            b"decimal_min_a".to_vec(),
        ),
        (
            "ov_minmax/assets/minecraft/models/a.json".to_string(),
            b"minmax_a".to_vec(),
        ),
        (
            "ov_minmax/assets/minecraft/models/only_new.json".to_string(),
            b"only_new".to_vec(),
        ),
    ];

    // Target 1.21.4 (format 46): ov_exact, ov_list, ov_nested/obj match; ov_decimal_min ([46,1] > [46,0]) does NOT
    let mut entries_46 = base_entries.clone();
    resolve_overlays(&mut entries_46, MinecraftVersion::V1_21_4);
    let map46: HashMap<String, Vec<u8>> = entries_46.into_iter().collect();
    assert_eq!(map46["pack.mcmeta"], mcmeta);
    assert_eq!(map46["assets/minecraft/models/a.json"], b"nested_a");
    assert_eq!(map46["assets/minecraft/models/b.json"], b"base_b");
    assert_eq!(
        map46["assets/minecraft/models/only_list.json"],
        b"only_list"
    );
    assert!(!map46.contains_key("assets/minecraft/models/only_new.json"));
    assert!(!map46.keys().any(|k| k.starts_with("ov_")));

    // Target 1.21.5 (format 55): ov_decimal_min ([46,1] <= [55,0]) now matches and wins over ov_nested/obj
    let mut entries_55 = base_entries.clone();
    resolve_overlays(&mut entries_55, MinecraftVersion::V1_21_5);
    let map55: HashMap<String, Vec<u8>> = entries_55.into_iter().collect();
    assert_eq!(map55["assets/minecraft/models/a.json"], b"decimal_min_a");

    // Target 1.21.11 (format 75): ov_minmax matches
    let mut entries_75 = base_entries;
    resolve_overlays(&mut entries_75, MinecraftVersion::V1_21_11);
    let map75: HashMap<String, Vec<u8>> = entries_75.into_iter().collect();
    assert_eq!(map75["assets/minecraft/models/a.json"], b"minmax_a");
    assert_eq!(map75["assets/minecraft/models/only_new.json"], b"only_new");
    assert!(!map75.contains_key("assets/minecraft/models/only_list.json"));
}

#[test]
fn test_resolve_overlays_noop_without_overlays() {
    let mut entries = vec![
        (
            "pack.mcmeta".to_string(),
            br#"{"pack":{"pack_format":46,"description":""}}"#.to_vec(),
        ),
        (
            "assets/minecraft/lang/en_us.json".to_string(),
            b"{}".to_vec(),
        ),
    ];
    let original = entries.clone();
    resolve_overlays(&mut entries, MinecraftVersion::V1_21_4);
    assert_eq!(entries, original);
}

#[test]
fn test_optimized_zip_writer_deflate_store_dedup_cache_and_concurrency() {
    // 1. Deflate vs Store, deduplication, and binary header invariants
    let mut buf = Cursor::new(Vec::new());
    let writer = OptimizedZipWriter::new(&mut buf);
    let opts = Options::fast();

    let compressible = b"{\"repeated\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"}";
    let tiny = b"ab";

    writer
        .add_file("a.json", compressible, &opts, &None)
        .unwrap();
    writer
        .add_file("a_dup.json", compressible, &opts, &None)
        .unwrap();
    writer.add_file("tiny.bin", tiny, &opts, &None).unwrap();
    writer.add_file("empty.bin", &[], &opts, &None).unwrap();
    writer.finish().unwrap();

    let zip = parse_optimized_zip(&buf.into_inner());
    assert_eq!(zip.eocd_disk_number, u16::MAX);
    assert_eq!(zip.entries.len(), 4);

    let a = zip.get("a.json").unwrap();
    let a_dup = zip.get("a_dup.json").unwrap();
    assert_eq!(a.compression_method, 8);
    assert_eq!(a.lfh_signature, 0x0403_4b50);
    assert!(a.lfh_metadata_zeroed);
    assert_eq!(a.data, compressible);
    assert_eq!(a.header_offset, a_dup.header_offset);
    assert_eq!(a.compressed_size, a_dup.compressed_size);

    let t = zip.get("tiny.bin").unwrap();
    assert_eq!(t.compression_method, 0);
    assert_eq!(t.data, tiny);

    let e = zip.get("empty.bin").unwrap();
    assert_eq!(e.compression_method, 0);
    assert!(e.data.is_empty());

    // 2. Cache population, compression upgrade, and reuse
    let cache = Some(Cache {
        items: DashMap::new(),
    });
    let payload = b"repeatable text repeatable text repeatable text repeatable text";
    let mut cbuf1 = Cursor::new(Vec::new());
    let cw1 = OptimizedZipWriter::new(&mut cbuf1);
    cw1.add_file("f.txt", payload, &Options::fast(), &cache)
        .unwrap();
    cw1.finish().unwrap();

    let mut cbuf2 = Cursor::new(Vec::new());
    let cw2 = OptimizedZipWriter::new(&mut cbuf2);
    cw2.add_file("f.txt", payload, &Options::normal(), &cache)
        .unwrap();
    cw2.finish().unwrap();

    let mut sha = Sha256::new();
    sha.update(payload);
    let hash: [u8; 32] = sha.finalize().into();
    assert_eq!(
        cache
            .as_ref()
            .unwrap()
            .with_item(&hash, ItemType::Generic, |it| it.compression),
        Some(Compression::Normal as u8)
    );

    let mut cbuf3 = Cursor::new(Vec::new());
    let cw3 = OptimizedZipWriter::new(&mut cbuf3);
    cw3.add_file("f.txt", payload, &Options::fast(), &cache)
        .unwrap();
    cw3.finish().unwrap();
    assert_eq!(
        parse_optimized_zip(&cbuf3.into_inner())
            .get("f.txt")
            .unwrap()
            .data,
        payload
    );

    let mut cbuf4 = Cursor::new(Vec::new());
    let cw4 = OptimizedZipWriter::new(&mut cbuf4);
    cw4.add_file("f.txt", payload, &Options::best(), &cache)
        .unwrap();
    cw4.finish().unwrap();
    assert_eq!(
        cache
            .as_ref()
            .unwrap()
            .with_item(&hash, ItemType::Generic, |it| it.compression),
        Some(Compression::Best as u8)
    );
    assert_eq!(
        parse_optimized_zip(&cbuf4.into_inner())
            .get("f.txt")
            .unwrap()
            .data,
        payload
    );

    let mut cbuf5 = Cursor::new(Vec::new());
    let cw5 = OptimizedZipWriter::new(&mut cbuf5);
    cw5.add_file("f.txt", payload, &Options::ultra(), &cache)
        .unwrap();
    cw5.finish().unwrap();
    assert_eq!(
        cache
            .as_ref()
            .unwrap()
            .with_item(&hash, ItemType::Generic, |it| it.compression),
        Some(Compression::Ultra as u8)
    );
    assert_eq!(
        parse_optimized_zip(&cbuf5.into_inner())
            .get("f.txt")
            .unwrap()
            .data,
        payload
    );

    let mut cbuf6 = Cursor::new(Vec::new());
    let cw6 = OptimizedZipWriter::new(&mut cbuf6);
    cw6.add_file("f.txt", payload, &Options::normal(), &cache)
        .unwrap();
    cw6.finish().unwrap();
    assert_eq!(
        parse_optimized_zip(&cbuf6.into_inner())
            .get("f.txt")
            .unwrap()
            .data,
        payload
    );

    // 3. Concurrent add_file with deduplicated payloads
    let mut pbuf = Cursor::new(Vec::new());
    let pwriter = OptimizedZipWriter::new(&mut pbuf);
    let items: Vec<(String, Vec<u8>)> = (0..32)
        .map(|i| {
            (
                format!("file_{i}.txt"),
                format!("payload_group_{}_padding_padding_padding", i % 8).into_bytes(),
            )
        })
        .collect();
    items.par_iter().for_each(|(name, data)| {
        pwriter.add_file(name, data, &opts, &None).unwrap();
    });
    pwriter.finish().unwrap();

    let parsed = parse_optimized_zip(&pbuf.into_inner());
    assert_eq!(parsed.entries.len(), 32);
    for (name, data) in &items {
        assert_eq!(&parsed.get(name).unwrap().data, data);
    }
    let unique_offsets: HashSet<u32> = parsed.entries.iter().map(|e| e.header_offset).collect();
    assert_eq!(unique_offsets.len(), 8);
}

#[test]
fn test_usage_checker_unused_broken_builtins_and_atlas_aliases() {
    let _guard = GlobalStateGuard::new();
    let (_, _, log_tx, mut log_rx) = test_channels();

    let counter = IdUsageCounter::default();
    counter.increment_counter(
        Identifier::new("custom", "item/used_model"),
        IdCategory::Model,
    );
    counter.increment_counter(
        Identifier::new("custom", "item/missing_model"),
        IdCategory::Model,
    );
    counter.increment_counter(
        Identifier::new("custom", "item/used_tex"),
        IdCategory::Texture,
    );
    counter.increment_counter(
        Identifier::new("custom", "item/missing_tex"),
        IdCategory::Texture,
    );
    counter.increment_counter(Identifier::new("minecraft", "#all"), IdCategory::Texture);
    counter.increment_counter(
        Identifier::new("custom", "sfx/used_sound"),
        IdCategory::Sound,
    );
    counter.increment_counter(
        Identifier::new("custom", "sfx/missing_sound"),
        IdCategory::Sound,
    );
    set_id_usage_counter(counter);

    let textures = vec![
        Identifier::new("custom", "item/used_tex"),
        Identifier::new("custom", "item/unused_tex"),
        Identifier::new("minecraft", "block/stone"),
    ];
    let models = vec![
        Identifier::new("custom", "item/used_model"),
        Identifier::new("custom", "item/unused_model"),
        Identifier::new("minecraft", "block/stone"),
    ];
    let sounds = vec![
        Identifier::new("custom", "sfx/used_sound"),
        Identifier::new("custom", "sfx/unused_sound"),
        Identifier::new("minecraft", "dig/stone1"),
    ];

    check_usage(&log_tx, textures, models, sounds, vec![]);
    let messages: Vec<String> = drain_logs(&mut log_rx)
        .into_iter()
        .map(|l| l.message)
        .collect();

    assert!(
        messages
            .iter()
            .any(|m| m == "Unused Model: custom:item/unused_model")
    );
    assert!(
        messages
            .iter()
            .any(|m| m == "Unused Texture: custom:item/unused_tex")
    );
    assert!(
        messages
            .iter()
            .any(|m| m == "Unused Sound: custom:sfx/unused_sound")
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Broken Model Reference: 'custom:item/missing_model'"))
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Broken Texture Reference: 'custom:item/missing_tex'"))
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Broken Sound Reference: 'custom:sfx/missing_sound'"))
    );
    assert!(!messages.iter().any(|m| m.contains("#all")));
    assert!(!messages.iter().any(|m| m.contains("block/stone")));
    assert!(!messages.iter().any(|m| m.contains("dig/stone1")));
    assert_eq!(messages.len(), 6);

    // Atlas sprite aliases, directory prefixes, unstitch regions, and paletted permutations
    // resolve cleanly without false unused/broken warnings
    let atlas: Atlas = serde_json::from_str(
        r#"{
            "sources": [
                {"type": "directory", "source": "custom_blocks", "prefix": "cblk/"},
                {"type": "single", "resource": "custom:raw/logo", "sprite": "custom:ui/logo"},
                {"type": "unstitch", "resource": "custom:raw/sheet", "regions": [
                    {"sprite": "custom:icon/star", "x": 0, "y": 0, "width": 8, "height": 8}
                ]},
                {
                    "type": "paletted_permutations",
                    "textures": ["custom:trim/crest"],
                    "palette_key": "custom:palettes/key",
                    "separator": "__",
                    "permutations": {
                        "gold": "custom:palettes/gold"
                    }
                }
            ]
        }"#,
    )
    .unwrap();

    let counter2 = IdUsageCounter::default();
    counter2.increment_counter(Identifier::new("custom", "cblk/tile"), IdCategory::Texture);
    counter2.increment_counter(Identifier::new("custom", "ui/logo"), IdCategory::Texture);
    counter2.increment_counter(Identifier::new("custom", "icon/star"), IdCategory::Texture);
    counter2.increment_counter(
        Identifier::new("custom", "trim/crest__gold"),
        IdCategory::Texture,
    );
    set_id_usage_counter(counter2);

    check_usage(
        &log_tx,
        vec![
            Identifier::new("custom", "custom_blocks/tile"),
            Identifier::new("custom", "raw/logo"),
            Identifier::new("custom", "raw/sheet"),
            Identifier::new("custom", "trim/crest"),
            Identifier::new("custom", "palettes/key"),
            Identifier::new("custom", "palettes/gold"),
        ],
        vec![],
        vec![],
        vec![atlas],
    );
    assert!(drain_logs(&mut log_rx).is_empty());
}

#[test]
fn test_renamer_usage_frequency_ordering_dual_atlas_warning_and_missing_atlases() {
    let _guard = GlobalStateGuard::new();

    let png = make_png(4, 4, 77);
    let input_zip = build_input_zip(
        &[
            ("pack.mcmeta", br#"{"pack":{"pack_format":46,"description":""}}"#),
            // Reference `custom:block/hot` 3 times and `custom:block/rare` 1 time
            (
                "assets/minecraft/blockstates/b1.json",
                br#"{"variants":{"a":{"model":"custom:block/hot"},"b":{"model":"custom:block/hot"},"c":{"model":"custom:block/hot"},"d":{"model":"custom:block/rare"}}}"#,
            ),
            (
                "assets/custom/models/block/hot.json",
                br#"{"parent":"minecraft:block/cube_all","textures":{"all":"custom:spr/both"}}"#,
            ),
            (
                "assets/custom/models/block/rare.json",
                br#"{"parent":"minecraft:block/cube_all","textures":{"all":"custom:spr/both"}}"#,
            ),
            ("assets/custom/textures/shared/both.png", &png),
            // Put the same texture in both blocks and items atlases to trigger the dual-atlas warning
            (
                "assets/minecraft/atlases/blocks.json",
                br#"{"sources":[{"type":"single","resource":"custom:shared/both","sprite":"custom:spr/both"}]}"#,
            ),
            (
                "assets/minecraft/atlases/items.json",
                br#"{"sources":[{"type":"single","resource":"custom:shared/both","sprite":"custom:spr/both_item"}]}"#,
            ),
        ],
        &[],
    );

    let mut opts = Options::fast();
    opts.rename_files = true;
    let (out, logs, _) = run_pipeline(input_zip, &opts, &None);

    // Higher-usage model (`hot`) gets the first short name `_:a`, `rare` gets `_:b`
    let bs = out.json("assets/minecraft/blockstates/b1.json");
    assert_eq!(bs["variants"]["a"]["model"], "_:a");
    assert_eq!(bs["variants"]["d"]["model"], "_:b");
    assert!(
        out.get(&resolve_id_to_path("_:a", "models", "json"))
            .is_some()
    );
    assert!(
        out.get(&resolve_id_to_path("_:b", "models", "json"))
            .is_some()
    );

    // Dual-atlas texture logged Warning and fell back to blocks atlas (`_:_/...`)
    assert!(logs.iter().any(|l| {
        matches!(l.level, LogLevel::Warning) && l.message.contains("both in blocks and items atlas")
    }));
    let hot_model = out.json(&resolve_id_to_path("_:a", "models", "json"));
    assert!(
        hot_model["textures"]["all"]
            .as_str()
            .unwrap()
            .starts_with("_:_/")
    );

    // Pack with no files in blocks or items atlases does not generate atlas files
    let minimal_zip = build_input_zip(
        &[(
            "pack.mcmeta",
            br#"{"pack":{"pack_format":46,"description":""}}"#,
        )],
        &[],
    );
    let (min_out, _, _) = run_pipeline(minimal_zip, &opts, &None);
    assert!(
        min_out
            .get("assets/minecraft/atlases/blocks.json")
            .is_none()
    );
    assert!(min_out.get("assets/minecraft/atlases/items.json").is_none());

    // Pack with only block textures generates blocks.json (without items directory) and omits items.json
    let blocks_only_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"pack_format":46,"description":""}}"#,
            ),
            ("assets/custom/textures/block/ore.png", &png),
        ],
        &[],
    );
    let (blocks_only_out, _, _) = run_pipeline(blocks_only_zip, &opts, &None);
    let blocks_only_atlas = blocks_only_out.json("assets/minecraft/atlases/blocks.json");
    assert_eq!(blocks_only_atlas["sources"].as_array().unwrap().len(), 1);
    assert!(
        blocks_only_out
            .get("assets/minecraft/atlases/items.json")
            .is_none()
    );

    // Pack with empty/unused directory-only atlases and no matching textures omits both atlas files
    let empty_atlases_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"pack_format":46,"description":""}}"#,
            ),
            (
                "assets/minecraft/atlases/blocks.json",
                br#"{"sources":[{"type":"directory","source":"empty_blocks","prefix":"eb/"}]}"#,
            ),
            (
                "assets/minecraft/atlases/items.json",
                br#"{"sources":[{"type":"directory","source":"empty_items","prefix":"ei/"}]}"#,
            ),
        ],
        &[],
    );
    let (empty_atlases_out, _, _) = run_pipeline(empty_atlases_zip, &opts, &None);
    assert!(
        empty_atlases_out
            .get("assets/minecraft/atlases/blocks.json")
            .is_none()
    );
    assert!(
        empty_atlases_out
            .get("assets/minecraft/atlases/items.json")
            .is_none()
    );
}

#[test]
fn test_file_parser_unknown_atlas_type_and_bad_utf8_preserved_with_errors() {
    let _guard = GlobalStateGuard::new();

    let unknown_atlas_bytes = br#"{"sources":[]}"#;
    let bad_utf8_shader = &[0xFF, 0xFE, 0xFD][..];
    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"pack_format":46,"description":""}}"#,
            ),
            (
                "assets/minecraft/atlases/not_a_real_atlas.json",
                unknown_atlas_bytes,
            ),
            ("assets/custom/shaders/core/bad.fsh", bad_utf8_shader),
        ],
        &[],
    );

    let (out, logs, _) = run_pipeline(input_zip, &Options::fast(), &None);
    assert_eq!(
        out.get("assets/minecraft/atlases/not_a_real_atlas.json")
            .unwrap()
            .data,
        unknown_atlas_bytes
    );
    assert_eq!(
        out.get("assets/custom/shaders/core/bad.fsh").unwrap().data,
        bad_utf8_shader
    );
    assert!(logs.iter().any(|l| {
        matches!(l.level, LogLevel::Error) && l.message.contains("Unknown atlas type")
    }));
    assert!(
        logs.iter()
            .any(|l| { matches!(l.level, LogLevel::Error) && l.message.contains("Invalid UTF-8") })
    );
}

#[test]
fn test_file_parser_does_not_misclassify_non_root_sounds_json() {
    let _guard = GlobalStateGuard::new();

    // `{}` is valid generic JSON and also valid as an empty SoundDefinitions map,
    // so if misclassified as SoundDefinitions it gets relocated to `assets/custom/sounds.json`.
    let custom_data = br#"{}"#;
    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{"pack":{"pack_format":46,"description":""}}"#,
            ),
            ("assets/custom/data/sounds.json", custom_data),
        ],
        &[],
    );

    let (out, _logs, _) = run_pipeline(input_zip, &Options::fast(), &None);
    assert!(
        out.get("assets/custom/data/sounds.json").is_some(),
        "non-root sounds.json should remain at its original path"
    );
    assert!(
        out.get("assets/custom/sounds.json").is_none(),
        "non-root sounds.json must not be moved to assets/custom/sounds.json"
    );
}

#[test]
fn test_renamer_preserves_duplicate_overlay_directories_in_pack_mcmeta() {
    let _guard = GlobalStateGuard::new();

    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{
                    "pack": {"pack_format": 46, "description": ""},
                    "overlays": {
                        "entries": [
                            {"directory": "shared_ov", "formats": [34, 42]},
                            {"directory": "shared_ov", "formats": [64, 69]}
                        ]
                    }
                }"#,
            ),
            ("shared_ov/assets/custom/lang/en_us.json", br#"{"k":"v"}"#),
        ],
        &[],
    );

    let mut opts = Options::fast();
    opts.rename_files = true;
    let (out, _, _) = run_pipeline(input_zip, &opts, &None);

    let mcmeta = out.json("pack.mcmeta");
    let entries = mcmeta["overlays"]["entries"].as_array().unwrap();
    let dir0 = entries[0]["directory"].as_str().unwrap();
    let dir1 = entries[1]["directory"].as_str().unwrap();

    // Both overlay entries referenced the same directory, so both must point to the same renamed directory
    assert_eq!(dir0, dir1);
    assert!(
        out.get(&format!("{dir0}/assets/custom/lang/en_us.json"))
            .is_some()
    );
}

#[test]
fn test_renamer_does_not_double_remap_overlay_shaders() {
    let _guard = GlobalStateGuard::new();

    let shader_a = b"#version 150\nvoid main() {}\n";
    let shader_b = b"#version 150\n// second overlay\nvoid main() {}\n";
    let input_zip = build_input_zip(
        &[
            (
                "pack.mcmeta",
                br#"{
                    "pack": {"pack_format": 46, "description": ""},
                    "overlays": {
                        "entries": [
                            {"directory": "b", "formats": [34, 46]},
                            {"directory": "c", "formats": [55, 75]}
                        ]
                    }
                }"#,
            ),
            ("b/assets/custom/shaders/core/s1.fsh", shader_a),
            ("c/assets/custom/shaders/core/s2.fsh", shader_b),
        ],
        &[],
    );

    let mut opts = Options::fast();
    opts.rename_files = true;
    let (out, _, _) = run_pipeline(input_zip, &opts, &None);

    let mcmeta = out.json("pack.mcmeta");
    let entries = mcmeta["overlays"]["entries"].as_array().unwrap();
    let dir0 = entries[0]["directory"].as_str().unwrap();
    let dir1 = entries[1]["directory"].as_str().unwrap();
    assert_ne!(dir0, dir1);

    // Overlay 0 ("b") -> dir0, Overlay 1 ("c") -> dir1
    assert!(
        out.get(&format!("{dir0}/assets/custom/shaders/core/s1.fsh"))
            .is_some(),
        "overlay 0 shader missing under {dir0}"
    );
    assert!(
        out.get(&format!("{dir1}/assets/custom/shaders/core/s2.fsh"))
            .is_some(),
        "overlay 1 shader missing under {dir1} (likely double-remapped into {dir0})"
    );
}
