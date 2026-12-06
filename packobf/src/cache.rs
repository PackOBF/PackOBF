use crate::profile_scope;
use dashmap::DashMap;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io;
use std::io::{BufReader, BufWriter, Read, Write};

const MAGIC_NUMBER: [u8; 10] = *b"PACKOBF001"; // Increase version number each time compression is changed (hex number)

pub struct CachedItem {
    pub compression: u8,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CachedItemKey {
    hash: [u8; 32],
    item_type: ItemType,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemType {
    Generic = 0,
    Image = 1,
    Sound = 2,
}

impl ItemType {
    const fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Image,
            2 => Self::Sound,
            _ => Self::Generic,
        }
    }
}

/// Stores optimized payloads by input SHA-256 and item type. Compression
/// settings belong to each value so callers can decide whether to reuse it.
pub struct Cache {
    pub items: DashMap<CachedItemKey, CachedItem>,
}

impl Cache {
    pub fn save_to_file(&self, path: &str) -> io::Result<()> {
        profile_scope!(std::any::type_name_of_val(&Cache::save_to_file));
        let file = File::create(path)?;
        let mut writer = BufWriter::new(file);

        writer.write_all(&MAGIC_NUMBER)?;

        // Write the number of entries (u64)
        writer.write_all(&(self.items.len() as u64).to_le_bytes())?;

        for x in &self.items {
            let cached_item_key = x.key();
            let item = x.value();

            // Write the Key (32 bytes)
            writer.write_all(cached_item_key.hash.as_slice())?;

            // Write the Type (1 byte)
            writer.write_all(&[cached_item_key.item_type as u8])?;

            // Write Compression (1 byte)
            writer.write_all(&[item.compression])?;

            // Write Data Length (u64) and Data
            writer.write_all(&(item.data.len() as u64).to_le_bytes())?;
            writer.write_all(&item.data)?;
        }

        writer.flush()?;
        Ok(())
    }

    pub fn load_from_file(path: &str) -> io::Result<Self> {
        profile_scope!(std::any::type_name_of_val(&Cache::load_from_file));
        let file = File::open(path)?;
        let mut reader = BufReader::new(file);
        let items = DashMap::new();

        let mut magic = [0_u8; 10];
        reader.read_exact(&mut magic)?;

        if magic != MAGIC_NUMBER {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Not a valid cache file: Magic number mismatch (may be from a different version of packobf)",
            ));
        }

        // Read the number of entries
        let mut len_bytes = [0_u8; 8];
        reader.read_exact(&mut len_bytes)?;
        let count = u64::from_le_bytes(len_bytes);

        for _ in 0..count {
            // Read Key
            let mut hash = [0_u8; 32];
            reader.read_exact(&mut hash)?;

            // Read Type
            let mut type_bytes = [0_u8; 1];
            reader.read_exact(&mut type_bytes)?;
            let item_type = ItemType::from_u8(type_bytes[0]);

            // Read Compression
            let mut comp_byte = [0_u8; 1];
            reader.read_exact(&mut comp_byte)?;
            let compression = comp_byte[0];

            // Read Data Length and then the Data
            let mut data_len_bytes = [0_u8; 8];
            reader.read_exact(&mut data_len_bytes)?;
            let data_len = usize::try_from(u64::from_le_bytes(data_len_bytes)).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "Cache entry is too large")
            })?;

            let mut data = vec![0_u8; data_len];
            reader.read_exact(&mut data)?;

            items.insert(
                CachedItemKey { hash, item_type },
                CachedItem { compression, data },
            );
        }

        Ok(Self { items })
    }

    /// Calls `f` while holding the cache entry's read guard. The callback
    /// should avoid writes to the cache while that guard is held.
    pub fn with_item<F, R>(&self, hash: &[u8; 32], item_type: ItemType, f: F) -> Option<R>
    where
        F: FnOnce(&CachedItem) -> R,
    {
        self.items
            .get(&CachedItemKey {
                hash: *hash,
                item_type,
            })
            .map(|item| f(item.value()))
    }

    pub fn add_item(
        &self,
        old_bytes: &[u8],
        data: impl Into<Vec<u8>>,
        compression: u8,
        item_type: ItemType,
    ) {
        self.add_item_hash(
            Sha256::digest(old_bytes).into(),
            data,
            compression,
            item_type,
        );
    }

    pub fn add_item_hash(
        &self,
        hash: [u8; 32],
        data: impl Into<Vec<u8>>,
        compression: u8,
        item_type: ItemType,
    ) {
        self.items.insert(
            CachedItemKey {
                hash,
                item_type,
            },
            CachedItem {
                compression,
                data: data.into(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_separates_payloads_with_the_same_input_by_item_type() {
        let cache = Cache {
            items: DashMap::new(),
        };
        let input = b"input";
        let hash = Sha256::digest(input).into();
        cache.add_item(input, b"generic".as_slice(), 1, ItemType::Generic);
        cache.add_item_hash(hash, b"image".as_slice(), 2, ItemType::Image);

        assert_eq!(
            cache.with_item(&hash, ItemType::Generic, |item| (
                item.compression,
                item.data.clone()
            )),
            Some((1, b"generic".to_vec()))
        );
        assert_eq!(
            cache.with_item(&hash, ItemType::Image, |item| (
                item.compression,
                item.data.clone()
            )),
            Some((2, b"image".to_vec()))
        );
        assert_eq!(cache.with_item(&hash, ItemType::Sound, |_| ()), None);
    }
}
