//! The language packs a page has, in memory: the files of the packs it
//! fetched from the release its index pins (ki-osk's `lang.lock`), each
//! checked against that index before it is kept, at the paths an install
//! tree has them (`predict/en.fst`, `layouts/us.json`).
//!
//! A browser has no files to read: the page fetches each pack's asset
//! (its files in one gzipped archive, as the release serves them, from
//! its own origin) and hands it here.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use osk_data::pack::{self, Index, kind};
use serde::Serialize;

/// The most a release's licence notices may hold, decompressed.
const NOTICES_LIMIT: u64 = 16 << 20;

/// The packs' files, by their paths in an install tree.
#[derive(Clone)]
pub struct Tree {
    index: Index,
    files: BTreeMap<String, Arc<[u8]>>,
}

/// An asset to fetch, a pack's archive or the licence notices: its name,
/// and its size as served.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fetch {
    /// The asset, after the address the release is served from.
    pub asset: String,
    /// Its size as served.
    pub size: u64,
}

/// A pack of the release, as a page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackInfo {
    /// Its id (`de`, `zh-Hans`).
    pub id: String,
    /// Its name (`German`).
    pub name: String,
    /// The layouts it brings, by id.
    pub layouts: Vec<String>,
    /// Whether it predicts words (a lexicon).
    pub predicts: bool,
    /// What fetching it costs, as served.
    pub download: u64,
    /// Its licences, by name.
    pub licences: Vec<String>,
    /// Whether every file of it is here.
    pub installed: bool,
}

impl Tree {
    /// An empty tree, for the release `index_json` names.
    ///
    /// # Errors
    /// When the index does not read.
    pub fn new(index_json: &str) -> Result<Self, String> {
        let index = Index::parse(index_json).map_err(|e| format!("the release's index: {e}"))?;
        Ok(Self {
            index,
            files: BTreeMap::new(),
        })
    }

    /// The release this tree's packs are of.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.index.version
    }

    /// What fetching the packs `ids` takes: the archive of each that is
    /// not all here, once, and the release's licence notices, which travel
    /// with them.
    ///
    /// # Errors
    /// When the index has no pack of one of `ids`, or serves none of it.
    pub fn fetches(&self, ids: &[String]) -> Result<Vec<Fetch>, String> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for id in ids {
            let manifest = self
                .index
                .pack(id)
                .ok_or_else(|| format!("the release has no pack {id}"))?;
            let d = self
                .index
                .assets
                .get(id)
                .ok_or_else(|| format!("the release serves no pack {id}"))?;
            let here = manifest
                .components
                .iter()
                .all(|c| self.files.contains_key(&c.path));
            if !here && seen.insert(d.asset.clone()) {
                out.push(Fetch {
                    asset: d.asset.clone(),
                    size: d.size,
                });
            }
        }
        if !self.files.contains_key(pack::NOTICES_PATH) {
            out.push(Fetch {
                asset: self.index.notices.asset.clone(),
                size: self.index.notices.size,
            });
        }
        Ok(out)
    }

    /// Keep the asset `asset`, fetched: the files of the pack it is the
    /// archive of, once its bytes are the asset the index names and each
    /// file it holds the one the pack's manifest names (size and sha256 as
    /// served, then as decompressed); or the licence notices. Returns the
    /// pack's id, or the notices' path.
    ///
    /// # Errors
    /// When the release serves no such asset, or `bytes` are not it.
    pub fn add(&mut self, asset: &str, bytes: &[u8]) -> Result<String, String> {
        if asset == self.index.notices.asset {
            let text = self
                .index
                .notices
                .open(bytes, NOTICES_LIMIT)
                .map_err(|e| e.to_string())?;
            self.files
                .insert(pack::NOTICES_PATH.to_string(), Arc::from(text));
            return Ok(pack::NOTICES_PATH.to_string());
        }
        let (id, download) = self
            .index
            .assets
            .iter()
            .find(|(_, d)| d.asset == asset)
            .ok_or_else(|| format!("{asset} is no asset of release {}", self.index.version))?;
        let manifest = self
            .index
            .pack(id)
            .ok_or_else(|| format!("release {} has no pack {id}", self.index.version))?;
        let files = download
            .open_pack(bytes, manifest)
            .map_err(|e| e.to_string())?;
        for (path, file) in files {
            self.files.insert(path, Arc::from(file));
        }
        Ok(id.clone())
    }

    /// The file at `path`, when it is here.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<Arc<[u8]>> {
        self.files.get(path).cloned()
    }

    /// The text of the file at `path`, when it is here and UTF-8.
    #[must_use]
    pub fn text(&self, path: &str) -> Option<String> {
        self.files
            .get(path)
            .and_then(|b| std::str::from_utf8(b).ok())
            .map(str::to_string)
    }

    /// The layouts here, as their files hold them.
    pub fn layouts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files.iter().filter_map(|(path, bytes)| {
            let id = path.strip_prefix("layouts/")?.strip_suffix(".json")?;
            Some((id, std::str::from_utf8(bytes).ok()?))
        })
    }

    /// Every pack of the release, and whether it is here.
    #[must_use]
    pub fn packs(&self) -> Vec<PackInfo> {
        self.index
            .packs
            .iter()
            .map(|m| PackInfo {
                id: m.id.clone(),
                name: m.name.clone(),
                layouts: m
                    .components_of(kind::LAYOUT)
                    .filter_map(|c| c.path.strip_prefix("layouts/")?.strip_suffix(".json"))
                    .map(str::to_string)
                    .collect(),
                predicts: m.components_of(kind::LEXICON).next().is_some(),
                download: self.index.assets.get(&m.id).map_or(0, |d| d.size),
                licences: m.licenses.iter().map(|l| l.name.clone()).collect(),
                installed: m
                    .components
                    .iter()
                    .all(|c| self.files.contains_key(&c.path)),
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    /// The packs ki-osk fetched (`make fetch-lang`).
    pub(crate) fn lang() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ki-osk/lang")
    }

    /// The release's index, its packs' archives made here from ki-osk's
    /// packs as the release makes them (`pack::pack_archive`), and their
    /// sizes and sums put right: gzip is not byte-stable across encoders.
    pub(crate) fn served(ids: &[&str]) -> (String, BTreeMap<String, Vec<u8>>) {
        let lock =
            std::fs::read_to_string(lang().join("../lang.lock")).expect("ki-osk's lang.lock");
        let mut index = Index::parse(&lock).unwrap();
        let mut assets = BTreeMap::new();
        for id in ids {
            let files: Vec<(String, Vec<u8>)> = index
                .pack(id)
                .unwrap()
                .components
                .iter()
                .map(|c| (c.path.clone(), std::fs::read(lang().join(&c.path)).unwrap()))
                .collect();
            let files: Vec<(&str, &[u8])> = files
                .iter()
                .map(|(p, b)| (p.as_str(), b.as_slice()))
                .collect();
            let archive = pack::pack_archive(&files).unwrap();
            let d = index.assets.get_mut(*id).unwrap();
            d.size = archive.len() as u64;
            d.sha256 = pack::sha256_hex(&archive);
            assets.insert(d.asset.clone(), archive);
        }
        let notices = std::fs::read(lang().join(pack::NOTICES_PATH)).unwrap();
        index.notices.size = notices.len() as u64;
        index.notices.sha256 = pack::sha256_hex(&notices);
        assets.insert(index.notices.asset.clone(), notices);
        (index.to_json().unwrap(), assets)
    }

    /// A tree with packs `ids`, fetched as a page fetches them.
    pub(crate) fn tree(ids: &[&str]) -> Tree {
        let (json, assets) = served(ids);
        let mut tree = Tree::new(&json).unwrap();
        let wanted: Vec<String> = ids.iter().map(ToString::to_string).collect();
        for f in tree.fetches(&wanted).unwrap() {
            tree.add(&f.asset, &assets[&f.asset]).unwrap();
        }
        tree
    }

    #[test]
    fn a_pack_is_here_once_each_file_is_the_one_the_index_names() {
        let (json, assets) = served(&["th"]);
        let mut tree = Tree::new(&json).unwrap();
        let wanted = vec!["th".to_string()];
        let fetches = tree.fetches(&wanted).unwrap();
        assert!(
            fetches.iter().any(|f| f.asset == "pack.th.tar.gz"),
            "{fetches:?}"
        );
        // A file that is not the one named: refused, nothing kept.
        let asset = &fetches[0].asset;
        let mut wrong = assets[asset].clone();
        wrong.push(0);
        assert!(tree.add(asset, &wrong).is_err());
        assert!(tree.add("nonsense.gz", b"x").is_err());
        assert!(
            !tree
                .packs()
                .iter()
                .find(|p| p.id == "th")
                .unwrap()
                .installed
        );
        for f in &fetches {
            tree.add(&f.asset, &assets[&f.asset]).unwrap();
        }
        let th = tree.packs().into_iter().find(|p| p.id == "th").unwrap();
        assert!(
            th.installed && th.predicts && th.layouts == ["th"],
            "{th:?}"
        );
        assert!(tree.text("NOTICES.md").is_some());
        assert_eq!(tree.layouts().map(|(id, _)| id).collect::<Vec<_>>(), ["th"]);
        // What is here is not fetched again.
        assert_eq!(tree.fetches(&wanted).unwrap(), Vec::<Fetch>::new());
    }
}
