use crate::cache::{Cache, ItemType};
use crate::deflate::libdeflater::libdeflater_deflate;
use crate::options::{Compression, Options};
use crate::profile_scope;
use byteorder::{LittleEndian, WriteBytesExt};
use dashmap::DashMap;
use sha2::{Digest, Sha256};
use std::io::{self, Error, Seek, Write};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct CachedFileData {
    pub header_offset: u32,
    pub compression_method: u16,
    pub compressed_size: u32,
}

struct CentralDirectoryEntry {
    filename: String,
    compression_method: u16,
    compressed_size: u32,
    header_offset: u32,
}

struct Inner<W: Write + Seek> {
    writer: W,
    cd_entries: Vec<CentralDirectoryEntry>,
}

/// Writes one local header and payload per distinct content hash. Each path
/// still gets a central-directory entry pointing to its payload.
///
/// The archive omits metadata expected by standard ZIP readers. Call
/// [`Self::finish`] after all files have been added to write the directory.
pub struct OptimizedZipWriter<W: Write + Seek> {
    content_cache: DashMap<[u8; 32], CachedFileData>,
    inner: Arc<Mutex<Inner<W>>>,
}

impl<W: Write + Seek> OptimizedZipWriter<W> {
    pub fn new(writer: W) -> Self {
        Self {
            content_cache: DashMap::default(),
            inner: Arc::new(Mutex::new(Inner {
                writer,
                cd_entries: Vec::new(),
            })),
        }
    }

    pub fn add_file(
        &self,
        filename: &str,
        data: &[u8],
        options: &Options,
        cache: &Option<Cache>,
    ) -> io::Result<()> {
        profile_scope!(std::any::type_name_of_val(&Self::add_file));
        let mut sha256 = Sha256::new();
        sha256.update(data);
        let hash: [u8; 32] = sha256.finalize().into();

        let existing_match = self.content_cache.get(&hash).map(|r| r.clone());
        if let Some(cached_data) = existing_match {
            let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);

            Self::record_entry(&mut inner, filename, &cached_data);
            return Ok(());
        }
        let uncompressed_size = data.len() as u32;

        // Compress the data using DEFLATE
        let compressed_data = Self::compress(data, options, &hash, cache)?;
        let mut compressed_size = compressed_data.len() as u32;
        let using_store = compressed_size == 0; // Skip compression if it's larger when compressed
        if using_store {
            compressed_size = uncompressed_size;
        }
        let compression_method = if using_store {
            0 // Store
        } else {
            8 // Deflate
        };

        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);

        // Another thread may have written this payload while we compressed it.
        let re_check = self.content_cache.get(&hash).map(|r| r.clone());
        if let Some(cached_data) = re_check {
            Self::record_entry(&mut inner, filename, &cached_data);
            return Ok(());
        }

        // Record the precise start offset for the Local File Header
        let header_offset = inner.writer.stream_position()? as u32;

        // Write the Minimized Local File Header (LFH)
        // We zero out the metadata, filename length, and omit the filename string to save space.
        inner.writer.write_u32::<LittleEndian>(0x04034b50)?; // LFH Signature
        inner.writer.write_u16::<LittleEndian>(0)?; // Version needed to extract (Zeroed)
        inner.writer.write_u16::<LittleEndian>(0)?; // General purpose bit flag
        inner.writer.write_u16::<LittleEndian>(0)?; // Compression method (Zeroed)
        inner.writer.write_u32::<LittleEndian>(0)?; // Last mod file time and date (Zeroed)
        inner.writer.write_u32::<LittleEndian>(0)?; // CRC-32 (Zeroed)
        inner.writer.write_u32::<LittleEndian>(0)?; // Compressed size (Zeroed)
        inner.writer.write_u32::<LittleEndian>(0)?; // Uncompressed size (Zeroed)
        inner.writer.write_u16::<LittleEndian>(0)?; // File name length (Zeroed)
        inner.writer.write_u16::<LittleEndian>(0)?; // Extra field length (Zeroed)

        // Write the actual compressed payload
        if using_store {
            inner.writer.write_all(data)?; // When using Store
        } else {
            inner.writer.write_all(&compressed_data)?; // When using Deflate
        }

        let new_cache = CachedFileData {
            header_offset,
            compression_method,
            compressed_size
        };

        Self::record_entry(&mut inner, filename, &new_cache);
        self.content_cache.insert(hash, new_cache);

        Ok(())
    }

    // An empty result tells the caller to store the original bytes. Cache that
    // result too, so another run can skip compression at the same or lower level.
    fn compress(
        data: &[u8],
        options: &Options,
        hash: &[u8; 32],
        cache: &Option<Cache>,
    ) -> Result<Vec<u8>, Error> {
        if let Some(cache) = cache
            && let Some(bytes) = cache
                .with_item(hash, ItemType::Generic, |item| {
                    (item.compression >= options.compression as u8).then(|| item.data.clone())
                })
                .flatten()
        {
            return Ok(bytes);
        }
        let level = match options.compression {
            Compression::Fast => 6,
            Compression::Normal => 12,
        };
        let mut out = libdeflater_deflate(data, level)?;
        if out.len() > data.len() {
            out = Vec::new();
        }
        if let Some(cache) = cache {
            cache.add_item_hash(
                *hash,
                out.as_slice(),
                options.compression as u8,
                ItemType::Generic,
            );
        }
        Ok(out)
    }

    fn record_entry(inner: &mut Inner<W>, filename: &str, data: &CachedFileData) {
        inner.cd_entries.push(CentralDirectoryEntry {
            filename: filename.to_string(),
            compression_method: data.compression_method,
            compressed_size: data.compressed_size,
            header_offset: data.header_offset,
        });
    }

    /// Writes the central-directory and end-of-directory records, then flushes
    /// the output. Call once after all calls to [`Self::add_file`] have finished.
    pub fn finish(&self) -> io::Result<()> {
        profile_scope!(std::any::type_name_of_val(&Self::finish));
        let mut inner_guard = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Inner {
            ref mut writer,
            ref cd_entries,
        } = *inner_guard;

        let cd_start_offset = writer.stream_position()? as u32;

        // Write all Central Directory entries
        for entry in cd_entries {
            let filename_bytes = entry.filename.as_bytes();

            writer.write_u32::<LittleEndian>(0x02014b50)?; // CD Signature
            writer.write_u16::<LittleEndian>(0)?; // Version made by
            writer.write_u16::<LittleEndian>(0)?; // Version needed to extract
            writer.write_u16::<LittleEndian>(0)?; // General purpose bit flag
            writer.write_u16::<LittleEndian>(entry.compression_method)?; // Compression method
            writer.write_u32::<LittleEndian>(0)?; // Last mod file time and date
            writer.write_u32::<LittleEndian>(0)?; // Omitted CRC-32
            writer.write_u32::<LittleEndian>(entry.compressed_size)?; // Compressed size
            writer.write_u32::<LittleEndian>(0)?; // Omitted uncompressed size
            writer.write_u16::<LittleEndian>(filename_bytes.len() as u16)?; // File name length
            writer.write_u16::<LittleEndian>(0)?; // Extra field length
            writer.write_u16::<LittleEndian>(0)?; // File comment length
            writer.write_u16::<LittleEndian>(0)?; // Disk number start
            writer.write_u16::<LittleEndian>(0)?; // Internal file attributes
            writer.write_u32::<LittleEndian>(0)?; // External file attributes
            writer.write_u32::<LittleEndian>(entry.header_offset)?; // Relative offset of LFH

            writer.write_all(filename_bytes)?;
        }

        let cd_end_offset = writer.stream_position()? as u32;
        let cd_size = cd_end_offset - cd_start_offset;
        // Write End of Central Directory (EOCD) Record
        writer.write_u32::<LittleEndian>(0x06054b50)?; // EOCD Signature
        writer.write_u16::<LittleEndian>(u16::MAX)?; // Number of this disk
        writer.write_u16::<LittleEndian>(0)?; // Disk where CD starts
        writer.write_u16::<LittleEndian>(0)?; // Number of CD records on this disk
        writer.write_u16::<LittleEndian>(0)?; // Total number of CD records
        writer.write_u32::<LittleEndian>(cd_size)?; // Size of central directory
        writer.write_u32::<LittleEndian>(cd_start_offset)?; // Offset of start of CD
        writer.write_u16::<LittleEndian>(0)?; // ZIP file comment length

        writer.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn add_file_records_two_paths_with_one_payload() -> io::Result<()> {
        let writer = OptimizedZipWriter::new(Cursor::new(Vec::new()));
        let options = Options::fast();
        writer.add_file("first", b"x", &options, &None)?;
        let size_after_first = writer.inner.lock().unwrap().writer.get_ref().len();

        writer.add_file("second", b"x", &options, &None)?;

        let inner = writer.inner.lock().unwrap();
        assert_eq!(inner.writer.get_ref().len(), size_after_first);
        assert_eq!(inner.cd_entries.len(), 2);
        let first = &inner.cd_entries[0];
        let second = &inner.cd_entries[1];
        assert_eq!(first.filename, "first");
        assert_eq!(second.filename, "second");
        assert_eq!(first.header_offset, second.header_offset);
        assert_eq!(first.compression_method, 0);
        assert_eq!(second.compression_method, first.compression_method);
        assert_eq!(second.compressed_size, 1);
        Ok(())
    }

    #[test]
    fn compress_reuses_only_sufficient_cache_levels() -> io::Result<()> {
        let data = [b'a'; 128];
        let hash = Sha256::digest(data).into();
        let cache = Cache {
            items: DashMap::new(),
        };
        let cached_bytes = b"cached";
        cache.add_item_hash(
            hash,
            cached_bytes.as_slice(),
            Compression::Fast as u8,
            ItemType::Generic,
        );
        let cache = Some(cache);

        assert_eq!(
            OptimizedZipWriter::<Cursor<Vec<u8>>>::compress(
                &data,
                &Options::fast(),
                &hash,
                &cache
            )?,
            cached_bytes
        );
        let expected = libdeflater_deflate(&data, 12)?;
        assert_eq!(
            OptimizedZipWriter::<Cursor<Vec<u8>>>::compress(
                &data,
                &Options::normal(),
                &hash,
                &cache
            )?,
            expected
        );
        assert_eq!(
            OptimizedZipWriter::<Cursor<Vec<u8>>>::compress(
                &data,
                &Options::fast(),
                &hash,
                &cache
            )?,
            expected
        );
        Ok(())
    }
}
