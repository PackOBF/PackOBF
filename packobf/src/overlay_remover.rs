use crate::resource_pack::files::pack_mcmeta::{
    FormatRange, OverlayEntry, PackMcmeta, PackVersion,
};
use crate::version::MinecraftVersion;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

/// Flattens the overlays selected for the target pack format into base paths.
/// The last matching overlay in the metadata wins for each path. The most
/// specific declared directory owns a file when overlay directories nest.
///
/// The caller removes overlay declarations from the parsed metadata afterward.
/// Entry order is unspecified after flattening.
pub fn resolve_overlays(entries: &mut Vec<(String, Vec<u8>)>, target_version: MinecraftVersion) {
    let Some(overlays) = entries
        .iter()
        .rev()
        .filter(|(path, _)| path == "pack.mcmeta")
        .find_map(|(_, bytes)| serde_json::from_slice::<PackMcmeta>(bytes).ok())
        .and_then(|mcmeta| mcmeta.overlays)
        .and_then(|overlays| overlays.entries)
        .filter(|overlays| !overlays.is_empty())
    else {
        return;
    };

    let priorities = overlay_priorities(&overlays, target_version as i32);

    let mut resolved: HashMap<String, (usize, Vec<u8>)> = HashMap::with_capacity(entries.len());
    for (path, bytes) in entries.drain(..) {
        let overlay = path.match_indices('/').rev().find_map(|(index, _)| {
            priorities
                .get(&path[..index])
                .map(|priority| (&path[index + 1..], *priority))
        });
        let (path, priority) = match overlay {
            Some(("pack.mcmeta", _) | (_, None)) => continue,
            Some((path, Some(priority))) => (path.to_owned(), priority),
            None => (path, 0),
        };

        match resolved.entry(path) {
            Entry::Occupied(mut entry) if priority >= entry.get().0 => {
                entry.insert((priority, bytes));
            }
            Entry::Vacant(entry) => {
                entry.insert((priority, bytes));
            }
            Entry::Occupied(_) => {}
        }
    }

    entries.extend(resolved.into_iter().map(|(path, (_, bytes))| (path, bytes)));
}

/// Every overlay directory with the priority it has for `target_major`
/// (`None` when inactive). Later entries win; base files have priority 0.
pub(crate) fn overlay_priorities(overlays: &[OverlayEntry], target_major: i32) -> HashMap<&str, Option<usize>> {
    let mut priorities = HashMap::new();
    for (index, overlay) in overlays.iter().enumerate() {
        let priority = priorities.entry(overlay.directory.as_str()).or_insert(None);
        if entry_matches(overlay, target_major) {
            *priority = Some(index + 1);
        }
    }
    priorities
}

const fn version(version: &PackVersion) -> (i32, i32) {
    match version {
        PackVersion::Integer(major) => (*major, 0),
        PackVersion::Decimal([major, minor]) => (*major, *minor),
    }
}

pub(crate) fn entry_matches(entry: &OverlayEntry, target_major: i32) -> bool {
    // Targets select a major format. Overlay bounds can also specify a minor.
    let target = (target_major, 0);
    if let Some(formats) = &entry.formats {
        return match formats {
            FormatRange::Int(exact) => target == (*exact, 0),
            FormatRange::List([min, max]) => (*min, 0) <= target && target <= (*max, 0),
            FormatRange::Object {
                min_inclusive,
                max_inclusive,
                ..
            } => version(min_inclusive) <= target && target <= version(max_inclusive),
        };
    }

    entry
        .min_format
        .as_ref()
        .is_none_or(|min| version(min) <= target)
        && entry
            .max_format
            .as_ref()
            .is_none_or(|max| target <= version(max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_matches_checks_inclusive_format_bounds() -> Result<(), serde_json::Error> {
        let cases = [
            (
                r#"{"directory":"overlay","formats":55}"#,
                [false, true, false],
            ),
            (
                r#"{"directory":"overlay","formats":[54,55]}"#,
                [true, true, false],
            ),
            (
                r#"{"directory":"overlay","formats":{"min_inclusive":[54,1],"max_inclusive":[56,0]}}"#,
                [false, true, true],
            ),
            (
                r#"{"directory":"overlay","min_format":[54,1],"max_format":55}"#,
                [false, true, false],
            ),
            (
                r#"{"directory":"overlay","max_format":55}"#,
                [true, true, false],
            ),
        ];

        for (json, expected) in cases {
            let entry = serde_json::from_str(json)?;
            assert_eq!(
                [54, 55, 56].map(|format| entry_matches(&entry, format)),
                expected,
                "{json}"
            );
        }
        Ok(())
    }

    #[test]
    fn overlay_priorities_keep_the_last_matching_occurrence() -> Result<(), serde_json::Error> {
        let overlays: Vec<OverlayEntry> = serde_json::from_str(
            r#"[
            {"directory":"shared","formats":55},
            {"directory":"inactive","formats":54},
            {"directory":"shared","formats":55},
            {"directory":"shared","formats":54}
        ]"#,
        )?;

        assert_eq!(
            overlay_priorities(&overlays, 55),
            HashMap::from([("shared", Some(3)), ("inactive", None)])
        );
        Ok(())
    }

    #[test]
    fn resolve_overlays_uses_metadata_order_and_drops_inactive_entries() {
        let target = MinecraftVersion::V1_21_5;
        let active = target as i32;
        let metadata = serde_json::json!({"overlays":{"entries":[
            {"directory":"first","formats":active},
            {"directory":"inactive","formats":active + 1},
            {"directory":"last","formats":active}
        ]}})
        .to_string();
        let mut entries = vec![
            ("pack.mcmeta".to_owned(), metadata.as_bytes().to_vec()),
            ("last/assets/demo/file".to_owned(), vec![3]),
            ("assets/demo/file".to_owned(), vec![0]),
            ("first/assets/demo/file".to_owned(), vec![1]),
            ("inactive/assets/demo/other".to_owned(), vec![2]),
            ("last/pack.mcmeta".to_owned(), b"{}".to_vec()),
            ("pack.png".to_owned(), vec![4]),
        ];

        resolve_overlays(&mut entries, target);

        entries.sort();
        assert_eq!(
            entries,
            [
                ("assets/demo/file".to_owned(), vec![3]),
                ("pack.mcmeta".to_owned(), metadata.into_bytes()),
                ("pack.png".to_owned(), vec![4]),
            ]
        );
    }
}
