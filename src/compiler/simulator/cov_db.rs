//! `$set_coverage_db_name` and `$load_coverage_db` (IEEE 1800-2023 §19.9).
//!
//! The results file holds the hits of every covergroup instance in its
//! `covergroup_data` member (zstd over bincode, in hexadecimal), next to the
//! counts meant for people. Loading a file keeps them apart from this run's
//! instances: they count toward type coverage only. An instance of this run
//! and the loaded instance created at the same place in the order of its type
//! are the same instance of the design, so their hits add up.
use super::*;
use std::borrow::Cow;

/// The member of the results file that holds the hits.
const MEMBER: &str = "\"covergroup_data\": \"";

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct CovDb {
    /// `$set_coverage_db_name`.
    name: Option<String>,
    /// The instances of the loaded files, in creation order.
    loaded: Vec<CovergroupInstance>,
}

impl CovDb {
    pub(super) fn is_loaded(&self) -> bool {
        !self.loaded.is_empty()
    }
}

/// Add the hits of `from` to `to`.
fn add_hits(to: &mut CovergroupInstance, from: &CovergroupInstance) {
    fn add<K: Clone + Eq + std::hash::Hash>(to: &mut HashMap<K, u64>, from: &HashMap<K, u64>) {
        for (k, n) in from {
            let c = to.entry(k.clone()).or_insert(0);
            *c = c.saturating_add(*n);
        }
    }
    for (name, hits) in &from.point_hits {
        add(to.point_hits.entry(name.clone()).or_default(), hits);
    }
    for (name, hits) in &from.cross_hits {
        add(to.cross_hits.entry(name.clone()).or_default(), hits);
    }
    add(&mut to.cross_bin_hits, &from.cross_bin_hits);
    add(&mut to.bin_hits, &from.bin_hits);
    to.sample_count = to.sample_count.saturating_add(from.sample_count);
}

/// `loaded` added to `live`, instance by instance.
fn accumulate<'a>(
    live: impl Iterator<Item = &'a CovergroupInstance>,
    loaded: impl Iterator<Item = &'a CovergroupInstance>,
) -> Vec<Cow<'a, CovergroupInstance>> {
    let mut out: Vec<Cow<'a, CovergroupInstance>> = live.map(Cow::Borrowed).collect();
    for (i, from) in loaded.enumerate() {
        match out.get_mut(i) {
            Some(to) => add_hits(to.to_mut(), from),
            None => out.push(Cow::Borrowed(from)),
        }
    }
    out
}

fn encode(insts: &[CovergroupInstance]) -> Result<String, String> {
    let bytes = bincode::serde::encode_to_vec(
        (super::checkpoint::build_id(), insts),
        xezim_core::xez_bincode_config(),
    )
    .map_err(|e| e.to_string())?;
    let packed = zstd::encode_all(bytes.as_slice(), 3).map_err(|e| e.to_string())?;
    Ok(packed.iter().map(|b| format!("{b:02x}")).collect())
}

fn decode(json: &str) -> Result<Vec<CovergroupInstance>, String> {
    let (_, rest) = json
        .split_once(MEMBER)
        .ok_or("it is not a coverage database with covergroup data")?;
    let (hex, _) = rest.split_once('"').ok_or("it is cut short")?;
    let damaged = || "its covergroup data is damaged".to_string();
    let packed = hex
        .as_bytes()
        .chunks(2)
        .map(|d| {
            std::str::from_utf8(d)
                .ok()
                .and_then(|d| u8::from_str_radix(d, 16).ok())
        })
        .collect::<Option<Vec<u8>>>()
        .ok_or_else(damaged)?;
    let bytes = zstd::decode_all(packed.as_slice()).map_err(|_| damaged())?;
    let config = xezim_core::xez_bincode_decode_config();
    // The build first: another build may lay the rest out differently.
    let (build, used): (String, usize) =
        bincode::serde::decode_from_slice(&bytes, config).map_err(|_| damaged())?;
    if build != super::checkpoint::build_id() {
        return Err(format!("another build of xezim wrote it ({build})"));
    }
    bincode::serde::decode_from_slice(&bytes[used..], config)
        .map(|(v, _)| v)
        .map_err(|_| damaged())
}

impl Simulator {
    /// The results file: the name the design set, else the run's.
    pub(super) fn cov_db_path(&self) -> std::path::PathBuf {
        match &self.cov_db.name {
            Some(name) => name.into(),
            None => code_cov::coverage_db_path(),
        }
    }

    /// The tasks, also called as functions: whether the call succeeded.
    pub(super) fn cov_db_call(&mut self, name: &str, args: &[Expression]) -> bool {
        if name == "$load_coverage_db" {
            self.cov_db_load(args)
        } else {
            self.cov_db_set_name(args)
        }
    }

    fn cov_db_set_name(&mut self, args: &[Expression]) -> bool {
        let name = args
            .first()
            .map(|a| self.system_string_arg(a))
            .unwrap_or_default();
        if name.is_empty() {
            self.emit_severity_text("Error", "$set_coverage_db_name: a file name is required");
            return false;
        }
        self.cov_db.name = Some(name);
        true
    }

    fn cov_db_load(&mut self, args: &[Expression]) -> bool {
        let name = args
            .first()
            .map(|a| self.system_string_arg(a))
            .unwrap_or_default();
        let read = std::fs::read_to_string(&name)
            .map_err(|e| e.to_string())
            .and_then(|json| decode(&json));
        match read {
            Ok(insts) => {
                // Hits of a covergroup type this design lacks count nowhere.
                let known: Vec<CovergroupInstance> = insts
                    .into_iter()
                    .filter(|i| self.module.covergroups.contains_key(&i.cg_name))
                    .collect();
                let mut types: Vec<&str> = self
                    .cov_db
                    .loaded
                    .iter()
                    .chain(&known)
                    .map(|i| i.cg_name.as_str())
                    .collect();
                types.sort_unstable();
                types.dedup();
                let of = |v: &'_ [CovergroupInstance], ty: &str| -> Vec<CovergroupInstance> {
                    v.iter().filter(|i| i.cg_name == ty).cloned().collect()
                };
                let all = types
                    .iter()
                    .flat_map(|ty| {
                        let (old, new) = (of(&self.cov_db.loaded, ty), of(&known, ty));
                        accumulate(old.iter(), new.iter())
                            .into_iter()
                            .map(Cow::into_owned)
                            .collect::<Vec<_>>()
                    })
                    .collect();
                self.cov_db.loaded = all;
                true
            }
            Err(e) => {
                self.emit_severity_text(
                    "Error",
                    &format!("$load_coverage_db: cannot load '{name}': {e}"),
                );
                false
            }
        }
    }

    /// The instances of a covergroup type that type coverage is computed
    /// over: the live ones, with the loaded hits added.
    pub(super) fn cg_type_instances(&self, cg_name: &str) -> Vec<Cow<'_, CovergroupInstance>> {
        accumulate(
            self.cg_heap
                .iter()
                .flatten()
                .filter(|i| i.cg_name == cg_name),
            self.cov_db.loaded.iter().filter(|i| i.cg_name == cg_name),
        )
    }

    /// The covergroup types with an instance, live or loaded.
    pub(super) fn cg_type_names(&self) -> std::collections::BTreeSet<String> {
        self.cg_heap
            .iter()
            .flatten()
            .chain(&self.cov_db.loaded)
            .map(|i| i.cg_name.clone())
            .collect()
    }

    /// The `covergroup_data` member of the results file, `None` without
    /// covergroups.
    pub(super) fn cov_db_member(&self) -> Option<String> {
        let insts: Vec<CovergroupInstance> = self
            .cg_type_names()
            .iter()
            .flat_map(|n| self.cg_type_instances(n))
            .map(|i| CovergroupInstance {
                // Of this run only: the object, the actuals of `ref` formals
                // and the transitions under way.
                owner: None,
                ctor_refs: Vec::new(),
                trans_pos: HashMap::default(),
                ..i.into_owned()
            })
            .collect();
        if insts.is_empty() {
            return None;
        }
        match encode(&insts) {
            Ok(hex) => Some(format!("  {MEMBER}{hex}\"")),
            Err(e) => {
                eprintln!("[COV] warning: no covergroup data in the results file: {e}");
                None
            }
        }
    }
}
