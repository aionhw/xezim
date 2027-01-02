//! Class instances, property maps, class aggregate references and specialization helpers.

use super::*;

/// A class object's property map. Reads deref to the plain map; every
/// mutating entry point notes the property name in `STORE_WRITES`, so no
/// write site can be missed by the condition-waiter gate.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct PropMap(pub(super) HashMap<String, Value>);

impl PropMap {
    #[inline]
    pub(super) fn insert(&mut self, k: String, v: Value) -> Option<Value> {
        note_store_write(name_key(&k));
        self.0.insert(k, v)
    }
    #[inline]
    pub(super) fn get_mut(&mut self, k: &str) -> Option<&mut Value> {
        note_store_write(name_key(k));
        self.0.get_mut(k)
    }
}

/// Class static properties (`Class::prop` keys), noted like `PropMap`.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct StaticMap(HashMap<String, Value>);

impl StaticMap {
    #[inline]
    pub(super) fn insert(&mut self, k: String, v: Value) -> Option<Value> {
        note_store_write(name_key(k.rsplit("::").next().unwrap_or(&k)));
        self.0.insert(k, v)
    }
}

/// §8.25/§6.20.2 (issue #423): the materialized elements of one class-scope
/// ARRAY constant of one specialization — a header VALUE parameter declared
/// with unpacked dimensions (`class C #(int unsigned TBL [4] = '{...})`,
/// read `C#(..)::TBL[i]`) or a class-body `localparam` array (`LP[i]`).
/// Lazily built on first element read by
/// `Simulator::materialize_class_param_array`; `lo`/`hi` preserve bounds;
/// `default` carries the declared element type for invalid/unknown indices.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct ClassParamArray {
    pub(super) lo: i64,
    pub(super) hi: i64,
    pub(super) descending: bool,
    pub(super) default: Value,
    pub(super) elems: Vec<Value>,
}

/// §8.3.2/§6.20.2 (issue #388): a class-scope ARRAY constant resolved for a
/// WHOLE-COLLECTION context — `$size`, `inside`, `foreach`, whole-array copy —
/// spelled `pkg::Cls::T`, `Cls::T` from a foreign class, or bare `T` inside a
/// method of the declaring class. Holds the bounds plus the element source:
/// `param_cell` constants (class-body `localparam` arrays, header value
/// parameters with unpacked dims) read the materialized `class_param_arrays`
/// cell named by `key`; a static fixed-array property reads its per-element
/// signals `Cls::name[i]` (also named by `key`).
pub(super) struct ClassScopeArrayConst {
    pub(super) key: String,
    /// Normalized bounds (min, max) — the indexing domain.
    pub(super) lo: i64,
    pub(super) hi: i64,
    /// Declared bounds in source order (`[5:4]` gives (5, 4)) — drives
    /// `$left`/`$right`/`$increment` and the `foreach` visit order. Falls
    /// back to the normalized pair when no declared-dimension row exists.
    pub(super) left: i64,
    pub(super) right: i64,
    pub(super) param_cell: bool,
}

impl std::ops::Deref for StaticMap {
    type Target = HashMap<String, Value>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::Deref for PropMap {
    type Target = HashMap<String, Value>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'a> IntoIterator for &'a PropMap {
    type Item = (&'a String, &'a Value);
    type IntoIter = <&'a HashMap<String, Value> as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// Property -> (class-table key, definition) of the first class on a class's
/// `extends` chain that declares it (see `Simulator::prop_owners`).
pub(super) type PropOwners = HashMap<String, (String, Arc<super::elaborate::ElaboratedClass>)>;

/// Property names some class declares with a given property kind; a name in
/// none of them skips the per-class checks for that kind.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct ClassMemberNames {
    /// Names declared by a class and by one derived from it, at least one of
    /// the two as a collection (§8.14). Which store such a name means depends
    /// on the object, so compiled code leaves it to the interpreter.
    pub(super) hidden_colls: HashSet<String>,
    pub(super) statics: HashSet<String>,
    /// Cheap prefilter for selected static-property accesses.
    #[serde(with = "serde_big_array")]
    pub(super) static_first: [bool; 256],
    pub(super) vif_props: HashSet<String>,
    /// First bytes of the `vif_props` names: a cheap prefilter for the
    /// member-chain checks that ask whether a name can be a vif property.
    #[serde(with = "serde_big_array")]
    pub(super) vif_first: [bool; 256],
    /// Every declared method name, of any kind.
    pub(super) methods: HashSet<String>,
    /// Every declared task name.
    pub(super) tasks: HashSet<String>,
    /// Every property declared as a packed vector (`bit [3:0][7:0] p`).
    pub(super) packed_vec_props: HashSet<String>,
    /// Every method name some class declares as a function returning
    /// `string`.
    pub(super) string_methods: HashSet<String>,
    pub(super) static_methods: HashSet<String>,
    /// Every function/task key and each of its suffixes after a `.`.
    pub(super) subroutine_suffixes: HashSet<String>,
    /// Typedef names (module or class scope) whose target a specialization
    /// key spells by type (`typedef_alias_frag`): a virtual interface, a
    /// one-keyword built-in, or a plain alias of another name.
    pub(super) alias_typedefs: HashSet<String>,
    /// Typedef names (module or class scope) whose target is a class-scoped
    /// type (`typedef R::elem_t et_t;`).
    pub(super) scoped_typedefs: HashSet<String>,
    /// Class typedef names whose target is a virtual interface (§25.9).
    pub(super) vif_typedef_leaves: HashSet<String>,
    /// Names that may prefix a class-scope reference without being a
    /// class: class parameters and typedef names.
    pub(super) scope_prefixes: HashSet<String>,
    /// First bytes of the `params` names: a cheap prefilter.
    #[serde(with = "serde_big_array")]
    pub(super) param_first: [bool; 256],
    /// Every class type/value parameter name.
    pub(super) params: HashSet<String>,
    /// Every associative-array property name.
    pub(super) assoc_props: HashSet<String>,
    /// Every property some class records a multidimensional collection
    /// shape for (`prop_coll_shapes`): a prefilter for the declared-shape
    /// lookup, which a one-dimensional property never needs.
    pub(super) shaped_props: HashSet<String>,
    /// Every `string` property name.
    pub(super) string_props: HashSet<String>,
    /// Every member name declared in any unpacked struct type (§7.2, §12.7.3,
    /// #1814, #1815, #1816): cheap O(1) gate before the declared-type chain walk.
    pub(super) struct_members: HashSet<String>,
    /// Every static property and class `localparam` name: the only names
    /// `static_prop_key` can resolve.
    pub(super) static_or_param: HashSet<String>,
    /// Names of class constant arrays and fixed static arrays.
    pub(super) constant_arrays: HashSet<String>,
    /// Names `plain_ident_read` leaves to the full path: static, vif and
    /// struct-capable properties, and the UVM activity constants.
    pub(super) ident_slow: HashSet<String>,
    /// Derived from `ident_slow` on first use, including after checkpoint restore.
    #[serde(skip)]
    pub(super) ident_slow_first: std::cell::OnceCell<[bool; 256]>,
}

/// A foreach/for index variable's outer state, restored when the loop exits:
/// (name, value, lived in a frame, typedef binding, trusted mark, packed
/// struct layout, (width, signed), shadowed vif frame alias, class type (in
/// the frame, in the flat map)).
pub(super) type LoopVarSnapshot = (
    String,
    Option<Value>,
    bool,
    Option<String>,
    bool,
    Option<Vec<(String, u32, u32)>>,
    (Option<u32>, bool),
    Option<String>,
    (Option<String>, Option<String>),
);

/// `instance_assoc_member`'s class-only verdict for a bare name inside a
/// method of a given runtime class (class tables are fixed at run time).
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) enum MemberCollKind {
    /// A collection member: per-instance (`None`) or a static fixed array of
    /// the named owner class.
    Coll(Option<String>),
    /// A static collection somewhere in the chain.
    StaticColl,
    /// Neither: a per-instance collection only through a declared type that
    /// carries a collection dimension. `raws` are the raw declared type names
    /// met on the chain walk (a type-parameter binding for one of them
    /// changes the answer); `unbound` is the verdict with no binding applied.
    Plain { raws: Vec<String>, unbound: bool },
}

pub(super) type PackedAggregateLayout = (Vec<(String, u32, u32)>, u32);

#[derive(Debug)]
pub(super) struct ClassPackedLayouts {
    // Keep the source alive for the lifetime of the pointer-keyed cache.
    pub(super) _declaration: Rc<crate::ast::types::StructUnionType>,
    pub(super) variants: Vec<(Vec<(String, Value)>, Rc<PackedAggregateLayout>)>,
}

/// Dense identifier assigned per `ClassLayout` when elaborated/instantiated.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize,
    serde::Deserialize,
)]
pub(super) struct ClassId(pub(super) u32);

/// Interned, reference-counted class name (16 B inline, zero heap allocation
/// on `new()` via `Rc::clone` from `ClassLayout`).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct ClassName(std::rc::Rc<str>);

impl ClassName {
    #[inline]
    pub(super) fn new(s: &str) -> Self {
        Self(std::rc::Rc::from(s))
    }

    #[inline]
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for ClassName {
    fn default() -> Self {
        Self(std::rc::Rc::from(""))
    }
}

impl std::ops::Deref for ClassName {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for ClassName {
    #[inline]
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for ClassName {
    #[inline]
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ClassName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Debug for ClassName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(&*self.0, f)
    }
}

impl From<String> for ClassName {
    #[inline]
    fn from(s: String) -> Self {
        Self(std::rc::Rc::from(s))
    }
}

impl From<&str> for ClassName {
    #[inline]
    fn from(s: &str) -> Self {
        Self(std::rc::Rc::from(s))
    }
}

impl PartialEq<str> for ClassName {
    #[inline]
    fn eq(&self, other: &str) -> bool {
        &*self.0 == other
    }
}

impl PartialEq<&str> for ClassName {
    #[inline]
    fn eq(&self, other: &&str) -> bool {
        &*self.0 == *other
    }
}

impl PartialEq<String> for ClassName {
    #[inline]
    fn eq(&self, other: &String) -> bool {
        &*self.0 == other.as_str()
    }
}

impl PartialEq<ClassName> for String {
    #[inline]
    fn eq(&self, other: &ClassName) -> bool {
        self.as_str() == &*other.0
    }
}

impl PartialEq<ClassName> for &str {
    #[inline]
    fn eq(&self, other: &ClassName) -> bool {
        *self == &*other.0
    }
}

impl serde::Serialize for ClassName {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for ClassName {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(Self(std::rc::Rc::from(s)))
    }
}

static EMPTY_TYPE_BINDINGS: std::sync::LazyLock<HashMap<String, String>> =
    std::sync::LazyLock::new(HashMap::default);

/// Cold per-instance metadata boxed out of `ClassInstance` so ordinary
/// unspecialized top-scope objects pay zero inline bytes or heap allocations
/// when empty.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct ClassInstanceExtra {
    /// Maps a class TYPE-parameter name (e.g. `T` in `class Mk #(type T=Base)`)
    /// to the concrete class name it was specialized with (e.g. `Base`).
    pub(super) type_bindings: HashMap<String, String>,
    /// Active specialization (`(base_class, sig)`) captured for virtual
    /// method dispatch on parameterized instances.
    pub(super) spec: Option<(String, String)>,
    /// §23.8 / §23.10.1: instance scope whose process ran `new()`, empty at
    /// top scope.
    pub(super) creation_scope: String,
}

impl ClassInstanceExtra {
    #[inline]
    fn is_empty(&self) -> bool {
        self.type_bindings.is_empty() && self.spec.is_none() && self.creation_scope.is_empty()
    }
}

/// Declared metadata for a per-object collection slot on [`ClassLayout`].
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum CollSlotKind {
    /// Per-instance associative array (`T aa[K]`).
    Assoc {
        is_string_key: bool,
    },
    /// Plain 1-D queue (`T q[$]` or `T q[$:max]`).
    Queue {
        elem_width: u32,
        max_size: Option<usize>,
        is_signed: bool,
    },
    /// Plain 1-D dynamic array (`T da[]`).
    DynArray {
        elem_width: u32,
        is_signed: bool,
    },
    /// Plain 1-D fixed-size unpacked array (`T arr[lo:hi]`).
    Fixed1D {
        lo: i64,
        hi: i64,
        elem_width: u32,
        fill: Value,
    },
}

/// One collection member assigned a dense `u16` slot in [`ClassLayout::coll_slots`].
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct CollSlotDef {
    pub(super) name: String,
    pub(super) kind: CollSlotKind,
}

/// Per-object storage for one slotted class collection member.
/// Untouched collections stay [`ObjectCollection::Empty`] (and the owning
/// `ClassInstance::collections` box stays `None` until first write, so `new()`
/// allocates nothing for collections).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) enum ObjectCollection {
    #[default]
    Empty,
    Assoc(Box<super::assoc_store::AssocTable>),
    Seq(VecDeque<Value>),
    Fixed {
        lo: i64,
        elems: Box<[Value]>,
    },
    SparseFixed(Box<std::collections::HashMap<u64, Value>>),
}

/// Metadata for one collection nested at a struct/aggregate path (or an
/// unslotted top-level collection) inside a class instance, keyed on the
/// per-instance relative path (e.g. `st.a`, `st.in.q`, `aa[k].q`). The
/// instance-relative (not `{h}#...`) scoping lets the whole subtree die with
/// the object instead of polluting the global metadata tables.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct ExtraCollection {
    pub(super) data: ObjectCollection,
    /// The collection kind of the struct/aggregate member, `None` until
    /// registered (mirrors `register_coll_name`).
    pub(super) kind: Option<StructCollKind>,
    /// Element width in bits (mirrors `module.assoc_elem_widths` / `module.arrays`).
    pub(super) elem_width: u32,
    /// Associative member keyed by string (`[]` vs `[string]` assoc index).
    pub(super) string_key: bool,
    /// Associative member keyed by a class type (so GC traces the keys).
    pub(super) key_is_class: bool,
    /// Queue bound (`[$:k]`), evaluated capacity, for a queue struct member
    /// (mirrors `module.queue_max_sizes`).
    pub(super) max_size: Option<u32>,
    /// Whether the Sequence values are signed (mirrors `signed_class_colls`).
    pub(super) is_signed: bool,
    /// True when the 1-D sequence owns only its length, not its element cells:
    /// multi-dim / unpacked-struct-element collections (`d[][string]`, `S q[$]`)
    /// keep `{h}#d[0]` / `{h}#q[0].f` element rows global so dynamic row
    /// resize/delete can find them.
    pub(super) rows_external: bool,
    /// True on a `rows_external` DYNAMIC parent whose element rows are each an
    /// associative array (`int d[][key]`): the rows `d[i]` are stored as
    /// per-object Assoc collections in the same `extra` map keyed `d[i]`, so no
    /// `{h}#d[i]` key reaches the global metadata tables. GC drops the whole
    /// `extra` map with the object.
    pub(super) rows_assoc: bool,
    /// Assoc key width `(bits, is_signed)` cached on the parent (and copied to
    /// each row) so `assoc_index_width_for` never needs `module.assoc_index_widths`.
    pub(super) assoc_index_width: Option<(u32, bool)>,
    /// Declared element type of the collection (mirrors `module.var_decl_types`),
    /// stored per-object for struct-member collections so dynamic-of-assoc
    /// resize (`dynamic_assoc_decl` re-derivation of row width/key) resolves
    /// without landing an owned `{h}#...` key in the global `var_decl_types`.
    pub(super) elem_dt: Option<crate::ast::types::DataType>,
    /// Inclusive `(lo, hi)` bounds for each fixed outer dimension of a
    /// `StructCollKind::Fixed` parent (`int dd[4][string]` -> `[(0, 3)]`,
    /// `int f4[2][2][string][int]` -> `[(0, 1), (0, 1)]`).
    #[serde(default)]
    pub(super) fixed_dims: Vec<(i64, i64)>,
    /// Per-level associative key metadata `(string_key, assoc_index_width, key_is_class)`
    /// for nested levels (`tail[1..]`) below a `rows_external && rows_assoc`
    /// dynamic-of-assoc parent (level 0 rides `string_key`, `assoc_index_width`,
    /// and `key_is_class` directly on the parent).
    #[serde(default)]
    pub(super) assoc_tail_meta: Vec<(bool, Option<(u32, bool)>, bool)>,
    /// Full per-level tail descriptor below `fixed_dims` (ordered `tail[0..]`).
    #[serde(default)]
    pub(super) tail_levels: Vec<ExtraTailLevel>,
    /// Declared unpacked ranges (`lo, hi` in declaration order, preserving
    /// descending dimensions like `[3:1]`) for `StructCollKind::FixedScalar`.
    #[serde(default)]
    pub(super) fixed_decl_dims: Vec<(i64, i64)>,
    /// Default element value (§6.8/§7.4) for unwritten cells of
    /// `StructCollKind::FixedScalar`.
    #[serde(default)]
    pub(super) fixed_fill: Option<Value>,
}

impl ExtraCollection {
    #[inline]
    pub(super) fn fixed_scalar_total_len(&self) -> u64 {
        let mut total: u128 = 1;
        for &(lo, hi) in &self.fixed_dims {
            let extent = (hi - lo + 1).max(0) as u128;
            total = total.saturating_mul(extent);
        }
        u64::try_from(total).unwrap_or(u64::MAX)
    }

    #[inline]
    pub(super) fn fixed_scalar_default(&self) -> Value {
        self.fixed_fill
            .clone()
            .unwrap_or_else(|| Value::zero(self.elem_width))
    }

    #[inline]
    pub(super) fn fixed_scalar_flat_idx(&self, indices: &[i64]) -> Option<u64> {
        if indices.len() != self.fixed_dims.len() || self.fixed_dims.is_empty() {
            return None;
        }
        let mut flat: u128 = 0;
        for (&idx, &(lo, hi)) in indices.iter().zip(&self.fixed_dims) {
            if idx < lo || idx > hi {
                return None;
            }
            let extent = (hi - lo + 1) as u128;
            flat = flat.checked_mul(extent)?.checked_add((idx - lo) as u128)?;
        }
        u64::try_from(flat).ok()
    }

    /// Decode a flat row-major cell index back into normalized `(i0, i1, ...)` indices.
    pub(super) fn fixed_scalar_coords(&self, mut flat: u64) -> Vec<i64> {
        let mut coords = vec![0i64; self.fixed_dims.len()];
        for (pos, &(lo, hi)) in self.fixed_dims.iter().enumerate().rev() {
            let extent = ((hi - lo + 1).max(1)) as u64;
            let off = (flat % extent) as i64;
            flat /= extent;
            coords[pos] = lo + off;
        }
        coords
    }

    pub(super) fn fixed_scalar_get(&self, indices: &[i64]) -> Option<&Value> {
        let flat = self.fixed_scalar_flat_idx(indices)?;
        match &self.data {
            ObjectCollection::Empty => self.fixed_fill.as_ref(),
            ObjectCollection::Fixed { elems, .. } => {
                elems.get(flat as usize).or(self.fixed_fill.as_ref())
            }
            ObjectCollection::SparseFixed(map) => map.get(&flat).or(self.fixed_fill.as_ref()),
            _ => None,
        }
    }

    pub(super) fn fixed_scalar_contains(&self, indices: &[i64]) -> bool {
        let Some(flat) = self.fixed_scalar_flat_idx(indices) else {
            return false;
        };
        let total = self.fixed_scalar_total_len();
        if total <= 65536 {
            true
        } else {
            matches!(&self.data, ObjectCollection::SparseFixed(map) if map.contains_key(&flat))
        }
    }

    pub(super) fn fixed_scalar_get_mut(&mut self, indices: &[i64]) -> Option<&mut Value> {
        let flat = self.fixed_scalar_flat_idx(indices)?;
        self.ensure_fixed_scalar_storage();
        let fill = self.fixed_scalar_default();
        match &mut self.data {
            ObjectCollection::Fixed { elems, .. } => elems.get_mut(flat as usize),
            ObjectCollection::SparseFixed(map) => Some(map.entry(flat).or_insert(fill)),
            _ => None,
        }
    }

    pub(super) fn fixed_scalar_set(&mut self, indices: &[i64], val: Value) -> bool {
        let Some(flat) = self.fixed_scalar_flat_idx(indices) else {
            return false;
        };
        self.ensure_fixed_scalar_storage();
        match &mut self.data {
            ObjectCollection::Fixed { elems, .. } => {
                if let Some(slot) = elems.get_mut(flat as usize) {
                    *slot = val;
                    true
                } else {
                    false
                }
            }
            ObjectCollection::SparseFixed(map) => {
                map.insert(flat, val);
                true
            }
            _ => false,
        }
    }

    pub(super) fn fixed_scalar_remove(&mut self, indices: &[i64]) -> Option<Value> {
        let flat = self.fixed_scalar_flat_idx(indices)?;
        let fill = self.fixed_scalar_default();
        match &mut self.data {
            ObjectCollection::Fixed { elems, .. } => {
                elems.get_mut(flat as usize).map(|slot| std::mem::replace(slot, fill))
            }
            ObjectCollection::SparseFixed(map) => map.remove(&flat),
            _ => None,
        }
    }

    fn ensure_fixed_scalar_storage(&mut self) {
        if matches!(
            self.data,
            ObjectCollection::Fixed { .. } | ObjectCollection::SparseFixed(_)
        ) {
            return;
        }
        let total = self.fixed_scalar_total_len();
        if total > 0 && total <= 65536 {
            let fill = self.fixed_scalar_default();
            self.data = ObjectCollection::Fixed {
                lo: 0,
                elems: vec![fill; total as usize].into_boxed_slice(),
            };
        } else {
            self.data = ObjectCollection::SparseFixed(Box::default());
        }
    }
}

/// Per-level collection descriptor for levels below a `StructCollKind::Fixed`
/// parent (`int dd[4][string]`, `int two[2][int][string]`, `int signedarr[2][$]`,
/// `int f4[2][2][string][int]`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum ExtraTailLevel {
    Queue {
        max_size: Option<u32>,
    },
    Dynamic,
    Assoc {
        string_key: bool,
        assoc_index_width: Option<(u32, bool)>,
        key_is_class: bool,
    },
    Fixed {
        lo: i64,
        hi: i64,
    },
}

impl ExtraCollection {
    /// Associative key metadata `(string_key, assoc_index_width, key_is_class)`
    /// at associative nesting level `level` under a `rows_external && rows_assoc`
    /// parent (`0` for the first associative row, `1..` for nested levels).
    #[inline]
    pub(super) fn assoc_level_meta(&self, level: usize) -> (bool, Option<(u32, bool)>, bool) {
        if level == 0 {
            (self.string_key, self.assoc_index_width, self.key_is_class)
        } else {
            self.assoc_tail_meta[level - 1]
        }
    }

    /// Current element count when this collection holds a `Seq` (including a
    /// `rows_external` dynamic/queue parent's length counter), `0` otherwise.
    #[inline]
    pub(super) fn seq_len_raw(&self) -> u64 {
        match &self.data {
            ObjectCollection::Seq(q) => q.len() as u64,
            _ => 0,
        }
    }
}

/// Per-instance collection storage: the dense `u16`-slotted top-level members
/// plus any struct/aggregate-nested collections. Splitting the fast slotted
/// path from the sparse extra map keeps `new()` free and slotted access a
/// single deref.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct ClassCollections {
    pub(super) slots: Vec<ObjectCollection>,
    pub(super) extra: std::collections::HashMap<String, ExtraCollection>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct ClassInstance {
    pub(super) class_name: ClassName,
    properties: Option<Box<PropMap>>,
    extra: Option<Box<ClassInstanceExtra>>,
    /// Precomputed slot layout this instance was built under (resolved from its
    /// leaf class + params). `None` only for stubs/container shells that never
    /// got an `InstTemplate` (mailboxes, struct aggregates). Not serialized:
    /// checkpoint restore reattaches it from `inst_template`.
    #[serde(skip)]
    pub(super) layout: Option<std::rc::Rc<ClassLayout>>,
    /// The single source of truth for SCALAR instance properties that occupy
    /// a `ClassLayout` slot: `fields[i]` holds slot `i`. Keys NOT in the
    /// layout (value/localparams, unpacked-struct `.<member>` cells) stay in
    /// `properties`. Serialized directly in checkpoints; `layout` is reattached
    /// on restore.
    pub(super) fields: Box<[Value]>,
    /// Lazily allocated per-object storage for collection members
    /// (`ClassLayout::coll_slots` slotted members plus struct/aggregate-nested
    /// collections). Thin 8-byte pointer keeps `ClassInstance` within a single
    /// 64-byte cache line and costs zero heap allocations on `new()` until a
    /// collection is written.
    pub(super) collections: Option<Box<ClassCollections>>,
}

/// A memoized `method_defining_class` answer: the defining class, the
/// method, its inherited string property names, and its call plan once built
/// (see `MethodCallPlan`).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct MethodDef {
    pub(super) class: std::rc::Rc<String>,
    pub(super) method: Arc<crate::ast::decl::ClassMethod>,
    pub(super) string_props: std::rc::Rc<Vec<String>>,
    pub(super) plan: std::rc::Rc<std::cell::RefCell<Option<std::rc::Rc<MethodCallPlan>>>>,
}

pub(super) const VTABLE_FLAG_STATIC: u8 = 1 << 0;
pub(super) const VTABLE_FLAG_FAST_NEVER: u8 = 1 << 1;

/// Compact cached dispatch entry in flat `class_vtables` keyed by
/// `(ClassId, SpecId, vslot)` — 32 bytes with zero sparse-Vec padding or
/// duplicate `MethodDef` wrappers.
#[derive(Clone)]
pub(super) struct VTableSlot {
    pub(super) def_class_id: u32,
    pub(super) def_method_id: u32,
    pub(super) def_class: Option<std::rc::Rc<String>>,
    pub(super) fast_entry: Option<std::rc::Rc<super::FastCallEntry>>,
    pub(super) flags: u8,
}

impl VTableSlot {
    #[inline]
    pub(super) fn is_static(&self) -> bool {
        self.flags & VTABLE_FLAG_STATIC != 0
    }

    #[inline]
    pub(super) fn fast_never(&self) -> bool {
        self.flags & VTABLE_FLAG_FAST_NEVER != 0
    }

    #[inline]
    pub(super) fn set_fast_never(&mut self) {
        self.flags |= VTABLE_FLAG_FAST_NEVER;
    }
}

/// Per-chunk register capacity for `VmRegStack` (~20–28 KiB, strictly below
/// mimalloc's 64 KiB small-page threshold so deep recursion never triggers
/// large-page arena commits).
pub(super) const VM_REG_CHUNK_CAP: usize = 512;

/// Opaque frame token returned by `VmRegStack::push_frame` and passed back to
/// `pop_frame`, `parent_get`, and `parent_set`. `swapped` marks the
/// `push_vec_frame` handoff that exchanged buffers with the callee's vec
/// instead of copying (see there).
#[derive(Clone, Copy, Debug)]
pub(super) struct VmFrameToken {
    pub(super) fp: usize,
    pub(super) len: usize,
    pub(super) switched: bool,
    pub(super) swapped: bool,
}

/// Contiguous, reusable register stack across nested compiled calls (`fp`, `len`
/// window inside `buf`, overflowing into bounded chunks on deep recursion).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct VmRegStack {
    buf: Vec<Value>,
    fp: usize,
    len: usize,
    saved_chunks: Vec<Vec<Value>>,
    #[serde(skip)]
    free_chunks: Vec<Vec<Value>>,
}

impl VmRegStack {
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.len = 0;
        self.fp = 0;
        self.saved_chunks.clear();
        self.free_chunks.clear();
    }

    #[inline]
    pub(super) fn get(&self, idx: usize) -> Option<&Value> {
        if idx < self.len {
            self.buf.get(self.fp + idx)
        } else {
            None
        }
    }

    #[inline]
    pub(super) fn get_mut(&mut self, idx: usize) -> Option<&mut Value> {
        if idx < self.len {
            self.buf.get_mut(self.fp + idx)
        } else {
            None
        }
    }

    #[inline]
    pub(super) fn resize(&mut self, new_len: usize, val: Value) {
        let end = self.fp + new_len;
        if self.buf.len() < end {
            self.buf.resize(end, val);
        } else if new_len > self.len {
            for slot in &mut self.buf[self.fp + self.len..end] {
                *slot = val.clone();
            }
        }
        self.len = new_len;
    }

    /// Drop the window length back to `len` after a callee that resized it in
    /// place (the edge-block / fast-delay interpreter paths run their insns
    /// in the current window). Only the LENGTH moves: the buffer contents
    /// past it stay, so the next resize up (the same block's next fire) sees
    /// the same stale registers it always did. Without this, a left-behind
    /// length makes `push_vec_frame` refuse its O(1) swap and clone a whole
    /// process-FSM frame per wake.
    #[inline]
    pub(super) fn restore_len(&mut self, len: usize) {
        if len < self.len {
            self.len = len;
        }
    }

    #[inline]
    pub(super) fn split_at_mut(&mut self, mid: usize) -> (&mut [Value], &mut [Value]) {
        self.buf[self.fp..self.fp + self.len].split_at_mut(mid)
    }

    #[inline]
    pub(super) fn as_slice(&self) -> &[Value] {
        &self.buf[self.fp..self.fp + self.len]
    }

    #[inline]
    pub(super) fn push_frame(&mut self, num_regs: usize) -> VmFrameToken {
        let saved = VmFrameToken {
            fp: self.fp,
            len: self.len,
            switched: false,
            swapped: false,
        };
        let new_fp = self.fp + self.len;
        let end = new_fp + num_regs;
        if end <= VM_REG_CHUNK_CAP || (new_fp == 0 && self.saved_chunks.is_empty()) {
            if self.buf.len() < end {
                self.buf.resize(end, Value::zero(1));
            }
            for slot in &mut self.buf[new_fp..end] {
                if slot.width != 1
                    || slot.is_real
                    || slot.is_signed
                    || slot.inline_bits() != Some((0, 0))
                {
                    *slot = Value::zero(1);
                }
            }
            self.fp = new_fp;
            self.len = num_regs;
            saved
        } else {
            self.push_frame_overflow(saved, num_regs)
        }
    }

    #[cold]
    #[inline(never)]
    fn push_frame_overflow(&mut self, mut saved: VmFrameToken, num_regs: usize) -> VmFrameToken {
        saved.switched = true;
        self.saved_chunks.push(std::mem::take(&mut self.buf));
        let mut chunk = if let Some(pos) = self
            .free_chunks
            .iter()
            .rposition(|c| c.capacity() >= num_regs)
        {
            self.free_chunks.swap_remove(pos)
        } else {
            Vec::with_capacity(VM_REG_CHUNK_CAP.max(num_regs))
        };
        if chunk.len() < num_regs {
            chunk.resize(num_regs, Value::zero(1));
        }
        for slot in &mut chunk[..num_regs] {
            if slot.width != 1
                || slot.is_real
                || slot.is_signed
                || slot.inline_bits() != Some((0, 0))
            {
                *slot = Value::zero(1);
            }
        }
        self.buf = chunk;
        self.fp = 0;
        self.len = num_regs;
        saved
    }

    #[inline]
    pub(super) fn pop_frame(&mut self, tok: VmFrameToken) {
        if tok.switched {
            self.pop_frame_overflow();
        }
        self.fp = tok.fp;
        self.len = tok.len;
    }

    #[cold]
    #[inline(never)]
    fn pop_frame_overflow(&mut self) {
        let finished =
            std::mem::replace(&mut self.buf, self.saved_chunks.pop().unwrap_or_default());
        if self.free_chunks.len() < 2 && finished.capacity() <= VM_REG_CHUNK_CAP {
            self.free_chunks.push(finished);
        }
    }

    #[inline]
    pub(super) fn push_vec_frame(&mut self, vec: &mut Vec<Value>) -> Option<VmFrameToken> {
        if self.fp == 0 && self.saved_chunks.is_empty() {
            // Swap-based handoff: the callee's registers become the window
            // by exchanging buffers — no per-register copy. The base window
            // this displaces rides in `vec` and returns at the pop, so a
            // LIVE base (an edge-block execution that re-entered the
            // scheduler through a fallback delay) survives the handoff, and
            // a DEAD one (registers a finished in-place execution left
            // behind — see `exec_bytecode_interp`) costs nothing either.
            // The old form required `len == 0`; a length left behind made
            // every process-FSM wake clone its whole frame in and out
            // instead, which on a clocked testbench was most of the run.
            let n = vec.len();
            let displaced = self.len;
            std::mem::swap(&mut self.buf, vec);
            self.len = n;
            if displaced == 0 {
                None
            } else {
                Some(VmFrameToken {
                    fp: 0,
                    len: displaced,
                    switched: false,
                    swapped: true,
                })
            }
        } else {
            // Genuinely nested (a frame above the base): the window cannot
            // be exchanged, so copy the callee's registers in and back out.
            let saved = self.push_frame(vec.len());
            self.buf[self.fp..self.fp + self.len].clone_from_slice(vec.as_slice());
            Some(saved)
        }
    }

    #[inline]
    pub(super) fn pop_vec_frame(&mut self, saved: Option<VmFrameToken>, vec: &mut Vec<Value>) {
        match saved {
            None => {
                std::mem::swap(&mut self.buf, vec);
                self.fp = 0;
                self.len = 0;
            }
            Some(s) if s.swapped => {
                // Buffer exchange (see `push_vec_frame`): swap back and
                // reinstate the displaced base window's length.
                std::mem::swap(&mut self.buf, vec);
                self.fp = 0;
                self.len = s.len;
            }
            Some(s) => {
                let copy_n = self.len.min(vec.len());
                vec[..copy_n].clone_from_slice(&self.buf[self.fp..self.fp + copy_n]);
                self.pop_frame(s);
            }
        }
    }

    #[inline]
    pub(super) fn parent_get(&self, tok: VmFrameToken, idx: usize) -> Option<&Value> {
        if tok.switched {
            self.saved_chunks.last()?.get(tok.fp + idx)
        } else {
            self.buf.get(tok.fp + idx)
        }
    }

    #[inline]
    pub(super) fn parent_set(&mut self, tok: VmFrameToken, idx: usize, v: Value) {
        let slot = if tok.switched {
            self.saved_chunks
                .last_mut()
                .and_then(|c| c.get_mut(tok.fp + idx))
        } else {
            self.buf.get_mut(tok.fp + idx)
        };
        if let Some(slot) = slot {
            *slot = v;
        }
    }

    pub(super) fn trace_active(
        &self,
        trace: &mut super::heap_trace::HandleTrace,
    ) -> Result<(), super::heap_trace::TraceError> {
        for chunk in &self.saved_chunks {
            trace.trace(chunk.as_slice())?;
        }
        let end = (self.fp + self.len).min(self.buf.len());
        trace.trace(&self.buf[..end])
    }
}

impl std::ops::Index<usize> for VmRegStack {
    type Output = Value;

    #[inline]
    fn index(&self, idx: usize) -> &Self::Output {
        debug_assert!(idx < self.len, "vm_regs OOB: {} >= {}", idx, self.len);
        &self.buf[self.fp + idx]
    }
}

impl std::ops::IndexMut<usize> for VmRegStack {
    #[inline]
    fn index_mut(&mut self, idx: usize) -> &mut Self::Output {
        debug_assert!(idx < self.len, "vm_regs OOB: {} >= {}", idx, self.len);
        &mut self.buf[self.fp + idx]
    }
}

/// Per leaf class: the facts of its `extends` chain that instantiation used
/// to re-derive on every `new` (see `Simulator::inst_template`). The class
/// tables are fixed at run time; the template also records the chain it was
/// built from and is only used for that same chain (compared by pointer).
/// `InstTemplate::seed` flag: seed the property with x (`prop_seeds_x`).
pub(super) const SEED_X: u8 = 4;

/// Precomputed store coercion metadata for a slotted class property,
/// matching `Simulator::fit_class_prop` without walking `module.classes`
/// on every property store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum SlotFit {
    /// Width, signedness, or 2-state status depends on per-object parameter
    /// bindings; fall back to `Simulator::fit_class_prop`.
    Dynamic,
    /// Fixed at class-layout time (`width == 0` passes `real`/handle/`string`
    /// values through without resizing).
    Fixed {
        width: u32,
        is_signed: bool,
        is_two_state: bool,
    },
}

impl SlotFit {
    #[inline]
    pub(super) fn apply(&self, val: &Value) -> Option<Value> {
        let SlotFit::Fixed {
            width,
            is_signed,
            is_two_state,
        } = *self
        else {
            return None;
        };
        if val.is_real {
            return if width > 0 {
                let mut f = Simulator::real_to_int(val.to_f64(), width);
                f.is_signed = is_signed;
                Some(f)
            } else {
                Some(val.clone())
            };
        }
        let mut fitted = if width > 0 {
            let mut f = val.resize_for_assign(width);
            f.is_signed = is_signed;
            f
        } else {
            val.clone()
        };
        if fitted.has_xz() && is_two_state {
            fitted = fitted.to_two_state();
        }
        Some(fitted)
    }
}

/// Precomputed, slot-indexed layout of a class's INSTANCE property fields,
/// built alongside `InstTemplate` from its `extends` chain. Each property is
/// assigned a dense `u16` slot, resolving a shadowed `Base::v` vs `Derived::v`
/// to DISTINCT slots statically (the runtime keys are `name` for an unshadowed
/// property and `Base::name` for a shadowed one, matching `base_props`).
/// `defaults` holds the pre-folded constant default value for each slot in
/// slot order, applied by cloning into `Box<[Value]>` instead of cloning a
/// `HashMap`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct ClassLayout {
    /// Dense identifier for this class layout.
    pub(super) class_id: ClassId,
    /// Shared interned leaf class name cloned into instances on `new()`.
    pub(super) class_name: ClassName,
    /// `slot_of[k] = slot` for each layout key (see below).
    pub(super) keys: Vec<String>,
    /// The pre-folded constant default for slot `i` (`keys[i]`). Mirrors the
    /// `base_props` values computed by `inst_template`.
    pub(super) defaults: Vec<Value>,
    /// Condition-waiter write gate key for slot `i`, from the UNQUALIFIED
    /// property name (`Base::v` -> `v`). A slot-indexed store calls
    /// `note_store_write(write_keys[i])` with no String allocation; hashing the
    /// unqualified name matches how `cond_gate_for`/`note_signal_key_write` wake
    /// waiters (hashing `Base::v` instead silently missed `wait(v)` on a
    /// shadowed property).
    pub(super) write_keys: Vec<NameKey>,
    /// Precomputed coercion metadata for slot `i`, parallel to `keys`.
    pub(super) fits: Vec<SlotFit>,
    /// Slot indices whose declared type can statically hold a handle (class
    /// handle, typedef/struct/etc., or unknown) — traced unconditionally in GC
    /// mark.
    #[serde(default)]
    pub(super) handle_slots: Box<[u16]>,
    /// Slot indices whose declared type is an unqualified type parameter of
    /// the declaring class — resolved per-instance via `type_bindings` in GC
    /// mark.
    #[serde(default)]
    pub(super) type_param_slots: Box<[u16]>,
    /// True if any class in the hierarchy declares type parameters (gates
    /// the per-property type-param scan in `method_string_frame_begin`).
    #[serde(default)]
    pub(super) has_type_param_props: bool,
    /// Slotted per-object collection members (associative arrays, plain 1-D
    /// queues/dynamic arrays, and plain 1-D fixed arrays), indexed by dense
    /// `u16` slot in `ClassInstance::collections`.
    pub(super) coll_slots: Vec<CollSlotDef>,
    /// Condition-waiter write gate bits for collection slot `i`, from its
    /// unqualified member name as `write_keys` is for a property slot: a
    /// write through `coll_at_mut` or `ensure_coll_slot` notes them with one
    /// OR and no hashing.
    pub(super) coll_write_keys: Vec<NameKey>,
    /// Lazy `ClassMeta` table ID (`0` = uncomputed, `id + 1` = cached, `u32::MAX` = none).
    #[serde(skip)]
    pub(super) meta_id: std::cell::Cell<u32>,
    /// O(1) lookup index for `keys` when `keys.len() > SLOT_INDEX_THRESHOLD`.
    #[serde(skip)]
    pub(super) slot_index: std::cell::OnceCell<HashMap<Box<str>, u16>>,
    /// O(1) lookup index for `coll_slots` when `coll_slots.len() > SLOT_INDEX_THRESHOLD`.
    #[serde(skip)]
    pub(super) coll_slot_index: std::cell::OnceCell<HashMap<Box<str>, u16>>,
}

const SLOT_INDEX_THRESHOLD: usize = 24;

impl ClassLayout {
    #[inline]
    pub(super) fn slot_of(&self, key: &str) -> Option<u16> {
        if self.keys.len() > SLOT_INDEX_THRESHOLD {
            let idx = self.slot_index.get_or_init(|| {
                self.keys
                    .iter()
                    .enumerate()
                    .map(|(i, k)| (k.as_str().into(), i as u16))
                    .collect()
            });
            return idx.get(key).copied();
        }
        self.keys.iter().position(|k| k == key).map(|i| i as u16)
    }

    #[inline]
    pub(super) fn coll_slot_of(&self, name: &str) -> Option<u16> {
        if self.coll_slots.len() > SLOT_INDEX_THRESHOLD {
            let idx = self.coll_slot_index.get_or_init(|| {
                self.coll_slots
                    .iter()
                    .enumerate()
                    .map(|(i, c)| (c.name.as_str().into(), i as u16))
                    .collect()
            });
            return idx.get(name).copied();
        }
        self.coll_slots
            .iter()
            .position(|c| c.name == name)
            .map(|i| i as u16)
    }
}

/// Opaque snapshot (see `ClassInstance::snapshot_props`/`restore_props`).
#[derive(Clone)]
pub(super) struct PropSnapshot {
    class: Option<Rc<ClassLayout>>,
    fields: Box<[Value]>,
    properties: Option<Box<PropMap>>,
    collections: Option<Box<ClassCollections>>,
}

impl ClassInstance {
    /// A bare container/struct shell with no `InstTemplate`: no slot layout
    /// and no `fields` must be created. These are synthetic classes (mailbox,
    /// semaphore, aggregate-member stubs) whose scalar members are stored in
    /// `properties` as usual.
    pub(super) fn shell(class_name: impl Into<ClassName>, creation_scope: String) -> ClassInstance {
        let extra = if creation_scope.is_empty() {
            None
        } else {
            Some(Box::new(ClassInstanceExtra {
                creation_scope,
                ..Default::default()
            }))
        };
        ClassInstance {
            class_name: class_name.into(),
            properties: None,
            extra,
            layout: None,
            fields: Box::new([]),
            collections: None,
        }
    }

    #[inline]
    pub(super) fn coll_slot_def(&self, name: &str) -> Option<(u16, &CollSlotDef)> {
        let layout = self.layout.as_deref()?;
        let slot = layout.coll_slot_of(name)?;
        Some((slot, &layout.coll_slots[slot as usize]))
    }

    #[inline]
    pub(super) fn coll_at(&self, slot: u16) -> Option<&ObjectCollection> {
        self.collections.as_deref()?.slots.get(slot as usize)
    }

    /// Note a write to collection slot `slot` in `STORE_WRITES`, by the
    /// member's name (`ClassLayout::coll_write_keys`): `coll_at_mut` and
    /// `ensure_coll_slot` are the only ways to the slots' storage, so the
    /// condition-waiter gate sees every change to an associative array, queue
    /// or array property of an object (§9.4.3, §7.8, §7.10). A slot the
    /// layout does not name notes every name.
    #[inline]
    fn note_coll_slot_write(&self, slot: u16) {
        let key = self
            .layout
            .as_deref()
            .and_then(|l| l.coll_write_keys.get(slot as usize).copied())
            .unwrap_or(NameKey::ANY);
        note_store_write(key);
    }

    #[inline]
    pub(super) fn coll_at_mut(&mut self, slot: u16) -> Option<&mut ObjectCollection> {
        self.note_coll_slot_write(slot);
        self.collections.as_deref_mut()?.slots.get_mut(slot as usize)
    }

    #[inline]
    pub(super) fn ensure_coll_slot(&mut self, slot: u16) -> &mut ObjectCollection {
        self.note_coll_slot_write(slot);
        let n = self
            .layout
            .as_deref()
            .map_or(slot as usize + 1, |l| l.coll_slots.len().max(slot as usize + 1));
        let colls = self
            .collections
            .get_or_insert_with(|| Box::new(ClassCollections::default()));
        if colls.slots.len() < n {
            colls.slots.resize_with(n, Default::default);
        }
        &mut colls.slots[slot as usize]
    }

    #[inline]
    pub(super) fn extra_coll(&self, rel: &str) -> Option<&ExtraCollection> {
        self.collections.as_deref()?.extra.get(rel)
    }

    /// A nested collection row (`aq[k]`, `pkt.q`) notes the names it is
    /// spelled from, as a runtime signal-map key does.
    #[inline]
    pub(super) fn extra_coll_mut(&mut self, rel: &str) -> Option<&mut ExtraCollection> {
        note_signal_key_write(rel);
        self.collections.as_deref_mut()?.extra.get_mut(rel)
    }

    #[inline]
    pub(super) fn extra_collection_mut_or_insert(&mut self, rel: &str) -> &mut ExtraCollection {
        note_signal_key_write(rel);
        if !self.collections.as_deref().is_some_and(|c| c.extra.contains_key(rel)) {
            // Lazy materialization of an element row (at any depth) of a
            // per-object fixed-of-collection (`dd[0]`, `two[0][5]`, `signedarr[0]`)
            // or dynamic-of-assoc (`v[0]`, `v[0][5]`) parent: seed the row's
            // collection kind and metadata from the parent's declared level so
            // GC key tracing, queue bounds, and assoc index widths resolve
            // without global class-metadata tables.
            struct Seed {
                kind: StructCollKind,
                elem_width: u32,
                string_key: bool,
                key_is_class: bool,
                assoc_index_width: Option<(u32, bool)>,
                max_size: Option<u32>,
                rows_external: bool,
                rows_assoc: bool,
                elem_dt: Option<crate::ast::types::DataType>,
                is_signed: bool,
            }
            let seed = if let Some((_, level, p, tail)) = self.coll_tail_at(rel) {
                let nested = level + 1 < p.tail_levels.len();
                let next_assoc = matches!(
                    p.tail_levels.get(level + 1),
                    Some(ExtraTailLevel::Assoc { .. })
                );
                match tail {
                    ExtraTailLevel::Assoc {
                        string_key,
                        assoc_index_width,
                        key_is_class,
                    } => Some(Seed {
                        kind: StructCollKind::Assoc,
                        elem_width: p.elem_width,
                        string_key: *string_key,
                        key_is_class: *key_is_class,
                        assoc_index_width: *assoc_index_width,
                        max_size: None,
                        rows_external: nested,
                        rows_assoc: next_assoc,
                        elem_dt: p.elem_dt.clone(),
                        is_signed: p.is_signed,
                    }),
                    ExtraTailLevel::Queue { max_size } => Some(Seed {
                        kind: StructCollKind::Queue,
                        elem_width: p.elem_width,
                        string_key: false,
                        key_is_class: false,
                        assoc_index_width: None,
                        max_size: *max_size,
                        rows_external: nested,
                        rows_assoc: next_assoc,
                        elem_dt: p.elem_dt.clone(),
                        is_signed: p.is_signed,
                    }),
                    ExtraTailLevel::Dynamic => Some(Seed {
                        kind: StructCollKind::Dynamic,
                        elem_width: p.elem_width,
                        string_key: false,
                        key_is_class: false,
                        assoc_index_width: None,
                        max_size: None,
                        rows_external: nested,
                        rows_assoc: next_assoc,
                        elem_dt: p.elem_dt.clone(),
                        is_signed: p.is_signed,
                    }),
                    ExtraTailLevel::Fixed { .. } => None,
                }
            } else {
                self.dyn_assoc_ancestor(rel).map(|(_, level, p)| {
                    let (string_key, assoc_index_width, key_is_class) = p.assoc_level_meta(level);
                    Seed {
                        kind: StructCollKind::Assoc,
                        elem_width: p.elem_width,
                        string_key,
                        key_is_class,
                        assoc_index_width,
                        max_size: None,
                        rows_external: false,
                        rows_assoc: false,
                        elem_dt: p.elem_dt.clone(),
                        is_signed: p.is_signed,
                    }
                })
            };
            let row = self
                .collections
                .get_or_insert_with(|| Box::new(ClassCollections::default()))
                .extra
                .entry(rel.to_string())
                .or_default();
            if let Some(s) = seed {
                if row.elem_width == 0 {
                    row.elem_width = s.elem_width;
                }
                row.string_key = s.string_key;
                row.key_is_class = s.key_is_class;
                row.assoc_index_width = s.assoc_index_width;
                row.max_size = s.max_size;
                row.rows_external = s.rows_external;
                row.rows_assoc = s.rows_assoc;
                if row.elem_dt.is_none() {
                    row.elem_dt = s.elem_dt;
                }
                if s.is_signed {
                    row.is_signed = true;
                }
                row.kind = Some(s.kind);
            } else {
                row.kind = Some(StructCollKind::Assoc);
            }
            row
        } else {
            self.collections
                .as_deref_mut()
                .expect("just checked")
                .extra
                .get_mut(rel)
                .expect("present")
        }
    }

    /// Resolve a `StructCollKind::Fixed` parent `(parent_rel, tail_level,
    /// parent_ec, tail_desc)` for an instance-relative row path (`dd[0]`,
    /// `two[0][5]`, `signedarr[0]`, `f4[0][1]["a"]`) when all leading fixed
    /// indices parse and lie within `parent_ec.fixed_dims`.
    #[allow(dead_code)]
    pub(super) fn fixed_tail_at<'a>(
        &'a self,
        rel: &'a str,
    ) -> Option<(&'a str, usize, &'a ExtraCollection, &'a ExtraTailLevel)> {
        self.coll_tail_at(rel)
            .filter(|(_, _, p, _)| matches!(p.kind, Some(StructCollKind::Fixed)))
    }

    /// Resolve a `tail_levels`-bearing parent (`StructCollKind::Fixed` or a
    /// `rows_external` `StructCollKind::Dynamic` / `Queue` Category B parent)
    /// `(parent_rel, tail_level, parent_ec, tail_desc)` for an
    /// instance-relative row path (`dd[0]`, `d[0]`, `ddd[0][1]`, `da2d[0][1]`,
    /// `qqq[0]`, ...), validating every leading fixed/dynamic/queue selector
    /// against its bounds/current length.
    pub(super) fn coll_tail_at<'a>(
        &'a self,
        rel: &'a str,
    ) -> Option<(&'a str, usize, &'a ExtraCollection, &'a ExtraTailLevel)> {
        let mut cur = rel;
        let mut depth = 0usize;
        loop {
            let stripped = cur.strip_suffix(']')?;
            let open = stripped.rfind('[')?;
            let parent = &stripped[..open];
            depth += 1;
            if let Some(p) = self.extra_coll(parent) {
                if matches!(p.kind, Some(StructCollKind::Fixed)) {
                    let f = p.fixed_dims.len();
                    if f == 0 || depth < f {
                        return None;
                    }
                    let mut rest = &rel[parent.len()..];
                    for &(lo, hi) in &p.fixed_dims {
                        rest = rest.strip_prefix('[')?;
                        let close = rest.find(']')?;
                        let idx_val = rest[..close].parse::<i64>().ok()?;
                        let (l, h) = (lo.min(hi), lo.max(hi));
                        if !(l..=h).contains(&idx_val) {
                            return None;
                        }
                        rest = &rest[close + 1..];
                    }
                    let level = depth - f;
                    let tail = p.tail_levels.get(level)?;
                    return Some((parent, level, p, tail));
                }
                if p.rows_external
                    && !p.tail_levels.is_empty()
                    && matches!(p.kind, Some(StructCollKind::Dynamic | StructCollKind::Queue))
                {
                    let level = depth - 1;
                    let tail = p.tail_levels.get(level)?;
                    let mut pos = parent.len();
                    let rest = &rel[pos..];
                    let seg0_open = rest.strip_prefix('[')?;
                    let seg0_close = seg0_open.find(']')?;
                    let idx0 = seg0_open[..seg0_close].parse::<u64>().ok()?;
                    if idx0 >= p.seq_len_raw() {
                        return None;
                    }
                    pos += 1 + seg0_close + 1;
                    for k in 1..depth {
                        let sub_rel = &rel[..pos];
                        let sub_rest = &rel[pos..];
                        let seg_open = sub_rest.strip_prefix('[')?;
                        let seg_close = seg_open.find(']')?;
                        let seg = &seg_open[..seg_close];
                        match &p.tail_levels[k - 1] {
                            ExtraTailLevel::Fixed { lo, hi } => {
                                let idx_val = seg.parse::<i64>().ok()?;
                                let (l, h) = ((*lo).min(*hi), (*lo).max(*hi));
                                if !(l..=h).contains(&idx_val) {
                                    return None;
                                }
                            }
                            ExtraTailLevel::Dynamic | ExtraTailLevel::Queue { .. } => {
                                let idx_k = seg.parse::<u64>().ok()?;
                                let sub_len = self
                                    .extra_coll(sub_rel)
                                    .map_or(0, ExtraCollection::seq_len_raw);
                                if idx_k >= sub_len {
                                    return None;
                                }
                            }
                            ExtraTailLevel::Assoc { .. } => {
                                if self.extra_coll(sub_rel).is_none() {
                                    return None;
                                }
                            }
                        }
                        pos += 1 + seg_close + 1;
                    }
                    return Some((parent, level, p, tail));
                }
            }
            cur = parent;
        }
    }

    /// Instance-relative `rows_external && rows_assoc` parent `(parent_rel,
    /// assoc_level, parent_ec)` for an arbitrarily nested row path (`v[0]` ->
    /// level 0, `v[0][5]` -> level 1, `dd[0]` -> level 0, `f4[0][1]["a"]` ->
    /// level 1, `qqq[0]` -> level 0, `da2d[0][1]` -> level 1). Returns `None`
    /// if no ancestor is `rows_external` with an `Assoc` tail at that level,
    /// if a fixed/dynamic selector is invalid/OOB, or if `assoc_level` exceeds
    /// the declared associative tail.
    pub(super) fn dyn_assoc_ancestor<'a>(
        &'a self,
        rel: &'a str,
    ) -> Option<(&'a str, usize, &'a ExtraCollection)> {
        if let Some((parent, level, p, tail)) = self.coll_tail_at(rel) {
            return (p.rows_external && matches!(tail, ExtraTailLevel::Assoc { .. }))
                .then_some((parent, level, p));
        }
        let mut cur = rel;
        let mut depth = 0usize;
        loop {
            let stripped = cur.strip_suffix(']')?;
            let open = stripped.rfind('[')?;
            let idx = &stripped[open + 1..];
            let parent = &stripped[..open];
            depth += 1;
            let first_row = cur;
            if let Some(p) = self.extra_coll(parent)
                && p.rows_external
                && p.rows_assoc
                && p.tail_levels.is_empty()
                && !matches!(p.kind, Some(StructCollKind::Fixed))
            {
                let is_assoc_parent = matches!(p.kind, Some(StructCollKind::Assoc));
                if !is_assoc_parent
                    && (idx.is_empty() || !idx.bytes().all(|b| b.is_ascii_digit()))
                {
                    return None;
                }
                let level = if is_assoc_parent { depth } else { depth - 1 };
                if level > p.assoc_tail_meta.len() {
                    return None;
                }
                if depth >= 2 && self.extra_coll(first_row).is_none() {
                    return None;
                }
                return Some((parent, level, p));
            }
            cur = parent;
        }
    }

    /// Resolved associative metadata `(elem_width, string_key, key_is_class,
    /// assoc_index_width)` for a materialized `extra` assoc collection OR an
    /// unmaterialized row under a `rows_external` parent.
    #[inline]
    pub(super) fn extra_assoc_meta(
        &self,
        rel: &str,
    ) -> Option<(u32, bool, bool, Option<(u32, bool)>)> {
        if let Some(ec) = self.extra_coll(rel) {
            return (matches!(ec.kind, Some(StructCollKind::Assoc))
                || matches!(ec.data, ObjectCollection::Assoc(_)))
            .then_some((
                ec.elem_width,
                ec.string_key,
                ec.key_is_class,
                ec.assoc_index_width,
            ));
        }
        if let Some((
            _,
            _,
            p,
            ExtraTailLevel::Assoc {
                string_key,
                assoc_index_width,
                key_is_class,
            },
        )) = self.coll_tail_at(rel)
        {
            return Some((p.elem_width, *string_key, *key_is_class, *assoc_index_width));
        }
        let (_, level, p) = self.dyn_assoc_ancestor(rel)?;
        if level == 0 && !matches!(p.kind, Some(StructCollKind::Fixed)) {
            return None;
        }
        let (string_key, assoc_index_width, key_is_class) = p.assoc_level_meta(level);
        Some((p.elem_width, string_key, key_is_class, assoc_index_width))
    }

    /// Resolved sequence metadata `(elem_width, max_size, is_signed, is_queue)`
    /// for a materialized `extra` queue/dynamic collection OR an unmaterialized
    /// queue/dynamic row under a `tail_levels`-bearing parent.
    #[inline]
    pub(super) fn extra_seq_meta(&self, rel: &str) -> Option<(u32, Option<u32>, bool, bool)> {
        if let Some(ec) = self.extra_coll(rel) {
            return match ec.kind {
                Some(StructCollKind::Queue) => {
                    Some((ec.elem_width, ec.max_size, ec.is_signed, true))
                }
                Some(StructCollKind::Dynamic) => Some((ec.elem_width, None, ec.is_signed, false)),
                _ => None,
            };
        }
        let (_, _, p, tail) = self.coll_tail_at(rel)?;
        match tail {
            ExtraTailLevel::Queue { max_size } => {
                Some((p.elem_width, *max_size, p.is_signed, true))
            }
            ExtraTailLevel::Dynamic => Some((p.elem_width, None, p.is_signed, false)),
            _ => None,
        }
    }

    /// Element width when `rel` is a leaf (non-`rows_external`) `Queue`/`Dynamic`
    /// collection in `extra` or an unmaterialized leaf row under `tail_levels`.
    #[inline]
    pub(super) fn extra_seq_elem_meta(&self, rel: &str) -> Option<u32> {
        if let Some(ec) = self.extra_coll(rel) {
            return (!ec.rows_external
                && matches!(
                    ec.kind,
                    Some(StructCollKind::Queue | StructCollKind::Dynamic)
                ))
            .then_some(ec.elem_width);
        }
        let (_, level, p, tail) = self.coll_tail_at(rel)?;
        (level + 1 == p.tail_levels.len()
            && matches!(tail, ExtraTailLevel::Queue { .. } | ExtraTailLevel::Dynamic))
        .then_some(p.elem_width)
    }

    /// True when `rel` is an intermediate fixed-size dimension row under a
    /// `tail_levels`-bearing parent (e.g. `da2d[0]` of `int da2d[][2][string]`).
    #[inline]
    pub(super) fn extra_tail_is_fixed(&self, rel: &str) -> bool {
        matches!(
            self.coll_tail_at(rel),
            Some((_, _, _, ExtraTailLevel::Fixed { .. }))
        )
    }

    /// Fixed outer dimensions and element width when `rel` is a `StructCollKind::Fixed`
    /// collection in `extra`.
    #[inline]
    pub(super) fn extra_fixed_dims(&self, rel: &str) -> Option<(&[(i64, i64)], u32)> {
        let ec = self.extra_coll(rel)?;
        matches!(ec.kind, Some(StructCollKind::Fixed))
            .then_some((ec.fixed_dims.as_slice(), ec.elem_width))
    }

    #[inline]
    pub(super) fn extra_fixed_scalar(&self, rel: &str) -> Option<&ExtraCollection> {
        let ec = self.extra_coll(rel)?;
        matches!(ec.kind, Some(StructCollKind::FixedScalar)).then_some(ec)
    }

    #[inline]
    pub(super) fn extra_fixed_scalar_mut(&mut self, rel: &str) -> Option<&mut ExtraCollection> {
        let ec = self.extra_coll_mut(rel)?;
        matches!(ec.kind, Some(StructCollKind::FixedScalar)).then_some(ec)
    }

    #[inline]
    pub(super) fn extra_fixed_scalar_dims(&self, rel: &str) -> Option<(&[(i64, i64)], u32)> {
        let ec = self.extra_fixed_scalar(rel)?;
        Some((ec.fixed_dims.as_slice(), ec.elem_width))
    }

    #[inline]
    pub(super) fn extra_fixed_scalar_decl_dims(&self, rel: &str) -> Option<&[(i64, i64)]> {
        let ec = self.extra_fixed_scalar(rel)?;
        if ec.fixed_decl_dims.is_empty() {
            Some(ec.fixed_dims.as_slice())
        } else {
            Some(ec.fixed_decl_dims.as_slice())
        }
    }
    
    #[inline]
    pub(super) fn extra_colls(&self) -> &std::collections::HashMap<String, ExtraCollection> {
        static EMPTY: std::sync::OnceLock<std::collections::HashMap<String, ExtraCollection>> =
            std::sync::OnceLock::new();
        self.collections
            .as_ref()
            .map_or(EMPTY.get_or_init(std::collections::HashMap::new), |c| &c.extra)
    }

    /// Drop the per-object `extra` entries satisfying `pred` (used to reset
    /// discarded dynamic-of-assoc element rows on shrink).
    /// Drop the per-object collections whose relative names match `pred`;
    /// returns how many were dropped.
    pub(super) fn extra_retain(&mut self, pred: impl Fn(&str) -> bool) -> usize {
        let Some(c) = self.collections.as_deref_mut() else {
            return 0;
        };
        let before = c.extra.len();
        c.extra.retain(|k, _| {
            let drop = pred(k);
            if drop {
                note_signal_key_write(k);
            }
            !drop
        });
        before - c.extra.len()
    }

    #[inline]
    pub(super) fn extra_seq_coll(&self, rel: &str) -> Option<&VecDeque<Value>> {
        let ec = self.extra_coll(rel)?;
        if let ObjectCollection::Seq(q) = &ec.data {
            Some(q)
        } else {
            None
        }
    }

    #[inline]
    pub(super) fn extra_seq_coll_mut(&mut self, rel: &str) -> Option<&mut VecDeque<Value>> {
        let ec = self.extra_coll_mut(rel)?;
        if let ObjectCollection::Seq(q) = &mut ec.data {
            Some(q)
        } else {
            None
        }
    }

    #[inline]
    pub(super) fn extra_seq_coll_or_default(&mut self, rel: &str) -> &mut VecDeque<Value> {
        let ec = self.extra_collection_mut_or_insert(rel);
        if !matches!(ec.data, ObjectCollection::Seq(_)) {
            ec.data = ObjectCollection::Seq(VecDeque::new());
        }
        match &mut ec.data {
            ObjectCollection::Seq(q) => q,
            _ => unreachable!(),
        }
    }

    #[inline]
    pub(super) fn extra_seq_len(&self, rel: &str) -> usize {
        self.extra_seq_coll(rel).map_or(0, VecDeque::len)
    }

    #[inline]
    pub(super) fn assoc_coll(&self, slot: u16) -> Option<&super::assoc_store::AssocTable> {
        match self.coll_at(slot)? {
            ObjectCollection::Assoc(t) => Some(t),
            _ => None,
        }
    }

    #[inline]
    pub(super) fn assoc_coll_mut(
        &mut self,
        slot: u16,
    ) -> Option<&mut super::assoc_store::AssocTable> {
        match self.coll_at_mut(slot)? {
            ObjectCollection::Assoc(t) => Some(t),
            _ => None,
        }
    }

    #[inline]
    pub(super) fn assoc_coll_or_default(
        &mut self,
        slot: u16,
    ) -> &mut super::assoc_store::AssocTable {
        let entry = self.ensure_coll_slot(slot);
        if !matches!(entry, ObjectCollection::Assoc(_)) {
            *entry = ObjectCollection::Assoc(Box::default());
        }
        match entry {
            ObjectCollection::Assoc(t) => t,
            _ => unreachable!(),
        }
    }

    #[inline]
    pub(super) fn take_assoc_coll(&mut self, slot: u16) -> Option<super::assoc_store::AssocTable> {
        let entry = self.coll_at_mut(slot)?;
        if !matches!(entry, ObjectCollection::Assoc(_)) {
            return None;
        }
        match std::mem::take(entry) {
            ObjectCollection::Assoc(t) => Some(*t),
            _ => unreachable!(),
        }
    }

    #[inline]
    pub(super) fn set_assoc_coll(&mut self, slot: u16, table: super::assoc_store::AssocTable) {
        *self.ensure_coll_slot(slot) = ObjectCollection::Assoc(Box::new(table));
    }

    #[inline]
    pub(super) fn seq_coll(&self, slot: u16) -> Option<&VecDeque<Value>> {
        match self.coll_at(slot)? {
            ObjectCollection::Seq(q) => Some(q),
            _ => None,
        }
    }

    #[inline]
    pub(super) fn seq_coll_mut(&mut self, slot: u16) -> Option<&mut VecDeque<Value>> {
        match self.coll_at_mut(slot)? {
            ObjectCollection::Seq(q) => Some(q),
            _ => None,
        }
    }

    #[inline]
    pub(super) fn seq_coll_or_default(&mut self, slot: u16) -> &mut VecDeque<Value> {
        let entry = self.ensure_coll_slot(slot);
        if !matches!(entry, ObjectCollection::Seq(_)) {
            *entry = ObjectCollection::Seq(VecDeque::new());
        }
        match entry {
            ObjectCollection::Seq(q) => q,
            _ => unreachable!(),
        }
    }

    #[inline]
    pub(super) fn seq_len(&self, slot: u16) -> usize {
        self.seq_coll(slot).map_or(0, VecDeque::len)
    }

    #[inline]
    pub(super) fn fixed_coll(&self, slot: u16) -> Option<(i64, &[Value])> {
        match self.coll_at(slot)? {
            ObjectCollection::Fixed { lo, elems } => Some((*lo, elems.as_ref())),
            _ => None,
        }
    }

    #[inline]
    pub(super) fn fixed_coll_or_init(
        &mut self,
        slot: u16,
        lo: i64,
        len: usize,
        fill: &Value,
    ) -> &mut [Value] {
        let entry = self.ensure_coll_slot(slot);
        if !matches!(entry, ObjectCollection::Fixed { .. }) {
            *entry = ObjectCollection::Fixed {
                lo,
                elems: vec![fill.clone(); len].into_boxed_slice(),
            };
        }
        match entry {
            ObjectCollection::Fixed { elems, .. } => elems.as_mut(),
            _ => unreachable!(),
        }
    }

    #[inline]
    pub(super) fn creation_scope(&self) -> &str {
        self.extra
            .as_deref()
            .map_or("", |e| e.creation_scope.as_str())
    }

    #[inline]
    pub(super) fn spec(&self) -> Option<&(String, String)> {
        self.extra.as_deref().and_then(|e| e.spec.as_ref())
    }

    #[inline]
    pub(super) fn set_spec(&mut self, spec: Option<(String, String)>) {
        if spec.is_none() {
            if let Some(extra) = &mut self.extra {
                extra.spec = None;
                if extra.is_empty() {
                    self.extra = None;
                }
            }
        } else {
            self.extra.get_or_insert_with(Default::default).spec = spec;
        }
    }

    #[inline]
    pub(super) fn type_bindings(&self) -> &HashMap<String, String> {
        self.extra
            .as_deref()
            .map_or(&*EMPTY_TYPE_BINDINGS, |e| &e.type_bindings)
    }

    #[inline]
    pub(super) fn type_bindings_mut(&mut self) -> &mut HashMap<String, String> {
        &mut self
            .extra
            .get_or_insert_with(Default::default)
            .type_bindings
    }

    /// Read instance property `key`.
    /// Slotted scalar properties live in `fields[slot]` (with zero map
    /// seeding on construction, zero map mirroring on store, and zero map
    /// lookup on read). Unslotted keys (value/localparams, `<prop>.<member>`
    /// struct cells, `layout == None` shells, and chains whose param/property
    /// names collide) live in `properties`.
    #[inline]
    pub(super) fn read_prop(&self, key: &str) -> Option<&Value> {
        if let Some(slot) = self.slot_for_key(key) {
            return Some(&self.fields[slot as usize]);
        }
        self.properties.as_deref()?.0.get(key)
    }

    /// O(1) slot-hinted read for bytecode `LoadClassMember`: checks `slot_hint`
    /// directly before falling back to linear key lookup / unslotted map.
    #[inline]
    pub(super) fn read_prop_hinted(&self, key: &str, slot_hint: u16) -> Option<&Value> {
        if slot_hint != u16::MAX
            && let Some(l) = self.layout.as_deref()
            && l.keys
                .get(slot_hint as usize)
                .is_some_and(|k| k.as_str() == key)
        {
            return Some(&self.fields[slot_hint as usize]);
        }
        self.read_prop(key)
    }

    /// Insert an inherently unslotted key (class value/localparam, unpacked-
    /// struct `<prop>.<member>` cell, synthetic `m_type`, or `property_seed_keys`
    /// interleaved fallback) into the instance's side map.
    #[inline]
    pub(super) fn insert_unslotted_prop(&mut self, key: String, value: Value) {
        self.properties
            .get_or_insert_with(Default::default)
            .insert(key, value);
    }

    /// Read an unslotted key directly from the side map.
    #[inline]
    pub(super) fn get_unslotted_prop(&self, key: &str) -> Option<&Value> {
        self.properties.as_deref()?.0.get(key)
    }

    /// Borrow the underlying unslotted property map, if allocated.
    #[inline]
    pub(super) fn unslotted_props_map(&self) -> Option<&HashMap<String, Value>> {
        self.properties.as_deref().map(|p| &p.0)
    }

    /// Mutably borrow an unslotted key directly from the side map (noting the
    /// write gate).
    #[inline]
    pub(super) fn get_unslotted_prop_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.properties.as_deref_mut()?.get_mut(key)
    }

    /// Total key string bytes still carried in the unslotted side map (heap
    /// census reporting).
    #[inline]
    pub(super) fn unslotted_key_bytes(&self) -> usize {
        self.properties.as_deref().map_or(0, |p| {
            p.0.keys()
                .filter(|k| self.slot_for_key(k).is_none())
                .map(|k| k.len())
                .sum()
        })
    }

    /// Return the slot index for `key` when it has a slot in the instance's
    /// layout (callers index `fields[slot]` directly), else `None` (callers
    /// fall back to the `properties` side map). See `write_prop` for updates.
    #[inline]
    pub(super) fn slot_for_key(&self, key: &str) -> Option<u16> {
        self.layout.as_ref().and_then(|l| l.slot_of(key))
    }

    /// Whether instance property `key` is present, whether it owns a slot in
    /// `fields` or lives only in the `properties` side map.
    #[inline]
    pub(super) fn contains_prop(&self, key: &str) -> bool {
        self.slot_for_key(key).is_some()
            || self
                .properties
                .as_deref()
                .is_some_and(|p| p.0.contains_key(key))
    }

    /// Opaque snapshot of BOTH stores for a `ClassInstance`: the slot-indexed
    /// `fields` box and the `properties` side map. Used by constraint solves /
    /// rejection sampling that must roll an instance back to a pre-solve state;
    /// restoring the side map alone would leave `fields` holding failed
    /// trial-candidate values. The snapshot carries `class` as an identity tag
    /// so a restore on a recycled handle is refused.
    #[inline]
    pub(super) fn snapshot_props(&self) -> PropSnapshot {
        PropSnapshot {
            class: self.layout.clone(),
            fields: self.fields.clone(),
            properties: self.properties.clone(),
            collections: self.collections.clone(),
        }
    }

    /// Restore both stores to a snapshot. Refuses to overwrite an instance
    /// whose class identity changed since the snapshot (defensive guard;
    /// callers snapshot and restore the same handle within a solve).
    #[inline]
    pub(super) fn restore_props(&mut self, snap: &PropSnapshot) {
        if self.layout.as_ref().map(Rc::as_ptr) != snap.class.as_ref().map(Rc::as_ptr) {
            return;
        }
        self.fields = snap.fields.clone();
        self.properties = snap.properties.clone();
        self.collections = snap.collections.clone();
        // Any property or collection may have changed.
        note_store_write(NameKey::ANY);
    }

    /// Unslotted side-map `(key, &value)` entries (and all entries for a
    /// `layout == None` shell), zero-allocation.
    #[inline]
    pub(super) fn unslotted_props(&self) -> impl Iterator<Item = (&str, &Value)> + '_ {
        self.properties.as_deref().into_iter().flat_map(move |props| {
            props.iter().filter_map(move |(k, v)| {
                let shadowed = self
                    .layout
                    .as_deref()
                    .is_some_and(|l| l.slot_of(k).is_some());
                (!shadowed).then_some((k.as_str(), v))
            })
        })
    }

    /// Yield every `(key, &value)` property the instance owns, in slot order
    /// for slotted scalar properties followed by the unslotted side-map entries
    /// (unslotted struct cells, value/localparams, and `layout == None`
    /// shells). Zero-allocation iterator.
    #[inline]
    pub(super) fn iter_props(&self) -> impl Iterator<Item = (&str, &Value)> + '_ {
        let slotted = self.layout.as_deref().into_iter().flat_map(move |l| {
            l.keys
                .iter()
                .enumerate()
                .map(move |(i, k)| (k.as_str(), &self.fields[i]))
        });
        slotted.chain(self.unslotted_props())
    }

    /// The keys of every property the instance owns (see `iter_props`).
    #[inline]
    pub(super) fn prop_keys(&self) -> impl Iterator<Item = &str> + '_ {
        self.iter_props().map(|(k, _)| k)
    }

    /// Write instance property `key`.
    /// Slotted scalar properties update `fields[slot]` directly with zero
    /// `String` allocation and zero `HashMap` insert; unslotted keys
    /// (value/localparams, unpacked-struct `<prop>.<member>` cells, and
    /// `layout == None` shells) write into `properties`.
    #[inline]
    pub(super) fn write_prop(&mut self, key: &str, value: Value) -> bool {
        if let Some(slot) = self.slot_for_key(key) {
            let write_key = self.layout.as_ref().unwrap().write_keys[slot as usize];
            note_store_write(write_key);
            self.fields[slot as usize] = value;
            true
        } else {
            note_store_write(name_key(key));
            self.properties
                .get_or_insert_with(Default::default)
                .0
                .insert(key.to_string(), value);
            false
        }
    }

    /// Fit `val` using the precomputed `SlotFit` for slotted property `key`.
    /// Returns `None` if `key` is unslotted or requires dynamic parameter lookup.
    #[inline]
    pub(super) fn fit_slotted(&self, key: &str, val: &Value) -> Option<Value> {
        let slot = self.slot_for_key(key)?;
        self.layout.as_ref()?.fits[slot as usize].apply(val)
    }

    /// Fit and write slotted property `key` in one lookup with zero
    /// `module.classes` traversal and zero `String` allocation. Returns `false`
    /// when `key` is unslotted or `SlotFit::Dynamic`.
    #[inline]
    pub(super) fn fit_and_write_slotted(&mut self, key: &str, val: &Value) -> bool {
        let Some(slot) = self.slot_for_key(key) else {
            return false;
        };
        let (fit, write_key) = {
            let layout = self.layout.as_ref().unwrap();
            (layout.fits[slot as usize], layout.write_keys[slot as usize])
        };
        let Some(fitted) = fit.apply(val) else {
            return false;
        };
        note_store_write(write_key);
        self.fields[slot as usize] = fitted;
        true
    }

    /// O(1) slot-hinted fit-and-write for bytecode `StoreClassMember`: avoids
    /// scanning `layout.keys` when `slot_hint` matches `key`.
    #[inline]
    pub(super) fn fit_and_write_slotted_hinted(
        &mut self,
        key: &str,
        slot_hint: u16,
        val: &Value,
    ) -> bool {
        if slot_hint != u16::MAX
            && let Some(layout) = self.layout.as_deref()
            && layout
                .keys
                .get(slot_hint as usize)
                .is_some_and(|k| k.as_str() == key)
        {
            let slot = slot_hint as usize;
            let (fit, write_key) = (layout.fits[slot], layout.write_keys[slot]);
            let Some(fitted) = fit.apply(val) else {
                return false;
            };
            note_store_write(write_key);
            self.fields[slot] = fitted;
            return true;
        }
        self.fit_and_write_slotted(key, val)
    }

    /// Resize an existing scalar property's packed width in place (e.g.
    /// `scan_prop_widths` re-resolving a property whose range mentions a class
    /// parameter after the specialization's value params are known).
    pub(super) fn resize_prop(&mut self, key: &str, w: u32) {
        if let Some(slot) = self.slot_for_key(key) {
            let f = &mut self.fields[slot as usize];
            if !f.is_real && f.width != w {
                *f = f.clone().resize(w);
            }
        } else if let Some(props) = self.properties.as_deref_mut()
            && let Some(v) = props.0.get_mut(key)
        {
            if !v.is_real && v.width != w {
                *v = v.clone().resize(w);
            }
        }
    }

    /// Remove instance property `key`. A slotted scalar still owns its slot
    /// in `fields` (removal drops any side-map override); an unslotted key is
    /// removed from `properties`.
    pub(super) fn remove_prop(&mut self, key: &str) {
        if let Some(slot) = self.slot_for_key(key) {
            note_store_write(self.layout.as_ref().unwrap().write_keys[slot as usize]);
        } else {
            note_store_write(name_key(key));
        }
        if let Some(props) = self.properties.as_deref_mut() {
            props.0.remove(key);
            if props.0.is_empty() {
                self.properties = None;
            }
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct InstTemplate {
    /// §8.7. A root class without declaration initializers needs only
    /// its constructor body, if present. Never cache actuals or handles.
    pub(super) root_without_initializers: bool,
    pub(super) has_constructor: bool,
    pub(super) scan_prop_widths: bool,
    pub(super) chain: Vec<Arc<crate::compiler::elaborate::ElaboratedClass>>,
    /// Pre-seeded scalar/handle property map for the chain (cloned in one
    /// allocation per `new()` instead of inserting property-by-property).
    /// Populated only when `property_seed_keys.is_some()` (classes where a
    /// descendant property hides an ancestor parameter); otherwise `layout`
    /// holds all keys and defaults.
    pub(super) base_props: Option<HashMap<String, Value>>,
    /// Per-class keys into `base_props` when a descendant property hides an
    /// ancestor parameter. Such chains need property/parameter interleaving.
    pub(super) property_seed_keys: Option<Vec<Vec<String>>>,
    /// Property names redeclared along the chain (`seed & 3 == 2`).
    pub(super) shadowed_props: Vec<String>,
    /// Whether any class in `chain` has `param_defaults` (value parameters).
    pub(super) has_value_params: bool,
    /// The `(chain index, property)` pairs, in the registration loop's
    /// order, that the type-parameter-bound collection registration can
    /// claim: a declared type name and no queue, associative, fixed,
    /// multi-dimensional or static collection property of the class.
    pub(super) coll_candidates: Vec<(usize, String)>,
    /// §7.2.2 member defaults of the chain's UNPACKED-struct properties
    /// (`dflt_t d;` with `typedef struct { int a = 3; } dflt_t`): the cell
    /// key `<prop>.<member>`, the default expression and the member's type,
    /// root class first so a derived class's property wins.
    pub(super) struct_defaults: Vec<(String, Expression, DataType)>,
    /// §6.8 / §7.2: the initial member cells of the chain's UNPACKED-struct
    /// properties (`st_t st;`), keyed `<prop>.<member>`: x for a 4-state
    /// member, 0 for a 2-state one. `struct_defaults` applies on top.
    pub(super) struct_cells: Vec<(String, Value)>,
    /// Shared slot-indexed field layout of the chain's instance properties.
    pub(super) layout: std::rc::Rc<ClassLayout>,
}

/// Width of a spec fragment naming a DIMENSIONED vector type —
/// `bit[7:0]`, `logic signed[3:0][7:0]` — as `data_type_to_spec_fragment`
/// renders it for a `P#(bit [7:0])` specialization. Keyword-only fragments
/// are `atom_type_keyword_width`'s job; anything else declines.
pub(super) fn vector_fragment_width(frag: &str) -> Option<u32> {
    let rest = frag
        .strip_prefix("bit")
        .or_else(|| frag.strip_prefix("logic"))
        .or_else(|| frag.strip_prefix("reg"))?;
    let rest = rest
        .trim_start()
        .strip_prefix("unsigned")
        .or_else(|| rest.trim_start().strip_prefix("signed"))
        .unwrap_or(rest)
        .trim();
    if !rest.starts_with('[') {
        return None;
    }
    let mut width: u64 = 1;
    for dim in rest.split(']').filter(|d| !d.trim().is_empty()) {
        let inner = dim.trim().strip_prefix('[')?;
        let (l, r) = inner.split_once(':')?;
        let (l, r) = (l.trim().parse::<i64>().ok()?, r.trim().parse::<i64>().ok()?);
        width = width.checked_mul((l - r).unsigned_abs() + 1)?;
    }
    u32::try_from(width).ok()
}

/// Single packed dimension `(left, right)` of a spec fragment naming a 1-D
/// vector type — `bit[0:7]`, `logic signed[7:4]` — mirroring
/// `vector_fragment_width`. Multi-dimensional or un-ranged fragments return
/// `None`.
pub(super) fn vector_fragment_single_dim(frag: &str) -> Option<(i64, i64)> {
    let rest = frag
        .strip_prefix("bit")
        .or_else(|| frag.strip_prefix("logic"))
        .or_else(|| frag.strip_prefix("reg"))?;
    let rest = rest
        .trim_start()
        .strip_prefix("unsigned")
        .or_else(|| rest.trim_start().strip_prefix("signed"))
        .unwrap_or(rest)
        .trim();
    let inner = rest.strip_prefix('[')?.strip_suffix(']')?;
    if inner.contains('[') || inner.contains(']') {
        return None;
    }
    let (l, r) = inner.split_once(':')?;
    Some((l.trim().parse::<i64>().ok()?, r.trim().parse::<i64>().ok()?))
}

/// Parse `<base>[<idx>]` and resolve via the compact 1D-array map.
/// Free function so it can be shared between the `&self` resolver on
/// Simulator and the `&[Value]`-borrowed `exec_insns_isolated` path that
/// runs on separate threads.
/// Self-determined bit width of a built-in type keyword, for `$bits(<type>)`
/// where the type parses as a bare identifier (§6.11, §20.6.2). Returns None
/// for non-type names so a same-named signal/typedef path is used instead.
pub(super) fn atom_type_keyword_width(name: &str) -> Option<u32> {
    let name = name
        .trim()
        .strip_suffix(" unsigned")
        .or_else(|| name.trim().strip_suffix(" signed"))
        .unwrap_or(name.trim())
        .trim_end();
    Some(match name {
        "integer" | "int" => 32,
        "shortint" => 16,
        "longint" | "time" | "real" | "realtime" => 64,
        "shortreal" => 32,
        "byte" => 8,
        "bit" | "logic" | "reg" => 1,
        _ => return None,
    })
}

/// IEEE 1800-2017 §18.4: where a member of an aggregate (struct/union) CLASS
/// property actually lives. The layout may use the object heap or the
/// instance-scoped signal store.
#[derive(Debug, Clone)]
pub(super) enum ClassAggRef {
    /// Member of a PACKED struct/union — a bit slice `[off +: w]` of the
    /// property's raw `total`-bit integral value. Union members all sit at
    /// `off == 0` and therefore alias one another (§7.3.1).
    Packed {
        handle: usize,
        prop: String,
        off: u32,
        w: u32,
        total: u32,
        /// §7.2.1: a 2-state member of a 4-state struct — its reads and
        /// writes convert x/z to 0.
        two_state: bool,
        /// §7.2.1: a whole member declared signed reads signed.
        signed: bool,
    },
    /// Member of an UNPACKED struct — its own cell, keyed `<prop>.<member>`.
    Unpacked { handle: usize, key: String, w: u32 },
    /// Member of a fully indexed multidimensional fixed struct array.
    Flat { handle: usize, key: String, w: u32 },
    /// A bit SLICE of one per-instance cell of an unpacked-struct property
    /// member: `[off +: w]` of the cell's `cell_w` bits. This is how a
    /// PACKED-ARRAY member of an unpacked struct is addressed (the whole
    /// array is one cell, §7.4.1 slot math picks the element) and how a
    /// part-select slices an element of an unpacked-array member.
    UnpackedSlice {
        handle: usize,
        key: String,
        off: u32,
        w: u32,
        cell_w: u32,
    },
}

/// Where a `class_packed_operand` value lives: the whole property, or an
/// element of its unpacked dimension(s) under the per-instance key
/// `<h>#<prop>[k]...` — the write counterpart splices back there.
#[derive(Clone, Debug)]
pub(super) enum ClassPackedStore {
    Prop,
    ElemSuffix(String),
}

/// One step of a member/select chain being resolved into class aggregate
/// storage: a named member, a constant index, or a part-select.
#[derive(Debug, Clone)]
pub(super) enum MemberSel {
    Member(String),
    Index(i64),
    Range { kind: RangeKind, l: i64, r: i64 },
}

/// One step of a member/select chain, UNEVALUATED — [`class_member_select_ref`]
/// resolves the receiver/property boundary before any index expression is
/// evaluated, so a chain rooted at no struct-valued class property never
/// pays for its selects.
#[derive(Clone, Copy)]
pub(super) enum PendingSel<'a> {
    Member(&'a str),
    Index(&'a Expression),
    Range {
        kind: RangeKind,
        left: &'a Expression,
        right: &'a Expression,
    },
}

/// How one select of a chain addresses the packed value it is applied to
/// (see [`Simulator::packed_hops`]), before any index is evaluated.
#[derive(Debug, Clone, Copy)]
pub(super) enum PackedHop {
    /// A packed dimension declared `[l:r]` of elements `ew` bits wide.
    /// §7.4.1: the left bound labels the most significant element.
    Dim { l: i64, r: i64, ew: u32 },
    /// A member of a packed struct or union, `off` bits above its LSB and
    /// `w` bits wide.
    Field { off: u32, w: u32 },
}

/// The §7.8 collection kind of an unpacked-struct member whose declarator
/// carries an unsized `[]`, queue `[$]` or associative `[k]` dimension.
/// (Distinct from the rand-collection [`CollKind`]: this one separates the
/// queue and dynamic registrations.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum StructCollKind {
    Dynamic,
    Queue,
    Assoc,
    Fixed,
    FixedScalar,
}

/// IEEE 1800-2017 §18.4: a constraint target that is not a bare rand property
/// of the object being solved.
#[derive(Debug, Clone)]
pub(super) enum RandMemberTarget {
    /// A member of an aggregate (struct/union) rand property.
    Agg(ClassAggRef),
    /// A property of a `rand` OBJECT HANDLE — solved concurrently with the
    /// enclosing object (the handle itself is never written).
    Sub(usize, String),
}

// Per-thread path of value-parameter names currently being resolved by
// `Simulator::resolve_value_param_from_spec`. Used to break cyclic value-param
// references (a specialization argument that names a value param of the same
// class, which would otherwise recurse infinitely and overflow the stack).
thread_local! {
    pub(super) static VALPARAM_RESOLVING: std::cell::RefCell<Vec<String>> =
        std::cell::RefCell::new(Vec::new());
}

/// Cached specialized declared type for a class-local typedef used on a
/// method-local collection element (§7.2.1, §7.4, §8.25, #1756).
pub(super) struct DeclTypeMemoEntry {
    pub(super) spec: Option<(String, String)>,
    pub(super) spec_scope: Vec<(String, String)>,
    pub(super) inst_params: Vec<(String, Value)>,
    pub(super) result: Option<std::rc::Rc<crate::ast::types::DataType>>,
}

/// Drop guard that pops the last entry from `VALPARAM_RESOLVING` when it goes
/// out of scope, ensuring the path is unwound on every return path (including
/// `?` early returns) from `resolve_value_param_from_spec`.
pub(super) struct ValparamResolveGuard;

impl Drop for ValparamResolveGuard {
    fn drop(&mut self) {
        VALPARAM_RESOLVING.with(|r| r.borrow_mut().pop());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slot layout resolves a shadowed `Base::v` vs the derived class's own
    /// `v` to DISTINCT slots, and each slot carries the pre-folded constant
    /// default in slot order.
    #[test]
    fn class_layout_resolves_shadowed_members_to_distinct_slots() {
        // Root-first order is how `inst_template` records layout pairs.
        let layout = ClassLayout {
            class_id: ClassId(1),
            class_name: ClassName::new("Derived"),
            keys: vec![
                "z".to_string(),
                "Base::v".to_string(), // shadowed: the base declares it too
                "w".to_string(),
                "v".to_string(), // Derived's own redeclaration
            ],
            defaults: vec![
                Value::zero(8),
                Value::from_u64(1, 8),
                Value::from_u64(2, 8),
                Value::from_u64(3, 8),
            ],
            write_keys: vec![
                name_key("z"),
                name_key("v"), // unqualified: shadowed Base::v wakes wait(v)
                name_key("w"),
                name_key("v"),
            ],
            fits: vec![SlotFit::Dynamic; 4],
            handle_slots: Box::new([]),
            type_param_slots: Box::new([]),
            has_type_param_props: false,
            coll_slots: Vec::new(),
            coll_write_keys: Vec::new(),
            meta_id: std::cell::Cell::new(0),
            slot_index: std::cell::OnceCell::new(),
            coll_slot_index: std::cell::OnceCell::new(),
        };
        // Shadowed Base::v must wake the SAME waiters as the unqualified name.
        assert_eq!(layout.write_keys[1], name_key("v"));
        assert_ne!(layout.write_keys[1], name_key("Base::v"));
        let base_v = layout.slot_of("Base::v");
        let derived_v = layout.slot_of("v");
        let base_slot = base_v.expect("shadowed Base::v must have a slot") as usize;
        let derived_slot = derived_v.expect("Derived::v must have a slot") as usize;
        assert_ne!(
            base_slot, derived_slot,
            "shadowed and derived v must NOT share a slot"
        );
        assert_eq!(layout.defaults[base_slot].to_u64(), Some(1), "Base::v slot holds its base default");
        assert_eq!(
            layout.defaults[derived_slot].to_u64(),
            Some(3),
            "Derived v slot holds the derived default"
        );
        assert_eq!(layout.slot_of("z"), Some(0));
        assert_eq!(layout.slot_of("w"), Some(2));
        assert_eq!(layout.slot_of("missing"), None);
    }

    /// `read_prop` routes a slotted key to `fields[slot]` (the single source of
    /// truth) and falls back to the `properties` map only when an unslotted
    /// override/entry exists; `slot_for_key`/`shell` behave as the construction
    /// and container-stub paths expect.
    #[test]
    fn instance_read_prop_prefers_slot_fields_with_map_fallback() {
        let layout = ClassLayout {
            class_id: ClassId(1),
            class_name: ClassName::new("Derived"),
            keys: vec!["x".to_string(), "Y::w".to_string()],
            defaults: vec![Value::from_u64(7, 8), Value::from_u64(9, 16)],
            write_keys: vec![name_key("x"), name_key("w")],
            fits: vec![SlotFit::Dynamic; 2],
            handle_slots: Box::new([]),
            type_param_slots: Box::new([]),
            has_type_param_props: false,
            coll_slots: Vec::new(),
            coll_write_keys: Vec::new(),
            meta_id: std::cell::Cell::new(0),
            slot_index: std::cell::OnceCell::new(),
            coll_slot_index: std::cell::OnceCell::new(),
        };
        // A real object: layout attached, fields seeded from the defaults.
        let mut obj = ClassInstance::shell("C".to_string(), String::new());
        obj.layout = Some(std::rc::Rc::new(layout));
        obj.fields = obj
            .layout
            .as_ref()
            .unwrap()
            .defaults
            .clone()
            .into_boxed_slice();
        // A non-slotted key (e.g. an unpacked-struct cell) lives in `properties`.
        obj.insert_unslotted_prop("x.a".to_string(), Value::from_u64(3, 8));

        assert_eq!(obj.slot_for_key("x"), Some(0));
        assert_eq!(obj.read_prop("x").and_then(|v| v.to_u64()), Some(7));
        assert_eq!(obj.slot_for_key("Y::w"), Some(1));
        assert_eq!(obj.read_prop("Y::w").and_then(|v| v.to_u64()), Some(9));
        // Non-slotted key: falls back to the map, not `fields`.
        assert_eq!(obj.slot_for_key("x.a"), None);
        assert_eq!(obj.read_prop("x.a").and_then(|v| v.to_u64()), Some(3));
        // Missing key routes to neither.
        assert_eq!(obj.read_prop("nope"), None);

        // A shell (mailbox/struct stub) has no layout and no fields.
        let shell = ClassInstance::shell("mailbox".to_string(), String::new());
        assert_eq!(shell.slot_for_key("anything"), None);
        assert_eq!(shell.read_prop("anything"), None);
        assert_eq!(shell.fields.len(), 0);
    }

    #[test]
    fn fields_authoritative_and_checkpoint_roundtrip() {
        let layout = std::rc::Rc::new(ClassLayout {
            class_id: ClassId(2),
            class_name: ClassName::new("C"),
            keys: vec!["x".to_string(), "Y::w".to_string()],
            defaults: vec![Value::from_u64(7, 8), Value::from_u64(9, 16)],
            write_keys: vec![name_key("x"), name_key("w")],
            fits: vec![SlotFit::Dynamic; 2],
            handle_slots: Box::new([]),
            type_param_slots: Box::new([]),
            has_type_param_props: false,
            coll_slots: Vec::new(),
            coll_write_keys: Vec::new(),
            meta_id: std::cell::Cell::new(0),
            slot_index: std::cell::OnceCell::new(),
            coll_slot_index: std::cell::OnceCell::new(),
        });
        let mut obj = ClassInstance::shell("C".to_string(), String::new());
        obj.fields = layout.defaults.clone().into_boxed_slice();
        obj.layout = Some(layout);

        // Slotted write mutates `fields[slot]` with zero map allocation.
        assert!(obj.write_prop("x", Value::from_u64(42, 8)));
        assert_eq!(obj.fields[0].to_u64(), Some(42));
        assert_eq!(obj.read_prop("x").and_then(|v| v.to_u64()), Some(42));
        assert!(obj.properties.is_none());
        assert_eq!(obj.unslotted_key_bytes(), 0);

        // Non-slotted struct cell lives in `properties`.
        obj.insert_unslotted_prop("x.a".to_string(), Value::from_u64(3, 8));
        assert_eq!(obj.unslotted_key_bytes(), 3);
        assert_eq!(obj.read_prop("x.a").and_then(|v| v.to_u64()), Some(3));
        let props: Vec<(&str, Option<u64>)> = obj
            .iter_props()
            .into_iter()
            .map(|(k, v)| (k, v.to_u64()))
            .collect();
        assert_eq!(
            props,
            vec![("x", Some(42)), ("Y::w", Some(9)), ("x.a", Some(3))]
        );

        // Populate per-object collection slots (Assoc, Seq, Fixed) and verify
        // direct bincode roundtrip + layout reattachment preserves fields,
        // unslotted properties, and collections without touching `properties`.
        use super::super::assoc_store::{AssocEntry, AssocKey};
        let key = AssocKey::from_unsigned_words(vec![10]);
        obj.assoc_coll_or_default(0)
            .entries
            .insert(key.clone(), AssocEntry::Scalar(Value::from_u64(99, 32)));
        obj.seq_coll_or_default(1).push_back(Value::from_u64(7, 32));
        obj.fixed_coll_or_init(2, 1, 2, &Value::zero(8))[1] = Value::from_u64(0x5a, 8);

        let bytes = bincode::serde::encode_to_vec(&obj, bincode::config::standard())
            .expect("serialize ClassInstance");
        let (mut restored, _): (ClassInstance, usize) =
            bincode::serde::decode_from_slice(&bytes, bincode::config::standard())
                .expect("deserialize ClassInstance");
        assert!(restored.layout.is_none());
        restored.layout = obj.layout.clone();

        assert!(restored.get_unslotted_prop("x").is_none());
        assert_eq!(
            restored.get_unslotted_prop("x.a").and_then(|v| v.to_u64()),
            Some(3)
        );
        assert_eq!(restored.read_prop("x").and_then(|v| v.to_u64()), Some(42));
        assert_eq!(restored.read_prop("Y::w").and_then(|v| v.to_u64()), Some(9));
        assert_eq!(
            restored
                .assoc_coll(0)
                .and_then(|t| t.entries.get(&key))
                .and_then(|e| match e {
                    AssocEntry::Scalar(v) => v.to_u64(),
                    _ => None,
                }),
            Some(99)
        );
        assert_eq!(
            restored
                .seq_coll(1)
                .and_then(|q| q.front())
                .and_then(|v| v.to_u64()),
            Some(7)
        );
        assert_eq!(
            restored
                .fixed_coll(2)
                .and_then(|(lo, elems)| (lo == 1).then(|| elems[1].to_u64()).flatten()),
            Some(0x5a)
        );
    }

    #[test]
    fn slot_fit_applies_width_signedness_real_and_two_state() {
        let layout = std::rc::Rc::new(ClassLayout {
            class_id: ClassId(2),
            class_name: ClassName::new("C"),
            keys: vec![
                "byte_s".to_string(),
                "pass_real".to_string(),
                "dyn_t".to_string(),
            ],
            defaults: vec![Value::zero(8), Value::from_f64(0.0), Value::zero(32)],
            write_keys: vec![name_key("byte_s"), name_key("pass_real"), name_key("dyn_t")],
            fits: vec![
                SlotFit::Fixed {
                    width: 8,
                    is_signed: true,
                    is_two_state: true,
                },
                SlotFit::Fixed {
                    width: 0,
                    is_signed: false,
                    is_two_state: false,
                },
                SlotFit::Dynamic,
            ],
            handle_slots: Box::new([]),
            type_param_slots: Box::new([]),
            has_type_param_props: false,
            coll_slots: Vec::new(),
            coll_write_keys: Vec::new(),
            meta_id: std::cell::Cell::new(0),
            slot_index: std::cell::OnceCell::new(),
            coll_slot_index: std::cell::OnceCell::new(),
        });
        let mut obj = ClassInstance::shell("C".to_string(), String::new());
        obj.fields = layout.defaults.clone().into_boxed_slice();
        obj.layout = Some(layout);

        // Integral truncation + signedness + 2-state X/Z drop.
        assert!(obj.fit_and_write_slotted("byte_s", &Value::from_u64(0x1ff, 16)));
        assert_eq!(obj.fields[0].width, 8);
        assert!(obj.fields[0].is_signed);
        assert_eq!(obj.fields[0].to_u64(), Some(0xff));

        let mut xz = Value::new(16); // all X
        xz.set_bit(0, LogicBit::One);
        assert!(obj.fit_and_write_slotted("byte_s", &xz));
        assert!(!obj.fields[0].has_xz());
        assert_eq!(obj.fields[0].to_u64(), Some(1));

        // Real-to-int conversion.
        assert!(obj.fit_and_write_slotted("byte_s", &Value::from_f64(-2.7)));
        assert!(!obj.fields[0].is_real);
        assert_eq!(obj.fields[0].to_i64(), Some(-3));

        // width == 0 passes real values through unchanged.
        assert!(obj.fit_and_write_slotted("pass_real", &Value::from_f64(1.25)));
        assert!(obj.fields[1].is_real);
        assert_eq!(obj.fields[1].to_f64(), 1.25);

        // Dynamic and unslotted keys decline so caller falls back to full lookup.
        assert!(!obj.fit_and_write_slotted("dyn_t", &Value::from_u64(5, 32)));
        assert!(obj.fit_slotted("dyn_t", &Value::from_u64(5, 32)).is_none());
        assert!(!obj.fit_and_write_slotted("missing", &Value::from_u64(5, 32)));
    }

    #[test]
    fn class_instance_header_fits_single_cache_line() {
        assert!(
            std::mem::size_of::<ClassInstance>() <= 64,
            "ClassInstance grew to {} bytes (> 64 B)",
            std::mem::size_of::<ClassInstance>()
        );
        let obj = ClassInstance::shell("Simple", String::new());
        assert!(obj.properties.is_none());
        assert!(obj.extra.is_none());
        assert!(obj.collections.is_none());
        assert_eq!(obj.creation_scope(), "");
        assert!(obj.spec().is_none());
        assert!(obj.type_bindings().is_empty());
    }

    #[test]
    fn slot_hinted_read_and_write_hit_and_fallback() {
        let layout = std::rc::Rc::new(ClassLayout {
            class_id: ClassId(3),
            class_name: ClassName::new("C"),
            keys: vec!["a".to_string(), "b".to_string()],
            defaults: vec![Value::from_u64(1, 8), Value::from_u64(2, 8)],
            write_keys: vec![name_key("a"), name_key("b")],
            fits: vec![
                SlotFit::Fixed {
                    width: 8,
                    is_signed: false,
                    is_two_state: true,
                },
                SlotFit::Fixed {
                    width: 8,
                    is_signed: false,
                    is_two_state: true,
                },
            ],
            handle_slots: Box::new([]),
            type_param_slots: Box::new([]),
            has_type_param_props: false,
            coll_slots: Vec::new(),
            coll_write_keys: Vec::new(),
            meta_id: std::cell::Cell::new(0),
            slot_index: std::cell::OnceCell::new(),
            coll_slot_index: std::cell::OnceCell::new(),
        });
        let mut obj = ClassInstance::shell(layout.class_name.clone(), String::new());
        obj.fields = layout.defaults.clone().into_boxed_slice();
        obj.layout = Some(layout);

        // Exact hint hit.
        assert_eq!(obj.read_prop_hinted("b", 1).and_then(|v| v.to_u64()), Some(2));
        assert!(obj.fit_and_write_slotted_hinted("b", 1, &Value::from_u64(0x1ab, 16)));
        assert_eq!(obj.read_prop_hinted("b", 1).and_then(|v| v.to_u64()), Some(0xab));

        // Stale/wrong hint safely falls back to key lookup.
        assert_eq!(obj.read_prop_hinted("b", 0).and_then(|v| v.to_u64()), Some(0xab));
        assert!(obj.fit_and_write_slotted_hinted("a", 1, &Value::from_u64(77, 16)));
        assert_eq!(obj.read_prop_hinted("a", u16::MAX).and_then(|v| v.to_u64()), Some(77));
    }
}
