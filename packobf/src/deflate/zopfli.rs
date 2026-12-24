use crate::profile_scope;
use libdeflater::adler32;
use once_cell::sync::Lazy;
use std::io::{Error, Write};
use std::num::NonZeroU64;
use zopfli::{BlockType, DeflateEncoder, Options};

pub static BEST_ZOPFLI_OPTIONS: Lazy<Options> = Lazy::new(|| Options {
    iteration_count: NonZeroU64::new(15).unwrap(),
    iterations_without_improvement: NonZeroU64::new(u64::MAX).unwrap(),
    maximum_block_splits: 15,
});

pub static ULTRA_ZOPFLI_OPTIONS: Lazy<Options> = Lazy::new(|| Options {
    iteration_count: NonZeroU64::new(100).unwrap(),
    iterations_without_improvement: NonZeroU64::new(u64::MAX).unwrap(),
    maximum_block_splits: 100,
});

pub fn zopfli_zlib(input: &[u8], ultra: bool, checksum: bool) -> Result<Vec<u8>, Error> {
    profile_scope!(std::any::type_name_of_val(&zopfli_zlib));
    let mut compressed_data = zopfli_deflate(input, ultra)?;

    let checksum = if checksum {
        adler32(input).to_be_bytes()
    } else {
        [0; 4]
    };

    let mut out = Vec::with_capacity(2 + compressed_data.len() + 4);
    out.extend_from_slice(&[0x78, 0x9C]); // zlib header (fixed value) https://en.wikipedia.org/wiki/Zlib#Data_format
    out.append(&mut compressed_data);
    out.extend_from_slice(&checksum);

    Ok(out)
}

pub fn zopfli_deflate(input: &[u8], ultra: bool) -> Result<Vec<u8>, Error> {
    profile_scope!(std::any::type_name_of_val(&zopfli_deflate));
    let mut encoder = DeflateEncoder::new(
        if ultra {
            *ULTRA_ZOPFLI_OPTIONS
        } else {
            *BEST_ZOPFLI_OPTIONS
        },
        BlockType::Dynamic,
        Vec::new(),
    );
    encoder.write_all(input)?;
    let out = encoder.finish()?;
    Ok(out)
}