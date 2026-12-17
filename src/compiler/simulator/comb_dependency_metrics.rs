//! Construction-only diagnostics behind the existing XEZIM_COMPILE_PHASES seam.
//! Counts saturate (and flag saturation); they never change graph admission.
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::mem::size_of;

macro_rules! counters {
    ($($name:ident),* $(,)?) => {
        #[derive(Default)]
        pub(crate) struct Counts { $(pub(crate) $name: u64,)* }
        impl Counts {
            fn check_saturation(&mut self) { if false $(|| self.$name == u64::MAX)* { self.counter_saturated = 1; } }
            fn emit(&self) { $(eprintln!("[COMPILE-PHASE]   static-counter {}={}", stringify!($name), self.$name);)* }
        }
    }
}
counters!(
    executable_entries,
    emitted_entries,
    permutation_valid,
    counter_saturated,
    read_occurrences,
    write_occurrences,
    read_whole,
    read_fixed,
    read_sid_range,
    read_unknown,
    write_whole,
    write_fixed,
    write_sid_range,
    write_unknown,
    analysis_instructions,
    analysis_metadata_tests,
    normalization_work,
    normalized_access_records,
    raw_access_records_peak,
    single_writer_sid_references,
    single_writer_self_exclusions,
    single_writer_partial_refinements,
    single_writer_conservative_relations,
    index_partition_visits,
    index_comparisons,
    index_record_writes,
    index_build_work,
    writer_map_insertion_probes,
    writer_map_hashes,
    writer_map_equalities,
    map_hashes,
    map_equalities,
    writer_map_visits,
    populated_sid_range_work,
    intersection_probes,
    distinct_query_requests,
    query_matches,
    direct_matches,
    sid_range_matches,
    raw_matches,
    dedup_work,
    distinct_predecessors,
    self_exclusions,
    self_exclusion_tests,
    graph_nodes,
    graph_edges,
    logical_nonself_relations,
    group_key_work,
    join_nodes,
    stored_records_peak,
    allocation_bytes_peak_estimate,
);

pub(crate) fn add(slot: &mut u64, n: u64) {
    *slot = slot.saturating_add(n);
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Usage {
    pub records: u64,
    pub bytes: u64,
}
impl Usage {
    pub fn buffer<T>(v: &Vec<T>) -> Self {
        Self {
            records: v.len() as u64,
            bytes: (v.capacity() as u64).saturating_mul(size_of::<T>() as u64),
        }
    }
    pub fn vector<T>(v: &Vec<T>) -> Self {
        Self::buffer(v).plus(Self {
            records: 0,
            bytes: size_of::<Vec<T>>() as u64,
        })
    }
    pub fn map<K, V>(m: &xezim_core::hasher::HashMap<K, V>) -> Self {
        // std/hashbrown's power-of-two buckets, 7/8 load at >=8 buckets,
        // one control byte per bucket plus the 16-byte replicated control group.
        // Includes bucket padding and the map/Vec headers, not allocator pages.
        let buckets = if m.capacity() == 0 {
            0
        } else {
            m.capacity().next_power_of_two() as u64
        };
        let controls = if buckets == 0 {
            0
        } else {
            buckets.saturating_add(16)
        };
        Self {
            records: m.len() as u64,
            bytes: buckets
                .saturating_mul(size_of::<(K, V)>() as u64)
                .saturating_add(controls)
                .saturating_add(size_of_val(m) as u64),
        }
    }
    pub fn plus(self, other: Self) -> Self {
        Self {
            records: self.records.saturating_add(other.records),
            bytes: self.bytes.saturating_add(other.bytes),
        }
    }
    /// Diagnostic accounting only: a bookkeeping underflow must never abort a
    /// run, so it saturates instead of panicking under `XEZIM_COMPILE_PHASES`.
    pub fn minus(self, other: Self) -> Self {
        Self {
            records: self.records.saturating_sub(other.records),
            bytes: self.bytes.saturating_sub(other.bytes),
        }
    }
}

const CATEGORIES: [&str; 8] = [
    "access",
    "index",
    "request",
    "predecessor",
    "edge_pair",
    "csr",
    "writer_map",
    "analysis_scratch",
];
#[derive(Default)]
struct State {
    counts: Counts,
    live: [Usage; 8],
    peaks: [Usage; 8],
    records_peak_categories: [Usage; 8],
    bytes_peak_categories: [Usage; 8],
    inserting_writers: bool,
    census: Usage,
    inputs: Usage,
}
thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

// The caller selects the mode once, before constructing any instrumented map.
// COUNT=false cannot enter diagnostic TLS, including start/drop and key work.
pub(crate) struct Profile<const COUNT: bool>;
impl<const COUNT: bool> Profile<COUNT> {
    pub fn start(n: usize) -> Self {
        if COUNT {
            STATE.with_borrow_mut(|s| {
                let mut state = State::default();
                state.counts.executable_entries = n as u64;
                state.inserting_writers = true;
                *s = Some(state);
            });
        }
        Self
    }
    #[inline]
    pub fn enabled() -> bool {
        COUNT
    }
    #[inline]
    pub fn count(f: impl FnOnce(&mut Counts)) {
        if !COUNT {
            return;
        }
        STATE.with_borrow_mut(|s| {
            if let Some(s) = s {
                f(&mut s.counts);
            }
        });
    }
    pub fn writers_built() {
        if !COUNT {
            return;
        }
        STATE.with_borrow_mut(|s| {
            if let Some(s) = s {
                s.inserting_writers = false;
            }
        });
    }
    pub fn inputs(usage: Usage) {
        if !COUNT {
            return;
        }
        STATE.with_borrow_mut(|s| {
            if let Some(s) = s {
                s.inputs = usage;
            }
        });
    }
    pub fn census(usage: Usage) {
        if !COUNT {
            return;
        }
        STATE.with_borrow_mut(|s| {
            if let Some(s) = s {
                s.census = usage;
            }
        });
    }
    pub fn storage(category: usize, usage: Usage) {
        if !COUNT {
            return;
        }
        STATE.with_borrow_mut(|state| {
            if let Some(s) = state {
                let usage = if category == 6 {
                    usage.plus(s.census)
                } else if category == 0 {
                    usage.plus(s.inputs)
                } else {
                    usage
                };
                s.live[category] = usage;
                s.peaks[category].records = s.peaks[category].records.max(usage.records);
                s.peaks[category].bytes = s.peaks[category].bytes.max(usage.bytes);
                let total = s.live.iter().copied().fold(Usage::default(), Usage::plus);
                if total.records > s.counts.stored_records_peak {
                    s.counts.stored_records_peak = total.records;
                    s.records_peak_categories = s.live;
                }
                if total.bytes > s.counts.allocation_bytes_peak_estimate {
                    s.counts.allocation_bytes_peak_estimate = total.bytes;
                    s.bytes_peak_categories = s.live;
                }
            }
        });
    }
    pub fn finish(route: &str) {
        if !COUNT {
            return;
        }
        STATE.with_borrow_mut(|state| {
            if let Some(s) = state {
                s.counts.index_build_work = s.counts.index_partition_visits
                    .saturating_add(s.counts.index_comparisons).saturating_add(s.counts.index_record_writes);
                // u64::MAX is an explicit non-certifying saturation sentinel.
                // Include all counters by checking the emitted struct's fields below.
                s.counts.check_saturation();
                s.counts.emit();
                for (i, name) in CATEGORIES.iter().enumerate() {
                    for (suffix, value) in [
                        ("records_peak", s.peaks[i].records), ("bytes_peak", s.peaks[i].bytes),
                        ("records_at_records_peak", s.records_peak_categories[i].records),
                        ("bytes_at_allocation_peak", s.bytes_peak_categories[i].bytes),
                    ] { eprintln!("[COMPILE-PHASE]   static-counter {name}_{suffix}={value}"); }
                }
                eprintln!("[COMPILE-PHASE]   static-admission route={route} settle_counters=unavailable allocator_overhead=unaccounted");
            }
        });
    }
}
impl<const COUNT: bool> Drop for Profile<COUNT> {
    fn drop(&mut self) {
        if !COUNT {
            return;
        }
        STATE.with_borrow_mut(|s| *s = None);
    }
}

// Identical key value/hash/layout. Hash and equality invocations are actual
// table work, including rehashes and collision comparisons, not entry() proxies.
// Control-byte SIMD tests internal to std are not exposed by its public API.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub(crate) struct Key<T, const WRITERS: bool, const COUNT: bool>(pub T);
impl<T: PartialEq, const W: bool, const COUNT: bool> PartialEq for Key<T, W, COUNT> {
    fn eq(&self, other: &Self) -> bool {
        if COUNT {
            STATE.with_borrow_mut(|s| {
                if let Some(s) = s {
                    add(&mut s.counts.map_equalities, 1);
                    if W {
                        add(&mut s.counts.writer_map_equalities, 1);
                        if s.inserting_writers {
                            add(&mut s.counts.writer_map_insertion_probes, 1);
                        }
                    }
                }
            });
        }
        self.0 == other.0
    }
}
impl<T: Eq, const W: bool, const COUNT: bool> Eq for Key<T, W, COUNT> {}
impl<T: Hash, const W: bool, const COUNT: bool> Hash for Key<T, W, COUNT> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        if COUNT {
            STATE.with_borrow_mut(|s| {
                if let Some(s) = s {
                    add(&mut s.counts.map_hashes, 1);
                    if W {
                        add(&mut s.counts.writer_map_hashes, 1);
                        if s.inserting_writers {
                            add(&mut s.counts.writer_map_insertion_probes, 1);
                        }
                    }
                }
            });
        }
        self.0.hash(h);
    }
}
pub(crate) type WriterMap<const COUNT: bool> =
    xezim_core::hasher::HashMap<Key<usize, true, COUNT>, Vec<usize>>;
