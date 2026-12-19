#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::float_cmp_const
)]

mod common;

use common::{GlobalStateGuard, inflate_raw_deflate, unique_temp_path};
use dashmap::DashMap;
use libdeflater::{Decompressor, adler32};
use packobf::cache::{Cache, ItemType};
use packobf::deflate::libdeflater::{libdeflater_deflate, libdeflater_zlib};
use packobf::options::{Compression, Options, Preset, ShaderCompression, SoundQuality};
use packobf::utils::clean_json_numbers;
use packobf::version::{
    MinecraftVersion, get_version, is_newer_than_1_21_1, is_newer_than_1_21_2,
    is_newer_than_1_21_4, is_newer_than_1_21_5, is_newer_than_26_3, is_not_between_26_1_and_26_2,
    is_older_than_1_21_1, is_older_than_1_21_2, is_older_than_1_21_4, is_older_than_1_21_5,
    is_older_than_26_3, set_target_version,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io;
use packobf::resource_pack::files::atlas::directory_source_prefix;

#[test]
fn test_clean_json_numbers_converts_whole_floats_recursively() {
    let mut val = json!({
        "zero": 0.0,
        "positive": 42.0,
        "negative": -7.0,
        "fractional": 1.5,
        "nested": [1.0, 2.25, {"deep": -0.0, "text": "1.0", "flag": true, "nil": null}]
    });

    clean_json_numbers(&mut val);

    assert_eq!(serde_json::to_string(&val["zero"]).unwrap(), "0");
    assert_eq!(serde_json::to_string(&val["positive"]).unwrap(), "42");
    assert_eq!(serde_json::to_string(&val["negative"]).unwrap(), "-7");
    assert_eq!(serde_json::to_string(&val["fractional"]).unwrap(), "1.5");
    assert_eq!(serde_json::to_string(&val["nested"][0]).unwrap(), "1");
    assert_eq!(serde_json::to_string(&val["nested"][1]).unwrap(), "2.25");
    assert_eq!(
        serde_json::to_string(&val["nested"][2]["deep"]).unwrap(),
        "0"
    );
    assert_eq!(val["nested"][2]["text"], json!("1.0"));
    assert_eq!(val["nested"][2]["flag"], json!(true));
    assert!(val["nested"][2]["nil"].is_null());
}

#[test]
fn test_options_presets_and_enums() {
    let fast = Options::from_preset(Preset::Fast);
    assert!(matches!(fast.compression, Compression::Fast));
    assert!(!fast.rename_files);
    assert!(!fast.block_unzipping);
    assert!(!fast.corrupt_png_files);
    assert_eq!(fast.shader_compression, ShaderCompression::None);
    assert_eq!(fast.sound_quality, SoundQuality::Dynamic);

    let normal = Options::from_preset(Preset::Normal);
    assert!(matches!(normal.compression, Compression::Normal));
    assert!(!normal.rename_files);
    assert!(!normal.block_unzipping);
    assert!(!normal.corrupt_png_files);

    let best = Options::from_preset(Preset::Best);
    assert!(matches!(best.compression, Compression::Normal));
    assert!(best.rename_files);
    assert!(best.block_unzipping);
    assert!(best.corrupt_png_files);

    assert!(matches!(Compression::from_u8(0), Compression::Fast));
    assert!(matches!(Compression::from_u8(1), Compression::Normal));
    assert!(matches!(Compression::from_u8(255), Compression::Normal));

    assert_eq!(ShaderCompression::from_u8(0), ShaderCompression::None);
    assert_eq!(ShaderCompression::from_u8(1), ShaderCompression::Minify);
    assert_eq!(
        ShaderCompression::from_u8(2),
        ShaderCompression::Conservative
    );
    assert_eq!(ShaderCompression::from_u8(3), ShaderCompression::Balanced);
    assert_eq!(ShaderCompression::from_u8(4), ShaderCompression::Aggressive);
    assert_eq!(ShaderCompression::from_u8(99), ShaderCompression::None);

    assert!(ShaderCompression::None.profile().is_none());
    assert!(ShaderCompression::Minify.profile().is_none());
    assert!(matches!(
        ShaderCompression::Conservative.profile(),
        Some(mcglsl::Profile::Conservative)
    ));
    assert!(matches!(
        ShaderCompression::Balanced.profile(),
        Some(mcglsl::Profile::Balanced)
    ));
    assert!(matches!(
        ShaderCompression::Aggressive.profile(),
        Some(mcglsl::Profile::Aggressive)
    ));

    assert_eq!(SoundQuality::Dynamic.value(), None);
    assert_eq!(SoundQuality::MinusOne.value(), Some(-0.1));
    assert_eq!(SoundQuality::Zero.value(), Some(0.0));
    assert_eq!(SoundQuality::Five.value(), Some(0.5));
    assert_eq!(SoundQuality::Ten.value(), Some(1.0));
}

#[test]
fn test_minecraft_version_from_u8_and_checks() {
    let _guard = GlobalStateGuard::new();

    assert_eq!(
        MinecraftVersion::from_u8(34),
        Some(MinecraftVersion::V1_21_1)
    );
    assert_eq!(
        MinecraftVersion::from_u8(46),
        Some(MinecraftVersion::V1_21_4)
    );
    assert_eq!(
        MinecraftVersion::from_u8(75),
        Some(MinecraftVersion::V1_21_11)
    );
    assert_eq!(MinecraftVersion::from_u8(84), Some(MinecraftVersion::V26_1));
    assert_eq!(MinecraftVersion::from_u8(97), Some(MinecraftVersion::V26_3));
    assert_eq!(MinecraftVersion::from_u8(0), None);
    assert_eq!(MinecraftVersion::from_u8(100), None);

    // Unset (0): neither older nor newer
    assert_eq!(get_version(), 0);
    assert!(!is_older_than_1_21_1(()));
    assert!(!is_older_than_1_21_4(()));
    assert!(!is_older_than_26_3(()));
    assert!(!is_newer_than_1_21_1(()));
    assert!(!is_newer_than_26_3(()));

    // Target 1.21.4
    set_target_version(MinecraftVersion::V1_21_4 as u8);
    assert_eq!(get_version(), 46);
    assert!(!is_older_than_1_21_1(()));
    assert!(!is_older_than_1_21_2(()));
    assert!(!is_older_than_1_21_4(()));
    assert!(is_older_than_1_21_5(()));
    assert!(is_older_than_26_3(()));

    assert!(is_newer_than_1_21_1(()));
    assert!(is_newer_than_1_21_2(()));
    assert!(!is_newer_than_1_21_4(()));
    assert!(!is_newer_than_1_21_5(()));
}

#[test]
fn test_libdeflater_deflate_and_zlib() {
    let inputs: Vec<Vec<u8>> = vec![
        vec![],
        b"hello world".to_vec(),
        b"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_vec(),
        (0..=255).collect(),
    ];

    for level in [1_u8, 6, 12] {
        for input in &inputs {
            let compressed = libdeflater_deflate(input, level).unwrap();
            assert_eq!(&inflate_raw_deflate(&compressed), input);
        }
    }

    let input = b"PackOBF zlib compression test payload repeated repeated repeated";
    let with_checksum = libdeflater_zlib(input, 6, true).unwrap();
    assert_eq!(&with_checksum[..2], &[0x78, 0x9C]);
    assert_eq!(
        &with_checksum[with_checksum.len() - 4..],
        &adler32(input).to_be_bytes()
    );
    let mut decompressor = Decompressor::new();
    let mut out = vec![0_u8; input.len()];
    let n = decompressor
        .zlib_decompress(&with_checksum, &mut out)
        .unwrap();
    assert_eq!(&out[..n], input);

    let without_checksum = libdeflater_zlib(input, 12, false).unwrap();
    assert_eq!(&without_checksum[..2], &[0x78, 0x9C]);
    assert_eq!(
        &without_checksum[without_checksum.len() - 4..],
        &[0, 0, 0, 0]
    );
    assert_eq!(
        inflate_raw_deflate(&without_checksum[2..without_checksum.len() - 4]),
        input
    );
}

#[test]
fn test_cache_isolation_roundtrip_and_errors() {
    let cache = Cache {
        items: DashMap::new(),
    };
    let input = b"same input bytes";
    let mut sha = Sha256::new();
    sha.update(input);
    let hash: [u8; 32] = sha.finalize().into();

    cache.add_item(input, b"generic_out".to_vec(), 0, ItemType::Generic);
    cache.add_item(input, b"image_out".to_vec(), 1, ItemType::Image);
    cache.add_item(input, b"sound_out".to_vec(), 2, ItemType::Sound);

    assert_eq!(
        cache.with_item(&hash, ItemType::Generic, |it| (
            it.compression,
            it.data.clone()
        )),
        Some((0, b"generic_out".to_vec()))
    );
    assert_eq!(
        cache.with_item(&hash, ItemType::Image, |it| (
            it.compression,
            it.data.clone()
        )),
        Some((1, b"image_out".to_vec()))
    );
    assert_eq!(
        cache.with_item(&hash, ItemType::Sound, |it| (
            it.compression,
            it.data.clone()
        )),
        Some((2, b"sound_out".to_vec()))
    );
    assert!(
        cache
            .with_item(&[0_u8; 32], ItemType::Generic, |_| ())
            .is_none()
    );

    // Save / load roundtrip
    let path = unique_temp_path("cache_roundtrip");
    let path_str = path.to_str().unwrap();
    cache.save_to_file(path_str).unwrap();
    let loaded = Cache::load_from_file(path_str).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(loaded.items.len(), 3);
    assert_eq!(
        loaded.with_item(&hash, ItemType::Image, |it| (
            it.compression,
            it.data.clone()
        )),
        Some((1, b"image_out".to_vec()))
    );

    // Invalid magic
    let bad_magic_path = unique_temp_path("cache_bad_magic");
    std::fs::write(
        &bad_magic_path,
        b"BADMAGIC00\x00\x00\x00\x00\x00\x00\x00\x00",
    )
    .unwrap();
    assert_eq!(
        Cache::load_from_file(bad_magic_path.to_str().unwrap())
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::InvalidData
    );
    let _ = std::fs::remove_file(&bad_magic_path);

    // Truncated body
    let truncated_path = unique_temp_path("cache_truncated");
    let mut bytes = Vec::from(*b"PACKOBF001");
    bytes.extend_from_slice(&1_u64.to_le_bytes());
    std::fs::write(&truncated_path, bytes).unwrap();
    assert_eq!(
        Cache::load_from_file(truncated_path.to_str().unwrap())
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::UnexpectedEof
    );
    let _ = std::fs::remove_file(&truncated_path);

    // Non-existent file
    let missing = unique_temp_path("cache_missing");
    assert!(Cache::load_from_file(missing.to_str().unwrap()).is_err());
}

#[test]
fn test_is_not_between_26_1_and_26_2() {
    let _guard = GlobalStateGuard::new();

    // Unset (0) should return false
    assert!(!is_not_between_26_1_and_26_2(()));

    // Versions outside [26.1, 26.2] should return true
    set_target_version(MinecraftVersion::V1_21_4 as u8);
    assert!(is_not_between_26_1_and_26_2(()));

    set_target_version(MinecraftVersion::V26_3 as u8);
    assert!(is_not_between_26_1_and_26_2(()));

    // Versions within [26.1, 26.2] should return false
    set_target_version(MinecraftVersion::V26_1 as u8);
    assert!(!is_not_between_26_1_and_26_2(()));

    set_target_version(MinecraftVersion::V26_2 as u8);
    assert!(!is_not_between_26_1_and_26_2(()));
}

#[test]
fn test_clean_json_numbers_preserves_values_outside_i64_range() {
    let mut val = json!({
        "max_u64": u64::MAX,
        "large_float": 1e20
    });

    clean_json_numbers(&mut val);

    assert_eq!(val["max_u64"].as_u64(), Some(u64::MAX));
    assert!((val["large_float"].as_f64().unwrap() - 1e20).abs() < 1e10);
}

#[test]
fn test_clean_json_numbers_refuses_large_exponents() {
    let mut val = serde_json::from_str("{\"large_positive_exponent\": 1e+100000, \"large_negative_exponent\": 1e-100000}").unwrap();

    clean_json_numbers(&mut val);
    assert_eq!(val["large_positive_exponent"].as_number().unwrap().as_str(), "1e+100000");
    assert_eq!(val["large_negative_exponent"].as_number().unwrap().as_str(), "1e-100000");
}


#[test]
fn test_directory_source_prefix() {
    assert_eq!(directory_source_prefix(""), "");
    assert_eq!(directory_source_prefix("dir/"), "dir/");
    assert_eq!(directory_source_prefix("dir"), "dir/");
}
