#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

use libdeflater::{DecompressionError, Decompressor};
use packobf::deflate::libdeflater::libdeflater_zlib;
use packobf::options::Options;
use packobf::resource_pack::mapping::{self, IdUsageCounter, Mapping};
use packobf::{LogMessage, Progress, process_zip, version};
use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use tokio::sync::{mpsc, watch};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

static GLOBAL_STATE_LOCK: Mutex<()> = Mutex::new(());
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Serializes tests that read or mutate PackOBF's global statics
/// (`TARGET_VERSION`, `STRIP_UNKNOWN_FIELDS`, `GLOBAL_MAPPING`, `GLOBAL_ID_USAGE_COUNTER`)
/// and resets them on both acquisition and drop.
pub struct GlobalStateGuard {
    _lock: MutexGuard<'static, ()>,
}

impl GlobalStateGuard {
    pub fn new() -> Self {
        let lock = GLOBAL_STATE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        reset_global_state();
        Self { _lock: lock }
    }
}

impl Drop for GlobalStateGuard {
    fn drop(&mut self) {
        reset_global_state();
    }
}

pub fn reset_global_state() {
    version::set_target_version(0);
    packobf::resource_pack::files::set_strip_unknown_fields(true);
    mapping::set_mappings(Mapping::default());
    mapping::set_id_usage_counter(IdUsageCounter::default());
}

pub fn test_channels() -> (
    watch::Sender<Progress>,
    watch::Receiver<Progress>,
    mpsc::UnboundedSender<LogMessage>,
    mpsc::UnboundedReceiver<LogMessage>,
) {
    let (progress_tx, progress_rx) = watch::channel(Progress::Idle);
    let (log_tx, log_rx) = mpsc::unbounded_channel();
    (progress_tx, progress_rx, log_tx, log_rx)
}

pub fn drain_logs(rx: &mut mpsc::UnboundedReceiver<LogMessage>) -> Vec<LogMessage> {
    let mut logs = Vec::new();
    while let Ok(msg) = rx.try_recv() {
        logs.push(msg);
    }
    logs
}

pub fn unique_temp_path(prefix: &str) -> PathBuf {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "packobf_test_{prefix}_{}_{}.tmp",
        std::process::id(),
        id
    ))
}

pub fn build_input_zip(entries: &[(&str, &[u8])], directories: &[&str]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for dir in directories {
            zip.add_directory(*dir, opts).unwrap();
        }
        for (name, data) in entries {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }
    cursor.into_inner()
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn push_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&out[start..]).to_be_bytes());
}

/// Builds a valid RGBA PNG of `width x height` pixels with deterministic colors.
pub fn make_png(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_png_chunk(&mut out, b"IHDR", &ihdr);

    let mut raw = Vec::with_capacity((height as usize) * (1 + (width as usize) * 4));
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.push(((x * 29 + y * 17 + seed * 37) % 256) as u8);
            raw.push(((x * 11 + y * 41 + seed * 19) % 256) as u8);
            raw.push(((x * 7 + y * 23 + seed * 53) % 256) as u8);
            raw.push(255);
        }
    }
    let idat = libdeflater_zlib(&raw, 6, true).unwrap();
    push_png_chunk(&mut out, b"IDAT", &idat);
    push_png_chunk(&mut out, b"IEND", &[]);
    out
}

#[derive(Debug, Clone)]
pub struct PngChunkInfo {
    pub chunk_type: [u8; 4],
    pub data: Vec<u8>,
    pub stored_crc: Option<u32>,
    pub computed_crc: u32,
}

pub fn parse_png_chunks(bytes: &[u8]) -> Vec<PngChunkInfo> {
    assert!(
        bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n",
        "invalid PNG signature"
    );
    let mut pos = 8;
    let mut chunks = Vec::new();
    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let chunk_type: [u8; 4] = bytes[pos + 4..pos + 8].try_into().unwrap();
        let data_start = pos + 8;
        let data_end = data_start + len;
        let data = bytes[data_start..data_end].to_vec();
        let computed_crc = crc32(&bytes[pos + 4..data_end]);
        let stored_crc = if data_end + 4 <= bytes.len() {
            Some(u32::from_be_bytes(
                bytes[data_end..data_end + 4].try_into().unwrap(),
            ))
        } else {
            None
        };
        chunks.push(PngChunkInfo {
            chunk_type,
            data,
            stored_crc,
            computed_crc,
        });
        pos = data_end + if stored_crc.is_some() { 4 } else { 0 };
        if &chunk_type == b"IEND" {
            break;
        }
    }
    chunks
}

#[cfg(feature = "vorbis_rs")]
pub fn make_ogg(sample_rate: u32, channels: u8, duration_secs: f32, freq: f32) -> Vec<u8> {
    use std::num::{NonZeroU8, NonZeroU32};
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};

    let mut out = Vec::new();
    let mut builder = VorbisEncoderBuilder::new_with_serial(
        NonZeroU32::new(sample_rate).unwrap(),
        NonZeroU8::new(channels).unwrap(),
        &mut out,
        0,
    );
    builder.bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
        target_quality: 0.4,
    });
    let mut encoder = builder.build().unwrap();

    let total_samples = ((sample_rate as f32) * duration_secs) as usize;
    let mut offset = 0;
    while offset < total_samples {
        let n = (total_samples - offset).min(1024);
        let mut block = Vec::with_capacity(channels as usize);
        for ch in 0..channels {
            let f = freq + f32::from(ch) * 80.0;
            let samples: Vec<f32> = (0..n)
                .map(|i| {
                    let t = (offset + i) as f32 / sample_rate as f32;
                    (2.0 * std::f32::consts::PI * f * t).sin() * 0.5
                })
                .collect();
            block.push(samples);
        }
        encoder.encode_audio_block(&block).unwrap();
        offset += n;
    }
    encoder.finish().unwrap();
    out
}

#[derive(Debug, Clone)]
pub struct ZipEntryInfo {
    pub filename: String,
    pub compression_method: u16,
    pub compressed_size: u32,
    pub header_offset: u32,
    pub lfh_signature: u32,
    pub lfh_metadata_zeroed: bool,
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub struct ParsedOptimizedZip {
    pub entries: Vec<ZipEntryInfo>,
    pub by_name: HashMap<String, usize>,
    pub eocd_disk_number: u16,
}

impl ParsedOptimizedZip {
    pub fn get(&self, name: &str) -> Option<&ZipEntryInfo> {
        self.by_name.get(name).map(|&idx| &self.entries[idx])
    }

    pub fn json(&self, name: &str) -> serde_json::Value {
        let entry = self
            .get(name)
            .unwrap_or_else(|| panic!("expected ZIP entry '{name}'"));
        serde_json::from_slice(&entry.data)
            .unwrap_or_else(|e| panic!("invalid JSON in '{name}': {e}"))
    }

    pub fn text(&self, name: &str) -> String {
        let entry = self
            .get(name)
            .unwrap_or_else(|| panic!("expected ZIP entry '{name}'"));
        String::from_utf8(entry.data.clone()).unwrap()
    }
}

fn read_u16_le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

pub fn inflate_raw_deflate(compressed: &[u8]) -> Vec<u8> {
    let mut decompressor = Decompressor::new();
    let mut cap = compressed.len().saturating_mul(4).max(64);
    loop {
        let mut out = vec![0_u8; cap];
        match decompressor.deflate_decompress(compressed, &mut out) {
            Ok(written) => {
                out.truncate(written);
                return out;
            }
            Err(DecompressionError::InsufficientSpace) => cap *= 2,
            Err(e) => panic!("failed to inflate raw deflate stream: {e:?}"),
        }
    }
}

/// Parses an archive produced by `OptimizedZipWriter` directly from EOCD + Central Directory.
pub fn parse_optimized_zip(bytes: &[u8]) -> ParsedOptimizedZip {
    assert!(bytes.len() >= 22, "ZIP output shorter than EOCD");
    let eocd_pos = bytes.len() - 22;
    assert_eq!(
        read_u32_le(bytes, eocd_pos),
        0x0605_4b50,
        "missing EOCD signature"
    );
    let eocd_disk_number = read_u16_le(bytes, eocd_pos + 4);
    let cd_size = read_u32_le(bytes, eocd_pos + 12) as usize;
    let cd_start = read_u32_le(bytes, eocd_pos + 16) as usize;
    let cd_end = cd_start + cd_size;
    assert_eq!(cd_end, eocd_pos, "CD should end right at EOCD");

    let mut pos = cd_start;
    let mut entries = Vec::new();
    let mut by_name = HashMap::new();

    while pos < cd_end {
        assert_eq!(
            read_u32_le(bytes, pos),
            0x0201_4b50,
            "missing Central Directory entry signature at {pos}"
        );
        let compression_method = read_u16_le(bytes, pos + 10);
        let compressed_size = read_u32_le(bytes, pos + 20);
        let name_len = read_u16_le(bytes, pos + 28) as usize;
        let extra_len = read_u16_le(bytes, pos + 30) as usize;
        let comment_len = read_u16_le(bytes, pos + 32) as usize;
        let header_offset = read_u32_le(bytes, pos + 42);
        let filename = String::from_utf8(bytes[pos + 46..pos + 46 + name_len].to_vec()).unwrap();

        let lfh = header_offset as usize;
        let lfh_signature = read_u32_le(bytes, lfh);
        let lfh_metadata_zeroed = bytes[lfh + 4..lfh + 30].iter().all(|&b| b == 0);
        let payload = &bytes[lfh + 30..lfh + 30 + compressed_size as usize];
        let data = match compression_method {
            0 => payload.to_vec(),
            8 => inflate_raw_deflate(payload),
            other => panic!("unexpected compression method {other} for {filename}"),
        };

        by_name.insert(filename.clone(), entries.len());
        entries.push(ZipEntryInfo {
            filename,
            compression_method,
            compressed_size,
            header_offset,
            lfh_signature,
            lfh_metadata_zeroed,
            data,
        });

        pos += 46 + name_len + extra_len + comment_len;
    }

    ParsedOptimizedZip {
        entries,
        by_name,
        eocd_disk_number,
    }
}

pub fn run_pipeline(
    input_zip: Vec<u8>,
    options: &Options,
    cache_file: &Option<String>,
) -> (ParsedOptimizedZip, Vec<LogMessage>, Progress) {
    let (progress_tx, progress_rx, log_tx, mut log_rx) = test_channels();
    let out = process_zip(input_zip, options, progress_tx, &log_tx, cache_file).unwrap();
    let logs = drain_logs(&mut log_rx);
    let final_progress = progress_rx.borrow().clone();
    (parse_optimized_zip(&out), logs, final_progress)
}

pub fn resolve_id_to_path(id: &str, kind: &str, ext: &str) -> String {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    format!("assets/{ns}/{kind}/{path}.{ext}")
}

/// Resolves a sprite reference (e.g. `_:_/a`) through an atlas JSON into its texture file path.
pub fn resolve_sprite_via_atlas(atlas_json: &serde_json::Value, sprite_id: &str) -> Option<String> {
    let (ns, sprite_path) = sprite_id
        .split_once(':')
        .unwrap_or(("minecraft", sprite_id));
    for source in atlas_json["sources"].as_array()? {
        match source["type"].as_str()? {
            "single" | "minecraft:single" => {
                let res = source["resource"].as_str()?;
                let spr = source["sprite"].as_str().unwrap_or(res);
                if spr == sprite_id {
                    return Some(resolve_id_to_path(res, "textures", "png"));
                }
            }
            "directory" | "minecraft:directory" => {
                let src = source["source"].as_str()?;
                let prefix = source["prefix"].as_str()?;
                if let Some(rest) = sprite_path.strip_prefix(prefix) {
                    return Some(format!("assets/{ns}/textures/{src}/{rest}.png"));
                }
            }
            _ => {}
        }
    }
    None
}
