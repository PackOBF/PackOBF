use crate::minecraft::builtin_files;
use crate::resource_pack::identifier::Identifier;
use arc_swap::ArcSwap;
use crossbeam::queue::SegQueue;
use dashmap::DashMap;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

#[derive(Debug, Clone, Copy)]
pub enum IdCategory {
    Model,
    Texture,
    Sound,
}

pub static GLOBAL_MAPPING: LazyLock<ArcSwap<Mapping>> =
    LazyLock::new(|| ArcSwap::from_pointee(Mapping::default()));

#[derive(Clone, Debug, Default)]
pub struct Mapping {
    pub model_mappings: HashMap<String, String>,
    pub texture_mappings: TextureMappings,
    pub sound_mappings: HashMap<String, String>,
    pub overlay_mappings: HashMap<String, String>,
    pub font_textures: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct TextureMappings {
    /// Maps original texture IDs to their relocated files, without extensions.
    pub assets_mapping: HashMap<Identifier, Identifier>,
    /// Maps texture references, including atlas sprite aliases, to their new IDs.
    pub refenrence_mappings: HashMap<String, String>,
}

impl TextureMappings {
    pub(crate) fn asset_identifier<'a>(&'a self, identifier: &'a Identifier) -> &'a Identifier {
        self.assets_mapping.get(identifier).unwrap_or(identifier)
    }
}

impl Mapping {
    /// Resolves an identifier in its resource category, returning it unchanged
    /// when the pack has no mapping for it.
    pub fn apply_mapping(&self, id: &str, category: IdCategory) -> String {
        let mappings = match category {
            IdCategory::Model => &self.model_mappings,
            IdCategory::Texture => &self.texture_mappings.refenrence_mappings,
            IdCategory::Sound => &self.sound_mappings,
        };
        mappings.get(id).cloned().unwrap_or_else(|| id.to_owned())
    }
}

pub fn set_mappings(m: Mapping) {
    GLOBAL_MAPPING.store(Arc::new(m));
}

pub fn get_mappings() -> Arc<Mapping> {
    GLOBAL_MAPPING.load_full()
}

pub static GLOBAL_ID_USAGE_COUNTER: LazyLock<ArcSwap<IdUsageCounter>> =
    LazyLock::new(|| ArcSwap::from_pointee(IdUsageCounter::default()));

#[derive(Debug, Default)]
pub struct IdUsageCounter {
    pub model_counter: DashMap<Identifier, AtomicUsize>,
    pub texture_counter: DashMap<Identifier, AtomicUsize>,
    pub sound_counter: DashMap<Identifier, AtomicUsize>,
    pub font_textures: SegQueue<String>,
}

impl IdUsageCounter {
    /// Records a reference if it is absent from the bundled lists of builtin
    /// resources. The same identifier can have a separate count per category.
    pub fn increment_counter(&self, id: Identifier, category: IdCategory) {
        match category {
            IdCategory::Model => {
                if !builtin_files::is_in_models(&id.to_string()) {
                    self.model_counter
                        .entry(id)
                        .or_insert_with(|| AtomicUsize::new(0))
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
            IdCategory::Texture => {
                if !builtin_files::is_in_textures(&id.to_string()) {
                    self.texture_counter
                        .entry(id)
                        .or_insert_with(|| AtomicUsize::new(0))
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
            IdCategory::Sound => {
                if !builtin_files::is_in_sounds(&id.to_string()) {
                    self.sound_counter
                        .entry(id)
                        .or_insert_with(|| AtomicUsize::new(0))
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    pub fn get_usage_count(&self, id: &Identifier, category: IdCategory) -> usize {
        match category {
            IdCategory::Model => self
                .model_counter
                .get(id)
                .map_or(0, |counter| counter.load(Ordering::Relaxed)),
            IdCategory::Texture => self
                .texture_counter
                .get(id)
                .map_or(0, |counter| counter.load(Ordering::Relaxed)),
            IdCategory::Sound => self
                .sound_counter
                .get(id)
                .map_or(0, |counter| counter.load(Ordering::Relaxed)),
        }
    }
}

pub fn set_id_usage_counter(c: IdUsageCounter) {
    GLOBAL_ID_USAGE_COUNTER.store(Arc::new(c));
}

pub fn get_id_usage_counter() -> Arc<IdUsageCounter> {
    GLOBAL_ID_USAGE_COUNTER.load_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_mapping_uses_the_resource_category() {
        let id = "demo:shared";
        let mut mapping = Mapping::default();
        mapping.model_mappings.insert(id.into(), "_:model".into());
        mapping
            .texture_mappings
            .refenrence_mappings
            .insert(id.into(), "_:sprite".into());
        mapping.sound_mappings.insert(id.into(), "_:sound".into());

        for (category, expected) in [
            (IdCategory::Model, "_:model"),
            (IdCategory::Texture, "_:sprite"),
            (IdCategory::Sound, "_:sound"),
        ] {
            assert_eq!(mapping.apply_mapping(id, category), expected);
            assert_eq!(
                mapping.apply_mapping("demo:missing", category),
                "demo:missing"
            );
        }
    }

    #[test]
    fn texture_file_mapping_is_independent_of_sprite_references() {
        let original = Identifier::parse("demo:block/sign");
        let relocated = Identifier::parse("_:./a");
        let unchanged = Identifier::parse("demo:block/other");
        let mut mapping = Mapping::default();
        mapping
            .texture_mappings
            .assets_mapping
            .insert(original.clone(), relocated.clone());
        mapping
            .texture_mappings
            .refenrence_mappings
            .insert(original.to_string(), "_:_/a".into());

        assert_eq!(
            mapping.texture_mappings.asset_identifier(&original),
            &relocated
        );
        assert_eq!(
            mapping.texture_mappings.asset_identifier(&unchanged),
            &unchanged
        );
        assert_eq!(
            mapping.apply_mapping(&original.to_string(), IdCategory::Texture),
            "_:_/a"
        );
    }

    #[test]
    fn usage_counter_counts_custom_references_and_skips_builtin_models() {
        let counter = IdUsageCounter::default();
        let custom = Identifier::parse("demo:model");
        let builtin = Identifier::parse("builtin/generated");
        counter.increment_counter(custom.clone(), IdCategory::Model);
        counter.increment_counter(custom.clone(), IdCategory::Model);
        counter.increment_counter(custom.clone(), IdCategory::Sound);
        counter.increment_counter(builtin.clone(), IdCategory::Model);

        assert_eq!(counter.get_usage_count(&custom, IdCategory::Model), 2);
        assert_eq!(counter.get_usage_count(&custom, IdCategory::Sound), 1);
        assert_eq!(counter.get_usage_count(&custom, IdCategory::Texture), 0);
        assert_eq!(counter.get_usage_count(&builtin, IdCategory::Model), 0);
    }
}
