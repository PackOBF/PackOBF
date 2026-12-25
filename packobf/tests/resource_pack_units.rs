#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{GlobalStateGuard, drain_logs, make_png, parse_png_chunks, test_channels};
use dashmap::DashMap;
use packobf::LogLevel;
use packobf::cache::Cache;
use packobf::options::{Options, ShaderCompression};
use packobf::resource_pack::files::asset_texture::AssetTexture;
use packobf::resource_pack::files::atlas::Atlas;
use packobf::resource_pack::files::blockstate::Blockstate;
use packobf::resource_pack::files::font::Font;
use packobf::resource_pack::files::item::Item;
use packobf::resource_pack::files::lang::Lang;
use packobf::resource_pack::files::model::Model;
use packobf::resource_pack::files::pack_mcmeta::PackMcmeta;
use packobf::resource_pack::files::shader::{Shader, optimize_shaders};
use packobf::resource_pack::files::sound::Sound;
use packobf::resource_pack::files::sounds::SoundDefinitions;
use packobf::resource_pack::files::texture::Texture;
use packobf::resource_pack::identifier::Identifier;
use packobf::resource_pack::mapping::{
    IdCategory, IdUsageCounter, Mapping, get_id_usage_counter, set_mappings,
};
use packobf::version::{MinecraftVersion, set_target_version};
use std::collections::BTreeSet;

#[test]
fn test_identifier_parse_display_and_serde() {
    let vanilla = Identifier::parse("block/stone");
    assert_eq!(vanilla, Identifier::new("minecraft", "block/stone"));
    assert_eq!(vanilla.to_string(), "block/stone");

    let explicit_vanilla = Identifier::parse("minecraft:item/stick");
    assert_eq!(explicit_vanilla, Identifier::new("minecraft", "item/stick"));
    assert_eq!(explicit_vanilla.to_string(), "item/stick");

    let custom = Identifier::parse("my_pack:entity/boss");
    assert_eq!(custom, Identifier::new("my_pack", "entity/boss"));
    assert_eq!(custom.to_string(), "my_pack:entity/boss");

    let serialized = serde_json::to_string(&custom).unwrap();
    assert_eq!(serialized, "\"my_pack:entity/boss\"");
    let roundtrip: Identifier = serde_json::from_str(&serialized).unwrap();
    assert_eq!(roundtrip, custom);
}

#[test]
fn test_mcdoc_assets_count_usage_and_apply_mappings() {
    let _guard = GlobalStateGuard::new();

    let model = Model::from_json(
        "",
        Identifier::new("custom", "item/blade_holder"),
        r#"{"parent":"custom:item/blade","textures":{"layer0":"custom:item/blade_tex"}}"#,
    )
    .unwrap();
    let font = Font::from_json(
        "",
        Identifier::new("custom", "hud"),
        r#"{"providers":[{"type":"bitmap","file":"custom:font/glyphs.png","ascent":7,"chars":["A"]}]}"#,
    )
    .unwrap();
    let sounds = SoundDefinitions::from_json(
        "",
        "custom",
        r#"{"sfx.slash":{"sounds":["custom:sfx/slash"]}}"#,
    )
    .unwrap();

    let counter = get_id_usage_counter();
    assert_eq!(
        counter.get_usage_count(&Identifier::new("custom", "item/blade"), IdCategory::Model),
        1
    );
    assert_eq!(
        counter.get_usage_count(
            &Identifier::new("custom", "item/blade_tex"),
            IdCategory::Texture
        ),
        1
    );
    assert_eq!(
        counter.get_usage_count(
            &Identifier::new("custom", "font/glyphs"),
            IdCategory::Texture
        ),
        1
    );
    assert_eq!(
        counter.get_usage_count(&Identifier::new("custom", "sfx/slash"), IdCategory::Sound),
        1
    );
    assert_eq!(
        counter.font_textures.pop().as_deref(),
        Some("custom:font/glyphs")
    );

    let mut mappings = Mapping::default();
    mappings
        .model_mappings
        .insert("custom:item/blade".to_string(), "_:a".to_string());
    mappings
        .texture_mappings
        .refenrence_mappings
        .insert("custom:item/blade_tex".to_string(), "_:./b".to_string());
    mappings.texture_mappings.assets_mapping.insert(
        Identifier::new("custom", "font/glyphs"),
        Identifier::new("_", "c"),
    );
    mappings
        .sound_mappings
        .insert("custom:sfx/slash".to_string(), "_:d".to_string());
    set_mappings(mappings);

    let model_val: serde_json::Value = serde_json::from_str(&model.to_string()).unwrap();
    assert_eq!(model_val["parent"], "_:a");
    assert_eq!(model_val["textures"]["layer0"], "_:./b");

    let font_val: serde_json::Value = serde_json::from_str(&font.to_string()).unwrap();
    assert_eq!(font_val["providers"][0]["file"], "_:c.png");

    let sounds_val: serde_json::Value = serde_json::from_str(&sounds.to_string()).unwrap();
    assert_eq!(sounds_val["sfx.slash"]["sounds"][0], "_:d");
}

#[test]
fn test_mapping_apply_and_usage_counter_ignores_vanilla() {
    let mut mapping = Mapping::default();
    mapping
        .model_mappings
        .insert("ns:m1".to_string(), "_:a".to_string());
    mapping
        .texture_mappings
        .refenrence_mappings
        .insert("ns:t1".to_string(), "_:_/b".to_string());
    mapping
        .sound_mappings
        .insert("ns:s1".to_string(), "_:c".to_string());

    assert_eq!(mapping.apply_mapping("ns:m1", IdCategory::Model), "_:a");
    assert_eq!(
        mapping.apply_mapping("ns:missing", IdCategory::Model),
        "ns:missing"
    );
    assert_eq!(mapping.apply_mapping("ns:t1", IdCategory::Texture), "_:_/b");
    assert_eq!(mapping.apply_mapping("ns:s1", IdCategory::Sound), "_:c");

    let counter = IdUsageCounter::default();
    let custom_model = Identifier::new("custom", "item/sword");
    let vanilla_model = Identifier::new("minecraft", "block/stone");
    let builtin_model = Identifier::new("minecraft", "builtin/generated");
    let custom_tex = Identifier::new("custom", "block/ore");
    let vanilla_tex = Identifier::new("minecraft", "block/stone");
    let custom_sound = Identifier::new("custom", "sfx/hit");
    let vanilla_sound = Identifier::new("minecraft", "dig/stone1");

    counter.increment_counter(custom_model.clone(), IdCategory::Model);
    counter.increment_counter(custom_model.clone(), IdCategory::Model);
    counter.increment_counter(vanilla_model.clone(), IdCategory::Model);
    counter.increment_counter(builtin_model.clone(), IdCategory::Model);
    counter.increment_counter(custom_tex.clone(), IdCategory::Texture);
    counter.increment_counter(vanilla_tex.clone(), IdCategory::Texture);
    counter.increment_counter(custom_sound.clone(), IdCategory::Sound);
    counter.increment_counter(vanilla_sound.clone(), IdCategory::Sound);

    assert_eq!(counter.get_usage_count(&custom_model, IdCategory::Model), 2);
    assert_eq!(
        counter.get_usage_count(&vanilla_model, IdCategory::Model),
        0
    );
    assert_eq!(
        counter.get_usage_count(&builtin_model, IdCategory::Model),
        0
    );
    assert_eq!(counter.get_usage_count(&custom_tex, IdCategory::Texture), 1);
    assert_eq!(
        counter.get_usage_count(&vanilla_tex, IdCategory::Texture),
        0
    );
    assert_eq!(counter.get_usage_count(&custom_sound, IdCategory::Sound), 1);
    assert_eq!(
        counter.get_usage_count(&vanilla_sound, IdCategory::Sound),
        0
    );
}

#[test]
fn test_atlas_path_get_identifier_get_sprites_and_declared_sprites() {
    let atlas: Atlas = serde_json::from_str(
        r#"{
            "sources": [
                {"type": "single", "resource": "custom:raw/logo", "sprite": "custom:ui/logo"},
                {"type": "single", "resource": "custom:raw/direct"},
                {"type": "directory", "source": "dir/", "prefix": "pfx/"},
                {
                    "type": "unstitch",
                    "resource": "custom:sheet",
                    "divisor_x": 16,
                    "divisor_y": 16,
                    "regions": [
                        {"sprite": "custom:icon/one", "x": 0, "y": 0, "width": 8, "height": 8},
                        {"sprite": "custom:icon/blocked", "x": 8, "y": 0, "width": 8, "height": 8}
                    ]
                },
                {
                    "type": "paletted_permutations",
                    "textures": ["custom:trims/helmet"],
                    "palette_key": "minecraft:trims/color_palettes/trim_palette",
                    "separator": "_",
                    "permutations": {
                        "gold": "minecraft:trims/color_palettes/gold",
                        "iron": "minecraft:trims/color_palettes/iron"
                    }
                },
                {"type": "filter", "pattern": {"namespace": "^custom$", "path": "(^pfx/secret|blocked$)"}}
            ]
        }"#,
    )
    .unwrap();
    assert_eq!(atlas.path(), "assets/minecraft/atlases/items.json");
    let mut overlay_atlas: Atlas = serde_json::from_str(r#"{"sources":[]}"#).unwrap();
    overlay_atlas.overlay = "ov1".to_string();
    assert_eq!(
        overlay_atlas.path(),
        "ov1/assets/minecraft/atlases/items.json"
    );

    // get_identifier
    assert_eq!(
        atlas.get_identifier(&Identifier::new("custom", "ui/logo")),
        Some(Identifier::new("custom", "raw/logo"))
    );
    assert_eq!(
        atlas.get_identifier(&Identifier::new("custom", "raw/direct")),
        Some(Identifier::new("custom", "raw/direct"))
    );
    assert_eq!(
        atlas.get_identifier(&Identifier::new("custom", "pfx/tile")),
        Some(Identifier::new("custom", "dir/tile"))
    );
    assert_eq!(
        atlas.get_identifier(&Identifier::new("custom", "pfx/secret_tile")),
        None
    );
    assert_eq!(
        atlas.get_identifier(&Identifier::new("other", "pfx/secret_tile")),
        Some(Identifier::new("other", "dir/secret_tile"))
    );
    assert_eq!(
        atlas.get_identifier(&Identifier::new("custom", "unmatched")),
        None
    );

    // get_sprites
    assert_eq!(
        atlas.get_sprites(&Identifier::new("custom", "raw/logo")),
        vec![Identifier::new("custom", "ui/logo")]
    );
    assert_eq!(
        atlas.get_sprites(&Identifier::new("custom", "dir/wood")),
        vec![Identifier::new("custom", "pfx/wood")]
    );
    assert_eq!(
        atlas.get_sprites(&Identifier::new("custom", "sheet")),
        vec![Identifier::new("custom", "icon/one")]
    );
    let mut perm_sprites = atlas.get_sprites(&Identifier::new("custom", "trims/helmet"));
    perm_sprites.sort_by_key(ToString::to_string);
    assert_eq!(
        perm_sprites,
        vec![
            Identifier::new("custom", "trims/helmet_gold"),
            Identifier::new("custom", "trims/helmet_iron"),
        ]
    );

    // has_declared_sprite
    assert!(atlas.has_declared_sprite(&Identifier::new("custom", "ui/logo")));
    assert!(atlas.has_declared_sprite(&Identifier::new("custom", "icon/one")));
    assert!(!atlas.has_declared_sprite(&Identifier::new("custom", "icon/blocked")));
    assert!(atlas.has_declared_sprite(&Identifier::new("custom", "trims/helmet_gold")));
    assert!(!atlas.has_declared_sprite(&Identifier::new("custom", "pfx/wood")));
}

#[test]
fn test_pack_mcmeta_preserves_extra_fields_overlays_and_filters() {
    let json = r#"{
        "pack": {
            "pack_format": 46,
            "description": "Test Pack"
        },
        "custom_mod_meta": {"enabled": true, "version": 2.0},
        "overlays": {
            "entries": [
                {"directory": "ov_int", "formats": 46},
                {"directory": "ov_list", "formats": [34, 55]},
                {"directory": "ov_obj", "formats": {"min_inclusive": 46, "max_inclusive": [84, 1]}},
                {"directory": "ov_minmax", "min_format": [64, 0], "max_format": 97}
            ]
        }
    }"#;

    let mcmeta = PackMcmeta::from_json(json).unwrap();
    assert_eq!(mcmeta.path(), "pack.mcmeta");
    assert_eq!(mcmeta.overlay_entries().len(), 4);
    assert!(!mcmeta.has_resource_filters());

    let val: serde_json::Value = serde_json::from_str(&mcmeta.to_string()).unwrap();
    assert_eq!(val["pack"]["pack_format"], 46);
    assert_eq!(val["custom_mod_meta"]["enabled"], true);
    assert_eq!(
        serde_json::to_string(&val["custom_mod_meta"]["version"]).unwrap(),
        "2"
    );

    let with_filters = PackMcmeta::from_json(
        r#"{"pack":{"pack_format":46,"description":""},"filter":{"block":[{"namespace":"minecraft","path":"shaders/.*"}]}}"#,
    )
    .unwrap();
    assert!(with_filters.has_resource_filters());

    let empty_filters = PackMcmeta::from_json(
        r#"{"pack":{"pack_format":46,"description":""},"filter":{"block":[]}}"#,
    )
    .unwrap();
    assert!(!empty_filters.has_resource_filters());
}

#[test]
fn test_model_mapping_int_coercion_and_version_gated_fields() {
    let _guard = GlobalStateGuard::new();
    let json = r##"{
        "parent": "minecraft:block/cube",
        "textures": {
            "all": {"sprite": "custom:block/glow", "force_translucent": true}
        },
        "elements": [{
            "from": [0.0, 0.0, 0.0],
            "to": [16.0, 16.0, 16.0],
            "shade": true,
            "shade_direction_override": "up",
            "light_emission": 15,
            "faces": {
                "up": {"texture": "#all", "rotation": "90", "tintindex": 0.0}
            }
        }],
        "overrides": [
            {"predicate": {"custom_model_data": 1}, "model": "custom:item/alt"}
        ]
    }"##;

    let model = Model::from_json("ov1", Identifier::new("custom", "block/glow"), json).unwrap();
    assert_eq!(model.path(), "ov1/assets/custom/models/block/glow.json");

    let mut m = Mapping::default();
    m.model_mappings
        .insert("custom:block/glow".to_string(), "_:a".to_string());
    set_mappings(m);
    assert_eq!(model.path(), "ov1/assets/_/models/a.json");

    set_target_version(MinecraftVersion::V1_21_1 as u8);
    let v1_21_1: serde_json::Value = serde_json::from_str(&model.to_string()).unwrap();
    assert!(v1_21_1.get("overrides").is_some());
    assert!(v1_21_1["elements"][0].get("shade").is_some());
    assert!(v1_21_1["elements"][0].get("light_emission").is_none());
    assert!(
        v1_21_1["elements"][0]
            .get("shade_direction_override")
            .is_none()
    );
    assert_eq!(v1_21_1["elements"][0]["faces"]["up"]["rotation"], "90");
    assert_eq!(v1_21_1["elements"][0]["faces"]["up"]["tintindex"], 0);

    set_target_version(MinecraftVersion::V26_3 as u8);
    let v26_3: serde_json::Value = serde_json::from_str(&model.to_string()).unwrap();
    assert!(v26_3.get("overrides").is_none());
    assert!(v26_3["elements"][0].get("shade").is_none());
    assert_eq!(v26_3["elements"][0]["light_emission"], 15);
    assert_eq!(v26_3["elements"][0]["shade_direction_override"], "up");
}

#[test]
fn test_blockstate_item_font_lang_sounds_and_asset_paths() {
    let _guard = GlobalStateGuard::new();

    // Blockstate variants + multipart + version-gated z
    let bs = Blockstate::from_json(
        "",
        Identifier::new("minecraft", "custom_block"),
        r#"{"variants":{"":{"model":"custom:block/base","x":90,"z":180,"uvlock":true}}}"#,
    )
    .unwrap();
    assert_eq!(bs.path(), "assets/minecraft/blockstates/custom_block.json");

    let mp = Blockstate::from_json(
        "ov",
        Identifier::new("minecraft", "fence"),
        r#"{"multipart":[{"when":{"OR":[{"north":"true"}]},"apply":[{"model":"custom:block/base","weight":"2"}]}]}"#,
    )
    .unwrap();
    assert_eq!(mp.path(), "ov/assets/minecraft/blockstates/fence.json");

    // Item + version-gated fields
    let item = Item::from_json(
        "",
        Identifier::new("custom", "wand"),
        r#"{
            "model": {"type": "minecraft:model", "model": "custom:item/wand_model"},
            "hand_animation_on_swap": false,
            "oversized_in_gui": true,
            "swap_animation_scale": 1.5
        }"#,
    )
    .unwrap();
    assert_eq!(item.path(), "assets/custom/items/wand.json");

    // Font bitmap registration
    let font = Font::from_json(
        "ov",
        Identifier::new("custom", "hud"),
        r#"{
            "providers": [
                {"type": "bitmap", "file": "custom:font/icons.png", "ascent": 7, "height": 8, "chars": ["\uE001"]},
                {"type": "space", "advances": {" ": 4.0}},
                {"type": "reference", "id": "minecraft:default"}
            ]
        }"#,
    )
    .unwrap();
    assert_eq!(font.path(), "ov/assets/custom/font/hud.json");
    assert_eq!(
        get_id_usage_counter().font_textures.pop().as_deref(),
        Some("custom:font/icons")
    );

    // SoundDefinitions: file entries count usage, event entries do not
    let defs = SoundDefinitions::from_json(
        "",
        "custom",
        r#"{
            "sfx.hit": {
                "replace": true,
                "subtitle": "sub.hit",
                "sounds": [
                    "custom:hit1",
                    {"name": "custom:hit2", "volume": 0.8, "weight": "2"},
                    {"type": "event", "name": "custom:sfx.other"}
                ]
            }
        }"#,
    )
    .unwrap();
    assert_eq!(defs.path(), "assets/custom/sounds.json");
    let counter = get_id_usage_counter();
    assert_eq!(
        counter.get_usage_count(&Identifier::new("custom", "hit1"), IdCategory::Sound),
        1
    );
    assert_eq!(
        counter.get_usage_count(&Identifier::new("custom", "hit2"), IdCategory::Sound),
        1
    );
    assert_eq!(
        counter.get_usage_count(&Identifier::new("custom", "sfx.other"), IdCategory::Sound),
        0
    );

    // Lang
    let lang = Lang::from_json(
        "ov",
        Identifier::new("custom", "en_us"),
        r#"{"item.custom.sword": "Custom Sword"}"#,
    )
    .unwrap();
    assert_eq!(lang.path(), "ov/assets/custom/lang/en_us.json");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&lang.to_string()).unwrap()["item.custom.sword"],
        "Custom Sword"
    );

    // Apply mappings and check serialization + paths
    let mut m = Mapping::default();
    m.model_mappings
        .insert("custom:block/base".to_string(), "_:m".to_string());
    m.model_mappings
        .insert("custom:item/wand_model".to_string(), "_:w".to_string());
    m.texture_mappings.assets_mapping.insert(
        Identifier::new("custom", "font/icons"),
        Identifier::new("_", "a"),
    );
    m.texture_mappings.assets_mapping.insert(
        Identifier::new("custom", "block/ore"),
        Identifier::new("_", "./b"),
    );
    m.sound_mappings
        .insert("custom:hit1".to_string(), "_:s1".to_string());
    m.sound_mappings
        .insert("custom:hit2".to_string(), "_:s2".to_string());
    m.sound_mappings.insert(
        "custom:sfx.other".to_string(),
        "_:should_not_apply".to_string(),
    );
    set_mappings(m);

    // Older than 1.21.11 skips z, older than 1.21.6 skips oversized_in_gui & swap_animation_scale
    set_target_version(MinecraftVersion::V1_21_5 as u8);
    let bs_old: serde_json::Value = serde_json::from_str(&bs.to_string()).unwrap();
    assert_eq!(bs_old["variants"][""]["model"], "_:m");
    assert!(bs_old["variants"][""].get("z").is_none());
    let item_old: serde_json::Value = serde_json::from_str(&item.to_string()).unwrap();
    assert_eq!(item_old["model"]["model"], "_:w");
    assert!(item_old.get("oversized_in_gui").is_none());
    assert!(item_old.get("swap_animation_scale").is_none());

    set_target_version(MinecraftVersion::V1_21_11 as u8);
    let bs_new: serde_json::Value = serde_json::from_str(&bs.to_string()).unwrap();
    assert_eq!(bs_new["variants"][""]["z"], 180);
    let item_new: serde_json::Value = serde_json::from_str(&item.to_string()).unwrap();
    assert_eq!(item_new["oversized_in_gui"], true);
    assert_eq!(item_new["swap_animation_scale"], 1.5);

    let mp_val: serde_json::Value = serde_json::from_str(&mp.to_string()).unwrap();
    assert_eq!(mp_val["multipart"][0]["apply"][0]["model"], "_:m");
    assert_eq!(mp_val["multipart"][0]["apply"][0]["weight"], "2");

    let font_val: serde_json::Value = serde_json::from_str(&font.to_string()).unwrap();
    assert_eq!(font_val["providers"][0]["file"], "_:a.png");
    assert_eq!(font_val["providers"][1]["advances"][" "], 4);

    let defs_val: serde_json::Value = serde_json::from_str(&defs.to_string()).unwrap();
    let sounds = defs_val["sfx.hit"]["sounds"].as_array().unwrap();
    assert_eq!(sounds[0], "_:s1");
    assert_eq!(sounds[1]["name"], "_:s2");
    assert_eq!(sounds[1]["weight"], "2");
    assert_eq!(sounds[2]["type"], "event");
    assert_eq!(sounds[2]["name"], "custom:sfx.other");

    let tex = AssetTexture::new("ov", Identifier::new("custom", "block/ore"), vec![]);
    assert_eq!(tex.path(), "ov/assets/_/textures/./b.png");
    let sound = Sound::new("ov1", Identifier::new("custom", "hit1"), vec![]);
    assert_eq!(sound.path(), "ov1/assets/_/sounds/s1.ogg");
}

#[test]
fn test_texture_optimize_checksums_caching_and_invalid_fallback() {
    let png = make_png(8, 8, 5);
    let (_, _, log_tx, mut log_rx) = test_channels();

    // Clean PNG: valid IDAT Adler-32 and trailing IEND CRC
    let mut clean_opts = Options::fast();
    clean_opts.corrupt_png_files = false;
    let clean_out = Texture::new(png.clone()).optimize(
        &clean_opts,
        &log_tx,
        &None,
        "assets/custom/textures/block/a.png",
    );
    let clean_chunks = parse_png_chunks(&clean_out);
    assert!(clean_chunks.iter().any(|c| &c.chunk_type == b"IHDR"));
    let clean_idat = clean_chunks
        .iter()
        .find(|c| &c.chunk_type == b"IDAT")
        .unwrap();
    let clean_iend = clean_chunks
        .iter()
        .find(|c| &c.chunk_type == b"IEND")
        .unwrap();
    assert!(clean_iend.stored_crc.is_some());
    let mut decompressor = libdeflater::Decompressor::new();
    let mut decoded = vec![0_u8; 1024];
    assert!(
        decompressor
            .zlib_decompress(&clean_idat.data, &mut decoded)
            .is_ok()
    );

    // Corrupt PNG mode: zeroed IDAT Adler-32 trailer and omitted IEND CRC
    let mut corrupt_opts = Options::fast();
    corrupt_opts.corrupt_png_files = true;
    let corrupt_out = Texture::new(png.clone()).optimize(
        &corrupt_opts,
        &log_tx,
        &None,
        "assets/custom/textures/block/a.png",
    );
    let corrupt_chunks = parse_png_chunks(&corrupt_out);
    let corrupt_idat = corrupt_chunks
        .iter()
        .find(|c| &c.chunk_type == b"IDAT")
        .unwrap();
    let corrupt_iend = corrupt_chunks
        .iter()
        .find(|c| &c.chunk_type == b"IEND")
        .unwrap();
    assert_eq!(
        &corrupt_idat.data[corrupt_idat.data.len() - 4..],
        &[0, 0, 0, 0]
    );
    assert_eq!(corrupt_iend.stored_crc, None);
    assert!(drain_logs(&mut log_rx).is_empty());

    // Cache hit & compatibility matrix (Best satisfies Normal & Fast; corrupt flag mismatch misses)
    let cache = Some(Cache {
        items: DashMap::new(),
    });
    let first = Texture::new(png.clone()).optimize(&Options::best(), &log_tx, &cache, "tex.png");
    assert_eq!(cache.as_ref().unwrap().items.len(), 1);
    let second = Texture::new(png.clone()).optimize(&Options::normal(), &log_tx, &cache, "tex.png");
    assert_eq!(first, second);
    assert!(
        drain_logs(&mut log_rx)
            .iter()
            .any(|l| l.message.contains("loaded from cache"))
    );
    let third = Texture::new(png.clone()).optimize(&Options::fast(), &log_tx, &cache, "tex.png");
    assert_eq!(first, third);
    assert!(
        drain_logs(&mut log_rx)
            .iter()
            .any(|l| l.message.contains("loaded from cache"))
    );
    let fourth = Texture::new(png).optimize(&clean_opts, &log_tx, &cache, "tex.png");
    assert_ne!(fourth, first);
    assert!(drain_logs(&mut log_rx).is_empty());

    // Invalid PNG bytes fall back cleanly
    let invalid = b"not a png at all".to_vec();
    let fallback =
        Texture::new(invalid.clone()).optimize(&Options::fast(), &log_tx, &None, "broken.png");
    assert_eq!(fallback, invalid);
    let logs = drain_logs(&mut log_rx);
    assert_eq!(logs.len(), 1);
    assert!(logs[0].message.contains("Could not optimize image"));
}

#[test]
fn test_sound_convert_ogg_and_optimize_fallback() {
    use common::make_ogg;
    use packobf::options::SoundQuality;
    use packobf::resource_pack::files::sound::convert_ogg;
    use std::io::Cursor;

    let _guard = GlobalStateGuard::new();
    let (_, _, log_tx, mut log_rx) = test_channels();

    // Stereo -> mono with dynamic quality
    let stereo = make_ogg(22050, 2, 0.2, 440.0);
    let mono_from_stereo = convert_ogg(&stereo, 1, &SoundQuality::Dynamic).unwrap();
    let dec = vorbis_rs::VorbisDecoder::new(Cursor::new(&mono_from_stereo)).unwrap();
    assert_eq!(dec.channels().get(), 1);
    assert_eq!(dec.sampling_frequency().get(), 22050);

    // Mono -> stereo with explicit quality
    let mono = make_ogg(22050, 1, 0.15, 330.0);
    let stereo_from_mono = convert_ogg(&mono, 2, &SoundQuality::Three).unwrap();
    let dec2 = vorbis_rs::VorbisDecoder::new(Cursor::new(&stereo_from_mono)).unwrap();
    assert_eq!(dec2.channels().get(), 2);

    // Sound::optimize populates cache for valid OGG
    let cache = Some(Cache {
        items: DashMap::new(),
    });
    let sound = Sound::new("", Identifier::new("custom", "sfx/tone"), stereo);
    let out = sound.optimize(&Options::normal(), &log_tx, &cache);
    let dec3 = vorbis_rs::VorbisDecoder::new(Cursor::new(&out)).unwrap();
    assert_eq!(dec3.channels().get(), 1);
    assert_eq!(cache.as_ref().unwrap().items.len(), 1);
    assert!(drain_logs(&mut log_rx).is_empty());

    // Invalid OGG logs Warning and returns original bytes
    let invalid = b"not an ogg stream".to_vec();
    let bad = Sound::new("", Identifier::new("custom", "sfx/bad"), invalid.clone());
    assert_eq!(bad.optimize(&Options::normal(), &log_tx, &None), invalid);
    let logs = drain_logs(&mut log_rx);
    assert_eq!(logs.len(), 1);
    assert!(matches!(logs[0].level, LogLevel::Warning));
    assert!(logs[0].message.contains("Could not optimize sound"));
}

#[test]
fn test_shader_optimize_none_minify_obfuscate_overlays_and_invalid() {
    let valid_glsl = r#"#version 150
// Comment to strip
uniform sampler2D MyCustomSampler;
in vec2 texCoord0;
out vec4 fragColor;

float privateHelperFunction(float inputVal) {
    float localFactor = inputVal * 0.5;
    return localFactor + 0.25;
}

void main() {
    vec4 color = texture(MyCustomSampler, texCoord0);
    fragColor = vec4(color.rgb * privateHelperFunction(color.a), color.a);
}
"#;
    let path = "assets/custom/shaders/core/test_shader.fsh";
    let (_, _, log_tx, mut log_rx) = test_channels();

    // None: passes through untouched
    let out_none = optimize_shaders(
        vec![Shader::new(path, valid_glsl, false)],
        BTreeSet::new(),
        None,
        &Options::fast(),
        &log_tx,
    );
    assert_eq!(out_none[0].1, valid_glsl.as_bytes());

    // Minify: strips comments & whitespace
    let mut minify_opts = Options::fast();
    minify_opts.shader_compression = ShaderCompression::Minify;
    minify_opts.target_version = Some(MinecraftVersion::V1_21_4);
    let out_min = optimize_shaders(
        vec![Shader::new(path, valid_glsl, true)],
        BTreeSet::from(["MyCustomSampler".to_string()]),
        None,
        &minify_opts,
        &log_tx,
    );
    let min_text = String::from_utf8(out_min[0].1.clone()).unwrap();
    assert!(!min_text.contains("Comment to strip"));
    assert!(min_text.len() < valid_glsl.len());
    assert!(min_text.contains("privateHelperFunction"));
    assert!(min_text.contains("MyCustomSampler"));

    // Conservative: renames private locals while keeping JSON-referenced uniform
    let mut obf_opts = Options::fast();
    obf_opts.shader_compression = ShaderCompression::Conservative;
    obf_opts.target_version = Some(MinecraftVersion::V1_21_4);
    let out_obf = optimize_shaders(
        vec![Shader::new(path, valid_glsl, true)],
        BTreeSet::from(["MyCustomSampler".to_string()]),
        None,
        &obf_opts,
        &log_tx,
    );
    let obf_text = String::from_utf8(out_obf[0].1.clone()).unwrap();
    assert!(obf_text.contains("MyCustomSampler"));
    assert!(!obf_text.contains("localFactor"));

    // Overlay shader + undeclared overlay warning
    let _ = drain_logs(&mut log_rx);
    let mcmeta = PackMcmeta::from_json(
        r#"{"pack":{"pack_format":46,"description":""},"overlays":{"entries":[{"directory":"ov_active","formats":[46,75]}]}}"#,
    )
    .unwrap();
    let out_ov = optimize_shaders(
        vec![
            Shader::new(
                "ov_active/assets/custom/shaders/core/test_shader.fsh",
                valid_glsl,
                true,
            ),
            Shader::new(
                "ov_undeclared/assets/custom/shaders/core/unused.fsh",
                valid_glsl,
                true,
            ),
        ],
        BTreeSet::from(["MyCustomSampler".to_string()]),
        Some(&mcmeta),
        &minify_opts,
        &log_tx,
    );
    assert!(String::from_utf8(out_ov[0].1.clone()).unwrap().len() < valid_glsl.len());
    // Undeclared overlay shader is never loaded -> kept unchanged with Warning
    assert_eq!(out_ov[1].1, valid_glsl.as_bytes());
    let ov_logs = drain_logs(&mut log_rx);
    assert!(ov_logs.iter().any(|l| {
        matches!(l.level, LogLevel::Warning)
            && l.message.contains("not loaded by any supported version")
    }));

    // Invalid GLSL: logs Warning and preserves original source
    let bad_glsl = "void main( { THIS IS NOT VALID GLSL ;;;";
    let out_bad = optimize_shaders(
        vec![Shader::new(path, bad_glsl, true)],
        BTreeSet::new(),
        None,
        &minify_opts,
        &log_tx,
    );
    assert_eq!(out_bad[0].1, bad_glsl.as_bytes());
    let logs = drain_logs(&mut log_rx);
    assert!(logs.iter().any(|l| {
        matches!(l.level, LogLevel::Warning) && l.message.contains("Could not parse shader")
    }));
}

#[test]
fn test_atlas_directory_source_without_trailing_slash() {
    // Standard Minecraft atlas directory syntax omits trailing `/` from `source`
    let atlas: Atlas = serde_json::from_str(
        r#"{"sources":[{"type":"directory","source":"custom_dir","prefix":"spr/"}]}"#,
    )
    .unwrap();

    assert_eq!(
        atlas.get_identifier(&Identifier::new("custom", "spr/tile")),
        Some(Identifier::new("custom", "custom_dir/tile"))
    );
    assert_eq!(
        atlas.get_sprites(&Identifier::new("custom", "custom_dir/tile")),
        vec![Identifier::new("custom", "spr/tile")]
    );
    // Sibling folder sharing a string prefix must not match
    assert!(
        atlas
            .get_sprites(&Identifier::new("custom", "custom_dir_extra/tile"))
            .is_empty()
    );
}

#[test]
fn test_atlas_paletted_permutations_default_separator_is_underscore() {
    let atlas: Atlas = serde_json::from_str(
        r#"{
            "sources": [{
                "type": "paletted_permutations",
                "textures": ["custom:trims/helmet"],
                "palette_key": "minecraft:trims/color_palettes/trim_palette",
                "permutations": {
                    "gold": "minecraft:trims/color_palettes/gold"
                }
            }]
        }"#,
    )
    .unwrap();

    let expected = Identifier::new("custom", "trims/helmet_gold");
    assert_eq!(
        atlas.get_sprites(&Identifier::new("custom", "trims/helmet")),
        vec![expected.clone()]
    );
    assert!(atlas.has_declared_sprite(&expected));
}

#[test]
fn test_atlas_filter_only_affects_preceding_sources() {
    let atlas: Atlas = serde_json::from_str(
        r#"{
            "sources": [
                {"type": "single", "resource": "custom:tex/removed", "sprite": "custom:spr/removed"},
                {"type": "filter", "pattern": {"namespace": "^custom$"}},
                {"type": "single", "resource": "custom:tex/kept", "sprite": "custom:spr/kept"}
            ]
        }"#,
    )
    .unwrap();

    // Preceding source is filtered out
    assert!(
        atlas
            .get_sprites(&Identifier::new("custom", "tex/removed"))
            .is_empty()
    );
    assert!(!atlas.has_declared_sprite(&Identifier::new("custom", "spr/removed")));

    // Subsequent source added AFTER the filter must remain
    assert_eq!(
        atlas.get_sprites(&Identifier::new("custom", "tex/kept")),
        vec![Identifier::new("custom", "spr/kept")]
    );
    assert!(atlas.has_declared_sprite(&Identifier::new("custom", "spr/kept")));
    assert_eq!(
        atlas.get_identifier(&Identifier::new("custom", "spr/kept")),
        Some(Identifier::new("custom", "tex/kept"))
    );
}

#[test]
fn test_item_select_block_state_property_parses() {
    let _guard = GlobalStateGuard::new();
    let json = r#"{
        "model": {
            "type": "minecraft:select",
            "property": "minecraft:block_state",
            "block_state_property": "honey_level",
            "cases": [
                {
                    "when": "5",
                    "model": {"type": "minecraft:model", "model": "custom:item/full_beehive"}
                }
            ],
            "fallback": {"type": "minecraft:model", "model": "custom:item/empty_beehive"}
        }
    }"#;

    let item = Item::from_json("", Identifier::new("minecraft", "beehive"), json).unwrap();
    let out: serde_json::Value = serde_json::from_str(&item.to_string()).unwrap();
    assert_eq!(out["model"]["block_state_property"], "honey_level");
}

#[test]
fn test_texture_optimize_clean_png_has_valid_chunk_crcs() {
    let png = make_png(8, 8, 9);
    let (_, _, log_tx, _log_rx) = test_channels();

    let mut clean_opts = Options::fast();
    clean_opts.corrupt_png_files = false;
    let clean_out = Texture::new(png).optimize(
        &clean_opts,
        &log_tx,
        &None,
        "assets/custom/textures/block/clean.png",
    );
    let chunks = parse_png_chunks(&clean_out);
    assert!(!chunks.is_empty());
    for chunk in &chunks {
        assert_eq!(
            chunk.stored_crc,
            Some(chunk.computed_crc),
            "chunk {:?} has invalid CRC when corrupt_png_files is false",
            std::str::from_utf8(&chunk.chunk_type)
        );
    }
}

#[test]
fn test_sound_optimize_reads_from_cache_and_respects_quality() {
    use common::make_ogg;
    use packobf::options::SoundQuality;

    let _guard = GlobalStateGuard::new();
    let (_, _, log_tx, _log_rx) = test_channels();
    let cache = Some(Cache {
        items: DashMap::new(),
    });

    let ogg = make_ogg(22050, 1, 0.15, 440.0);
    let sound = Sound::new("", Identifier::new("custom", "sfx/cached"), ogg);

    let mut opts_q2 = Options::fast();
    opts_q2.sound_quality = SoundQuality::Two;
    let _first = sound.optimize(&opts_q2, &log_tx, &cache);
    assert_eq!(cache.as_ref().unwrap().items.len(), 1);

    // Replace the cached payload with a sentinel to detect whether optimize() actually reads from cache
    let sentinel = b"cached_ogg_sentinel".to_vec();
    for mut entry in cache.as_ref().unwrap().items.iter_mut() {
        entry.value_mut().data = sentinel.clone();
    }

    // Same sound + same quality should return the cached entry
    let second = sound.optimize(&opts_q2, &log_tx, &cache);
    assert_eq!(second, sentinel);

    // Different sound quality should NOT reuse the incompatible cached entry
    let mut opts_q8 = Options::fast();
    opts_q8.sound_quality = SoundQuality::Eight;
    let third = sound.optimize(&opts_q8, &log_tx, &cache);
    assert_ne!(third, sentinel);
}

#[test]
fn test_shader_optimize_26_4_include_dialect() {
    let glsl_26_4 = r#"#version 330
#extension GL_ARB_separate_shader_objects : require
#include <minecraft:dynamictransforms.glsl>

layout(location = 0) in vec4 vertexColor;
layout(location = 0) out vec4 fragColor;

float privateAlphaGuard(float value) {
    float floorLevel = 0.0;
    return value - floorLevel;
}

void main() {
    vec4 color = vertexColor;
    if (privateAlphaGuard(color.a) <= 0.0) {
        discard;
    }
    fragColor = color * ColorModulator;
}
"#;
    let path = "assets/minecraft/shaders/core/gui.fsh";
    let (_, _, log_tx, _log_rx) = test_channels();

    let mut obf_opts = Options::fast();
    obf_opts.shader_compression = ShaderCompression::Balanced;
    obf_opts.target_version = Some(MinecraftVersion::V26_4);
    let out = optimize_shaders(
        vec![Shader::new(path, glsl_26_4, true)],
        BTreeSet::new(),
        None,
        &obf_opts,
        &log_tx,
    );
    let text = String::from_utf8(out[0].1.clone()).unwrap();
    assert!(text.len() < glsl_26_4.len());
    assert!(text.contains("#include"));
    assert!(text.contains("dynamictransforms.glsl"));
    assert!(text.contains("ColorModulator"));
    assert!(!text.contains("floorLevel"));
}
