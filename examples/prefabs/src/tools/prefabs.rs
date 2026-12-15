use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Result, anyhow};
use insim::{core::object::ObjectCoordinate, insim::ObjectInfo};

#[derive(Debug)]
pub struct Prefabs {
    pub dir: PathBuf,
    pub entries: Vec<PrefabEntry>,
}

#[derive(Debug, Clone)]
pub struct PrefabEntry {
    pub name: String,
    pub path: PathBuf,
}

impl Prefabs {
    pub fn load(dir: PathBuf) -> Result<Self> {
        if !dir.exists() {
            fs::create_dir_all(&dir)
                .map_err(|e| anyhow!("failed to create directory '{}': {e}", dir.display()))?;
            return Ok(Self {
                dir,
                entries: Vec::new(),
            });
        }

        let mut entries: Vec<PrefabEntry> = fs::read_dir(&dir)
            .map_err(|e| anyhow!("failed to read directory '{}': {e}", dir.display()))?
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let path = entry.path();
                if path.extension()?.to_str()? != "yaml" {
                    return None;
                }
                let stem = path.file_stem()?.to_str()?.to_string();
                let name = stem.replace('_', " ");
                Some(PrefabEntry { name, path })
            })
            .collect();

        entries.sort_by(|a, b| a.name.cmp(&b.name));

        Ok(Self { dir, entries })
    }

    pub fn load_prefab(&self, idx: usize) -> Result<Prefab> {
        let entry = self
            .entries
            .get(idx)
            .ok_or_else(|| anyhow!("prefab index {idx} out of range"))?;

        let raw = fs::read_to_string(&entry.path)
            .map_err(|e| anyhow!("failed to read '{}': {e}", entry.path.display()))?;

        let objects: Vec<ObjectInfo> = serde_norway::from_str(&raw)
            .map_err(|e| anyhow!("failed to parse '{}': {e}", entry.path.display()))?;

        Ok(Prefab { objects })
    }

    pub fn add_and_save_selection(
        &mut self,
        name: &str,
        selection: &[ObjectInfo],
    ) -> Result<String> {
        if selection.is_empty() {
            return Err(anyhow!("cannot save prefab: selection is empty"));
        }

        let name = if name.trim().is_empty() {
            "prefab"
        } else {
            name.trim()
        };

        let safe = to_safe_filename(name);
        let path = unique_path(&self.dir, &safe);

        let relative = to_relative(selection);
        let yaml = serde_norway::to_string(&relative)
            .map_err(|e| anyhow!("failed to serialize prefab yaml: {e}"))?;
        fs::write(&path, yaml).map_err(|e| anyhow!("failed to write '{}': {e}", path.display()))?;

        let display_name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(name)
            .replace('_', " ");

        self.entries.push(PrefabEntry {
            name: display_name.clone(),
            path,
        });
        self.entries.sort_by(|a, b| a.name.cmp(&b.name));

        Ok(display_name)
    }
}

#[derive(Debug, Clone)]
pub struct Prefab {
    pub objects: Vec<ObjectInfo>,
}

impl Prefab {
    /// Place the prefab centred in XY on `anchor`, with its lowest Z resting on `anchor.z`.
    pub fn place_at_anchor(&self, anchor: ObjectCoordinate) -> Vec<ObjectInfo> {
        if self.objects.is_empty() {
            return Vec::new();
        }

        let (mut min_x, mut max_x) = (i32::MAX, i32::MIN);
        let (mut min_y, mut max_y) = (i32::MAX, i32::MIN);
        let mut min_z = i32::MAX;
        for obj in &self.objects {
            let p = obj.position();
            min_x = min_x.min(i32::from(p.x));
            max_x = max_x.max(i32::from(p.x));
            min_y = min_y.min(i32::from(p.y));
            max_y = max_y.max(i32::from(p.y));
            min_z = min_z.min(i32::from(p.z));
        }
        let center_x = (min_x + max_x) / 2;
        let center_y = (min_y + max_y) / 2;

        self.objects
            .iter()
            .cloned()
            .map(|mut obj| {
                let was_floating = obj.floating().unwrap_or(false);
                let new_z = {
                    let pos = obj.position_mut();
                    pos.x = crate::clamp_i16(i32::from(anchor.x) + i32::from(pos.x) - center_x);
                    pos.y = crate::clamp_i16(i32::from(anchor.y) + i32::from(pos.y) - center_y);
                    let z = crate::clamp_u8(i32::from(anchor.z) + i32::from(pos.z) - min_z);
                    pos.z = z;
                    z
                };
                if let Some(f) = obj.floating_mut() {
                    *f = was_floating || new_z > 0;
                }
                obj
            })
            .collect()
    }
}

fn to_safe_filename(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    s.trim_matches('_').to_string()
}

fn unique_path(dir: &Path, stem: &str) -> PathBuf {
    let path = dir.join(format!("{stem}.yaml"));
    if !path.exists() {
        return path;
    }
    let mut n = 2_u32;
    loop {
        let path = dir.join(format!("{stem}-{n}.yaml"));
        if !path.exists() {
            return path;
        }
        n = n.saturating_add(1);
    }
}

pub fn to_relative(selection: &[ObjectInfo]) -> Vec<ObjectInfo> {
    if selection.is_empty() {
        return Vec::new();
    }

    let anchor = *selection[0].position();
    let min_z = selection
        .iter()
        .map(|obj| obj.position().z)
        .min()
        .unwrap_or(0);

    selection
        .iter()
        .cloned()
        .map(|mut obj| {
            let pos = obj.position_mut();
            pos.x = crate::clamp_i16(i32::from(pos.x) - i32::from(anchor.x));
            pos.y = crate::clamp_i16(i32::from(pos.y) - i32::from(anchor.y));
            pos.z = (i32::from(pos.z) - i32::from(min_z)) as u8;
            obj
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_prefabs_all_deserialize() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("prefabs");
        let prefabs = Prefabs::load(dir).unwrap();
        assert!(!prefabs.entries.is_empty());
        for idx in 0..prefabs.entries.len() {
            let prefab = prefabs
                .load_prefab(idx)
                .unwrap_or_else(|e| panic!("failed to load {}: {e}", prefabs.entries[idx].name));
            assert!(!prefab.objects.is_empty());
        }
    }
}
