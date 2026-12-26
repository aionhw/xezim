//! Simulator dpi imports.

use super::*;
#[allow(unused_imports)]
use crate::{log_eprintln as eprintln, log_println as println};

enum OpenArrayTargets {
    Names(Vec<Option<String>>, u32),
    Member(Box<Expression>, Vec<Vec<i64>>),
}

impl Simulator {
    pub(super) fn load_dpi_libraries(&mut self) {
        // §35.5.4 DPI EXPORT: a user DPI library references each exported SV
        // function as an undefined C symbol (`extern int sv_add(int,int);`).
        // Provide those symbols BEFORE loading the user libs by generating a
        // tiny trampoline shared object — one C function per exported name that
        // forwards into `__xezim_dpi_export_dispatch`, which runs the SV
        // subroutine. Loaded RTLD_GLOBAL so the user libs' RTLD_NOW resolution
        // of the exported names finds them.
        let trampoline_failed = !self.load_dpi_export_trampoline();
        // Each library is opened RTLD_NOW | RTLD_GLOBAL, so its symbols join
        // the global scope and a later --dpi-lib can link against it (#202).
        // A library that needs one listed after it fails its first attempt;
        // the failures are retried while a pass still loads something, so the
        // command-line order does not matter. Symbol lookup keeps that order.
        let mut pending: Vec<(usize, String, String)> = configured_dpi_libs()
            .into_iter()
            .enumerate()
            .map(|(i, p)| (i, p, String::new()))
            .collect();
        let mut loaded: Vec<(usize, Library)> = Vec::new();
        while !pending.is_empty() {
            let before = pending.len();
            let mut failed = Vec::new();
            for (i, path, _) in pending {
                // SAFETY: these libraries are supplied by the embedding application
                // or CLI and are trusted native code for this simulation.
                match unsafe { open_dpi_library(&path) } {
                    Ok(lib) => loaded.push((i, lib)),
                    Err(e) => failed.push((i, path, e.to_string())),
                }
            }
            pending = failed;
            if pending.len() == before {
                break;
            }
        }
        loaded.sort_by_key(|(i, _)| *i);
        self.dpi_libraries
            .extend(loaded.into_iter().map(|(_, lib)| lib));
        // A library that cannot be loaded stops the run before it starts, as
        // in the reference simulator (#201): continuing would turn every call
        // into it into a silent no-op.
        for (_, path, e) in pending {
            // A library that calls an exported SV subroutine needs the
            // trampoline; when that failed to build, say so — the loader's
            // own message only names the missing symbol.
            let hint = if trampoline_failed {
                " (the DPI export trampoline could not be built, so exported SV \
                 subroutines are unresolved; see the [DPI] message above)"
            } else {
                ""
            };
            self.compile_errors.push(format!(
                "--dpi-lib '{}' could not be loaded: {}{}",
                path, e, hint
            ));
        }
    }

    pub(super) fn bind_all_dpi_imports(&mut self) {
        for (sv_name, spec) in self.module.dpi_imports.clone() {
            self.try_bind_dpi(&sv_name, &spec);
        }
    }

    /// Internal typedef-chain resolver for DataType (cloned).
    /// Follows TypeReference chains to get the underlying type.
    /// `resolve_type_ref` as a borrow (same chain and bound).
    pub(super) fn resolve_type_ref_borrowed<'a>(
        dt: &'a DataType,
        typedef_types: &'a HashMap<String, DataType>,
    ) -> &'a DataType {
        let mut cur = dt;
        for _ in 0..64 {
            match cur {
                DataType::TypeReference { name, .. } => {
                    if let Some(next) = typedef_types.get(&name.name.name) {
                        cur = next;
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        cur
    }

    pub(super) fn resolve_type_ref(
        dt: &DataType,
        typedef_types: &HashMap<String, DataType>,
    ) -> DataType {
        Self::resolve_type_ref_borrowed(dt, typedef_types).clone()
    }

    /// Returns `Some((width, signed))` when `dt` — either directly or through a
    /// typedef/type-parameter chain — denotes a SCALAR INTEGRAL type whose
    /// width differs from the caller's actual (e.g. `input int` into a formal
    /// declared as the 64-bit typedef `uvm_integral_t`). Returns `None` for
    /// real / string / chandle / struct / class / assoc-array / void so those
    /// formals keep the caller value untouched (mirrors the direct integral
    /// formal handling that a raw `TypeReference` port bypassed).
    pub(super) fn scalar_formal_integral(&self, dt: &DataType) -> Option<(u32, bool)> {
        self.scalar_integral_in(dt, &self.module.typedef_types, &self.module.typedefs)
    }

    pub(super) fn scalar_integral_in(
        &self,
        dt: &DataType,
        types: &HashMap<String, DataType>,
        widths: &super::elaborate::TypedefTable,
    ) -> Option<(u32, bool)> {
        use crate::ast::types::DataType as DT;
        // Enum and real stay out: enum formals were never width-adapted and a
        // real typedef must round (not resize) — keep the prior behavior.
        let resolved = super::elaborate::resolve_typedef_chain(dt, types);
        let is_resolved_int =
            matches!(&resolved, DT::IntegerVector { .. } | DT::IntegerAtom { .. })
                || matches!(
                    &resolved,
                    DT::Implicit { dimensions, .. } if !dimensions.is_empty()
                );
        if !is_resolved_int {
            return None;
        }
        // §7.4.1/§6.18: the named typedef width includes packed dimensions
        // on every alias in the chain, not just its terminal element type.
        let named_width = matches!(dt, DT::TypeReference { name, dimensions, .. }
            if !dimensions.is_empty()
                || super::elaborate::lookup_scoped_type(name, widths)
                    .is_some_and(|width| *width > 0));
        let width_type = if named_width { dt } else { resolved };
        let pw = super::elaborate::resolve_type_width(
            width_type,
            Some(&self.module.parameters),
            Some(widths),
        );
        if pw == 0 {
            return None;
        }
        let signed = super::elaborate::is_type_signed_resolved(&resolved, types);
        Some((pw, signed))
    }

    /// §13.5/§10.8: scalar formals own their declared width and signing
    /// before the first frame-local store. Ref/aggregate binding stays with
    /// its identity/member binders; unresolved class types keep their policy.
    pub(super) fn fit_scalar_formal_seed(
        &self,
        port: &crate::ast::decl::FunctionPort,
        mut value: Value,
    ) -> Value {
        if !port.dimensions.is_empty() {
            return value;
        }
        let dt = &port.data_type;
        let integral = match dt {
            DataType::IntegerAtom { .. } | DataType::IntegerVector { .. } => {
                self.scalar_formal_integral(dt)
            }
            DataType::Implicit { dimensions, .. } if !dimensions.is_empty() => {
                self.scalar_formal_integral(dt)
            }
            DataType::TypeReference {
                name, type_args, ..
            } if type_args.is_empty()
                && !name.has_specialized_scope()
                && !self.typeref_names_class(dt)
                && self.local_type_param_concrete(dt).is_none()
                && !super::elaborate::lookup_scoped_type(
                    name,
                    &self.module.typedef_unpacked_dims,
                )
                .is_some_and(|dims| !dims.is_empty()) =>
            {
                self.scalar_formal_integral(dt)
            }
            _ => None,
        };
        if let Some((width, signed)) = integral {
            if value.is_real {
                value = Self::real_to_int(value.to_f64(), width.max(1));
            } else if width > 0 && width != value.width {
                value = value.resize_for_assign(width);
            }
            value.is_signed = signed;
            if super::elaborate::is_type_two_state_resolved(dt, &self.module.typedef_types)
                && value.has_xz()
            {
                value = value.to_two_state();
            }
        } else if self.dt_is_real(dt) && !value.is_real {
            value = Value::from_f64(value.to_f64());
        } else if !value.is_real
            && let Some(width) = self.packed_struct_formal_width(dt)
            && width != value.width
        {
            // §13.5, §7.2.1: a packed-struct formal holds the actual
            // converted to the struct's width.
            value = value.resize_for_assign(width);
        }
        value
    }

    /// Given a resolved struct DataType, return a list of (field_name, bit_offset, width)
    /// for each member. Walks members in reverse (last member at LSB, matching SV packing).
    /// Returns `(field_name, bit_offset, width, is_real)` per member.
    /// Last member at LSB (matches SV packing).
    /// The first unpacked-struct typedef (in `typedef_types` order) that
    /// is `width` bits wide and has `member`: its (offset, width, is_real).
    /// The layouts are built once — resolving every typedef on each lookup
    /// cost a constraint solver's search seconds per randomize call.
    pub(super) fn typedef_layout_member(
        &mut self,
        width: u32,
        member: &str,
    ) -> Option<(u32, u32, bool)> {
        if self.typedef_layouts_by_width.is_none() {
            let mut by_w: HashMap<u32, Vec<Vec<(String, u32, u32, bool)>>> = HashMap::default();
            for td in self.module.typedef_types.values() {
                let resolved = Self::resolve_type_ref(td, &self.module.typedef_types);
                if let Some(fields) = self.struct_field_layout(&resolved) {
                    let total: u32 = fields.iter().map(|f| f.2).sum();
                    by_w.entry(total).or_default().push(fields);
                }
            }
            self.typedef_layouts_by_width = Some(by_w);
        }
        self.typedef_layouts_by_width
            .as_ref()?
            .get(&width)?
            .iter()
            .find_map(|fields| {
                fields
                    .iter()
                    .find(|(m, ..)| m == member)
                    .map(|&(_, off, w, fr)| (off, w, fr))
            })
    }

    pub(super) fn struct_field_layout(
        &self,
        dt: &DataType,
    ) -> Option<Vec<(String, u32, u32, bool)>> {
        let su = match dt {
            DataType::Struct(su) if !su.packed => su,
            _ => return None,
        };
        let mut fields = Vec::new();
        let mut offset: u32 = 0;
        for m in su.members.iter().rev() {
            let fw = resolve_type_width(&m.data_type, None, None);
            let fr = self.dt_is_real(&m.data_type);
            for d in &m.declarators {
                fields.push((d.name.name.clone(), offset, fw, fr));
                offset += fw;
            }
        }
        Some(fields)
    }

    /// The canonical C element (H.7) of an unpacked array of `dt`, typedefs
    /// resolved: an enum is its base type (§35.5.6), a packed struct its
    /// packed vector, a scalar `bit`/`logic` one svBit/svLogic byte, and the
    /// 4-state atoms `integer`/`time` svLogicVecVal words.
    pub(super) fn dpi_oa_elem(&self, dt: &DataType) -> Option<DpiOaElem> {
        let dt = super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
        let w = super::elaborate::resolve_type_width(
            dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        Some(match dt {
            DataType::IntegerAtom { kind, .. } => match kind {
                IntegerAtomType::Byte => DpiOaElem::I8,
                IntegerAtomType::ShortInt => DpiOaElem::I16,
                IntegerAtomType::Int => DpiOaElem::I32,
                IntegerAtomType::LongInt => DpiOaElem::I64,
                IntegerAtomType::Integer => DpiOaElem::Logic(32),
                IntegerAtomType::Time => DpiOaElem::Logic(64),
            },
            DataType::Real { kind, .. } => match kind {
                crate::ast::types::RealType::ShortReal => DpiOaElem::F32,
                _ => DpiOaElem::F64,
            },
            DataType::IntegerVector {
                kind, dimensions, ..
            } => {
                let two = matches!(kind, crate::ast::types::IntegerVectorType::Bit);
                match (dimensions.is_empty(), two) {
                    (true, true) => DpiOaElem::SBit,
                    (true, false) => DpiOaElem::SLogic,
                    (false, true) => DpiOaElem::Bit(w),
                    (false, false) => DpiOaElem::Logic(w),
                }
            }
            // An implicitly typed element is a `logic` (§23.2.2.3).
            DataType::Implicit { dimensions, .. } if dimensions.is_empty() => DpiOaElem::SLogic,
            DataType::Implicit { .. } => DpiOaElem::Logic(w),
            DataType::Struct(su) if su.packed && w > 0 => {
                if self.packed_aggregate_two_state(su) {
                    DpiOaElem::Bit(w)
                } else {
                    DpiOaElem::Logic(w)
                }
            }
            DataType::Enum(e) => match e.base_type.as_deref() {
                Some(bt) => return self.dpi_oa_elem(bt),
                None => DpiOaElem::I32,
            },
            _ => return None,
        })
    }

    /// §6.18, §7.4.2, §35.5.6 (#1852): collect a DPI formal's combined unpacked
    /// dimensions (formal dims outermost first, typedef chain dims innermost).
    fn dpi_combined_unpacked_dims(
        &self,
        dt: &DataType,
        dims: &[crate::ast::types::UnpackedDimension],
    ) -> Vec<crate::ast::types::UnpackedDimension> {
        let mut all = dims.to_vec();
        let mut cur = dt;
        for _ in 0..32 {
            let DataType::TypeReference { name, .. } = cur else {
                break;
            };
            if let Some(d) = super::elaborate::lookup_scoped_type(
                name,
                &self.module.typedef_unpacked_dims,
            ) {
                all.extend(d.iter().cloned());
            }
            match super::elaborate::lookup_scoped_type(name, &self.module.typedef_types)
            {
                Some(next) => cur = next,
                None => break,
            }
        }
        all
    }

    pub(super) fn dpi_atom_kind(
        &self,
        dt: &DataType,
        dims: &[crate::ast::types::UnpackedDimension],
        dir: PortDirection,
    ) -> Option<DpiArgKind> {
        // §6.18, §7.4.2, §35.5.6 (#1852): collect unpacked dimensions from the
        // formal and its typedef chain before resolving to the element type.
        let combined_dims = self.dpi_combined_unpacked_dims(dt, dims);
        // Resolve typedefs (e.g. `hdl_data_t` -> `logic [1023:0]`) so
        // that DPI imports using named types map to the right arg kind.
        let rdt = super::elaborate::resolve_typedef_chain(dt, &self.module.typedef_types);
        let out_dir = matches!(
            dir,
            PortDirection::Output | PortDirection::Ref | PortDirection::Inout
        );
        // §35.5.6: an unpacked struct (or fixed-size array of unpacked structs)
        // is passed as `const T*` / `T*`, T the C struct of its members (H.7.6).
        if let DataType::Struct(su) = rdt {
            if !su.packed {
                // Not a layout C can take (an open array of structs, a
                // member DPI does not carry): unsupported, not a zeroed copy.
                self.dpi_c_type(rdt, &combined_dims, false).ok()?;
                return Some(if out_dir {
                    DpiArgKind::StructOut
                } else {
                    DpiArgKind::StructIn
                });
            }
        }
        if !combined_dims.is_empty() {
            // §35.5.6.1/H.7: an open array's elements take their canonical
            // C form — a `byte` array is `char`s, not `int`s.
            let elem = self.dpi_oa_elem(rdt)?;
            // §35.5.6.1 / H.12: a formal with several unpacked dimensions
            // (`int a[][]`) is one handle over the whole array, row-major,
            // with a shape per dimension — up to the header's four.
            if combined_dims.len() > 4 {
                return None;
            }
            return Some(if out_dir {
                DpiArgKind::OpenArrayOut(elem)
            } else {
                DpiArgKind::OpenArrayIn(elem)
            });
        }
        let dt = rdt;
        match dt {
            DataType::IntegerAtom { kind, .. } => match kind {
                IntegerAtomType::Int => Some(if out_dir {
                    DpiArgKind::Int32Out
                } else {
                    DpiArgKind::Int32In
                }),
                // Annex H.7.4 gives byte and shortint their own C ABI widths.
                IntegerAtomType::Byte | IntegerAtomType::ShortInt => {
                    let (width, signed) = self.scalar_formal_integral(dt)?;
                    Some(match (width, out_dir) {
                        (8, false) => DpiArgKind::Int8In(signed),
                        (8, true) => DpiArgKind::Int8Out(signed),
                        (16, false) => DpiArgKind::Int16In(signed),
                        (16, true) => DpiArgKind::Int16Out(signed),
                        _ => return None,
                    })
                }
                IntegerAtomType::LongInt => Some(if out_dir {
                    DpiArgKind::Int64Out
                } else {
                    DpiArgKind::Int64In
                }),
                // §35.5.6 / H.7.4: `integer` and `time` are 4-state packed
                // vectors (`logic signed [31:0]`, `logic [63:0]`), so an
                // svLogicVecVal* like any packed logic. They went by value
                // as an int / long long, and C reading the svLogicVecVal*
                // its prototype names dereferenced the value and crashed.
                IntegerAtomType::Integer => Some(if out_dir {
                    DpiArgKind::VecLogicOut(32)
                } else {
                    DpiArgKind::VecLogicIn(32)
                }),
                IntegerAtomType::Time => Some(if out_dir {
                    DpiArgKind::VecLogicOut(64)
                } else {
                    DpiArgKind::VecLogicIn(64)
                }),
            },
            DataType::IntegerVector {
                kind, dimensions, ..
            } => {
                if dimensions.is_empty() {
                    // §35.5.6.1: scalar `bit` is svBit (two-state), scalar
                    // `logic`/`reg` is svLogic and carries x and z.
                    let is_2state = matches!(kind, crate::ast::types::IntegerVectorType::Bit);
                    Some(match (out_dir, is_2state) {
                        (true, true) => DpiArgKind::BitOut,
                        (false, true) => DpiArgKind::BitIn,
                        (true, false) => DpiArgKind::LogicOut,
                        (false, false) => DpiArgKind::LogicIn,
                    })
                } else {
                    let w = super::elaborate::resolve_type_width(
                        dt,
                        Some(&self.module.parameters),
                        Some(&self.module.typedefs),
                    );
                    // IEEE 1800-2017 Annex H.10.2: a PACKED array `bit [N]` /
                    // `logic [N]` maps to svBitVecVal* / svLogicVecVal* — a
                    // POINTER — for EVERY width, not only > 64 bits. (The
                    // scalar atoms int/byte/shortint/longint pass by value via
                    // their own arms.) Passing a packed vector by value where
                    // the C dereferences the svBitVecVal* pointer crashed.
                    // 2-state `bit` -> svBitVecVal* (plain uint32_t*).
                    // 4-state `logic`/`reg` -> svLogicVecVal* ({aval, bval}*).
                    let is_2state = matches!(kind, crate::ast::types::IntegerVectorType::Bit);
                    Some(match (out_dir, is_2state) {
                        (true, true) => DpiArgKind::VecBitOut(w),
                        (true, false) => DpiArgKind::VecLogicOut(w),
                        (false, true) => DpiArgKind::VecBitIn(w),
                        (false, false) => DpiArgKind::VecLogicIn(w),
                    })
                }
            }
            // An implicitly typed scalar formal is a `logic` (§23.2.2.3), so
            // an svLogic (§35.5.6.1).
            DataType::Implicit { dimensions, .. } if dimensions.is_empty() => Some(if out_dir {
                DpiArgKind::LogicOut
            } else {
                DpiArgKind::LogicIn
            }),
            DataType::Implicit { dimensions: _, .. } => {
                // Implicitly-typed with a packed range (`[N:0] x`) is a 4-state
                // packed vector -> svLogicVecVal* pointer at every width
                // (Annex H.10.2), same as an explicit `logic [N:0]`.
                let w = super::elaborate::resolve_type_width(
                    dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                Some(if out_dir {
                    DpiArgKind::VecLogicOut(w)
                } else {
                    DpiArgKind::VecLogicIn(w)
                })
            }
            DataType::Real { kind, .. } => match kind {
                crate::ast::types::RealType::ShortReal => Some(if out_dir {
                    DpiArgKind::Real32Out
                } else {
                    DpiArgKind::Real32In
                }),
                _ => Some(if out_dir {
                    DpiArgKind::Real64Out
                } else {
                    DpiArgKind::Real64In
                }),
            },
            // IEEE 1800-2023 §35.5.6 / H.7.7: a PACKED struct or union is
            // passed like the packed array of its bits — `svBitVecVal*` when
            // every member is 2-state, else `svLogicVecVal*` — for any width
            // and direction. It mapped to no kind, the whole import was
            // marked unsupported, and every call returned 0 without
            // reaching the C side.
            DataType::Struct(su) if su.packed => {
                let w = super::elaborate::resolve_type_width(
                    dt,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                if w == 0 {
                    return None;
                }
                let is_2state = self.packed_aggregate_two_state(su);
                Some(match (out_dir, is_2state) {
                    (true, true) => DpiArgKind::VecBitOut(w),
                    (true, false) => DpiArgKind::VecLogicOut(w),
                    (false, true) => DpiArgKind::VecBitIn(w),
                    (false, false) => DpiArgKind::VecLogicIn(w),
                })
            }
            // §35.5.6: an enum passes as its base type (`int` by default).
            DataType::Enum(e) => match e.base_type.as_deref() {
                Some(bt) => self.dpi_atom_kind(bt, dims, dir),
                None => Some(if out_dir {
                    DpiArgKind::Int32Out
                } else {
                    DpiArgKind::Int32In
                }),
            },
            DataType::Simple { kind, .. } => match kind {
                crate::ast::types::SimpleType::Chandle => Some(if out_dir {
                    DpiArgKind::ChandleOut
                } else {
                    DpiArgKind::ChandleIn
                }),
                crate::ast::types::SimpleType::String => Some(if out_dir {
                    DpiArgKind::StringOut
                } else {
                    DpiArgKind::StringIn
                }),
                _ => None,
            },
            _ => None,
        }
    }

    /// §6.11 / §7.2.1: a packed struct or union is 2-state only when every
    /// member (through typedefs and nested packed aggregates) is.
    pub(super) fn packed_aggregate_two_state(
        &self,
        su: &crate::ast::types::StructUnionType,
    ) -> bool {
        su.members.iter().all(|m| {
            let mdt =
                super::elaborate::resolve_typedef_chain(&m.data_type, &self.module.typedef_types);
            match mdt {
                DataType::Struct(inner) => self.packed_aggregate_two_state(inner),
                _ => super::elaborate::is_type_two_state_resolved(mdt, &self.module.typedef_types),
            }
        })
    }

    pub(super) fn dpi_return_kind(&self, dt: &DataType) -> Option<DpiRetKind> {
        match dt {
            DataType::Void(_) => Some(DpiRetKind::Void),
            DataType::IntegerAtom { kind, .. } => match kind {
                IntegerAtomType::Int | IntegerAtomType::Integer => Some(DpiRetKind::Int32),
                IntegerAtomType::Byte => Some(DpiRetKind::Int8(self.scalar_formal_integral(dt)?.1)),
                IntegerAtomType::ShortInt => {
                    Some(DpiRetKind::Int16(self.scalar_formal_integral(dt)?.1))
                }
                IntegerAtomType::LongInt | IntegerAtomType::Time => Some(DpiRetKind::Int64),
            },
            DataType::IntegerVector {
                kind, dimensions, ..
            } => {
                if !dimensions.is_empty() {
                    Some(DpiRetKind::Int64)
                } else if matches!(kind, crate::ast::types::IntegerVectorType::Bit) {
                    Some(DpiRetKind::Int32)
                } else {
                    Some(DpiRetKind::Logic)
                }
            }
            DataType::Implicit { dimensions, .. } if dimensions.is_empty() => {
                Some(DpiRetKind::Logic)
            }
            DataType::Real { kind, .. } => match kind {
                crate::ast::types::RealType::ShortReal => Some(DpiRetKind::Real32),
                _ => Some(DpiRetKind::Real64),
            },
            DataType::Simple { kind, .. } => match kind {
                crate::ast::types::SimpleType::Chandle => Some(DpiRetKind::Chandle),
                crate::ast::types::SimpleType::String => Some(DpiRetKind::String),
                _ => None,
            },
            // §35.5.6: an enum is interpreted as its base type (`int` when
            // none is given), so an enum result is whatever its base type's
            // result is. It had no arm and the import was left unbound.
            DataType::Enum(e) => match e.base_type.as_deref() {
                Some(bt) => self.dpi_return_kind(&self.dpi_resolve_typedef(bt)),
                None => Some(DpiRetKind::Int32),
            },
            _ => None,
        }
    }

    /// The (width, signed) an integral imported-function result is fitted
    /// to: its declared type's, or, for an enum, its base type's (§35.5.6),
    /// `int` when none is given.
    pub(super) fn dpi_result_integral(&self, dt: &DataType) -> Option<(u32, bool)> {
        match self.dpi_resolve_typedef(dt) {
            DataType::Enum(e) => match e.base_type.as_deref() {
                Some(bt) => self.scalar_formal_integral(bt),
                None => Some((32, true)),
            },
            _ => self.scalar_formal_integral(dt),
        }
    }

    /// A typedef-named DPI return type (`typedef int I; import "DPI-C"
    /// function I f();`), resolved to the type it names so it maps to the
    /// same C type. A typedef name with packed dimensions (`M [1:0]`) is a
    /// packed array, which §35.5.5 does not allow as a result; it stays
    /// unresolved and the prototype is reported unsupported.
    pub(super) fn dpi_resolve_typedef(&self, dt: &DataType) -> DataType {
        Self::dpi_resolve_typedef_in(dt, &self.module.typedef_types)
    }

    /// `dpi_resolve_typedef` over a given typedef table (the bytecode
    /// compiler resolves an import's formals with the same rule).
    pub(crate) fn dpi_resolve_typedef_in(
        dt: &DataType,
        typedef_types: &HashMap<String, DataType>,
    ) -> DataType {
        let mut cur = dt.clone();
        for _ in 0..16 {
            let DataType::TypeReference {
                name, dimensions, ..
            } = &cur
            else {
                break;
            };
            if !dimensions.is_empty() {
                break;
            }
            // §26.3: a package-qualified result type (`pkg::color_e`) names
            // the package's typedef.
            match super::elaborate::lookup_scoped_type(name, typedef_types) {
                Some(t) => cur = t.clone(),
                None => break,
            }
        }
        cur
    }

    pub(super) fn dpi_signature(
        &self,
        spec: &DpiImportSpec,
    ) -> Option<(DpiRetKind, Vec<DpiArgKind>)> {
        match &spec.proto {
            crate::ast::decl::DPIProto::Function(fd) => {
                // §35.5.5 (#1852): an unpacked-array typedef return type is
                // illegal on a DPI function.
                if !self.dpi_combined_unpacked_dims(&fd.return_type, &[]).is_empty() {
                    return None;
                }
                let ret = self.dpi_return_kind(&self.dpi_resolve_typedef(&fd.return_type))?;
                let mut args = Vec::with_capacity(fd.ports.len());
                for p in &fd.ports {
                    args.push(self.dpi_atom_kind(&p.data_type, &p.dimensions, p.direction)?);
                }
                Some((ret, args))
            }
            crate::ast::decl::DPIProto::Task(td) => {
                let mut args = Vec::with_capacity(td.ports.len());
                for p in &td.ports {
                    args.push(self.dpi_atom_kind(&p.data_type, &p.dimensions, p.direction)?);
                }
                // §35.9: an imported task's C function returns int, 1 when
                // it returns because of a disable (checked by the
                // disable protocol, dpi_task.rs).
                Some((DpiRetKind::Int32, args))
            }
        }
    }

    pub(super) fn try_bind_dpi(&mut self, sv_name: &str, spec: &DpiImportSpec) {
        if self.dpi_bindings.contains_key(sv_name) || self.dpi_unsupported.contains(sv_name) {
            return;
        }
        // LRM §35.5.3: a DPI import declared `pure` must (a) return non-void
        // and (b) have ONLY `input` ports — no output/inout/ref. A `pure`
        // task is illegal. Catch the violations at bind time so a misdeclared
        // C function fails loudly here rather than silently dropping outputs.
        if spec.property == Some(crate::ast::decl::DPIProperty::Pure) {
            let (is_task, ports, has_non_void_ret) = match &spec.proto {
                crate::ast::decl::DPIProto::Function(f) => (
                    false,
                    &f.ports,
                    !matches!(&f.return_type, crate::ast::types::DataType::Void { .. }),
                ),
                crate::ast::decl::DPIProto::Task(t) => (true, &t.ports, false),
            };
            if is_task {
                eprintln!(
                    "[DPI] '{}' declared `pure` but is a task; LRM §35.5.3 requires a function",
                    sv_name
                );
                self.dpi_unsupported.insert(sv_name.to_string());
                return;
            }
            if !has_non_void_ret {
                eprintln!(
                    "[DPI] '{}' declared `pure` but returns void; LRM §35.5.3",
                    sv_name
                );
                self.dpi_unsupported.insert(sv_name.to_string());
                return;
            }
            for p in ports {
                if !matches!(p.direction, crate::ast::types::PortDirection::Input) {
                    eprintln!(
                        "[DPI] '{}' declared `pure` but port '{}' is {:?}; pure imports may only have input ports (LRM §35.5.3)",
                        sv_name, p.name.name, p.direction
                    );
                    self.dpi_unsupported.insert(sv_name.to_string());
                    return;
                }
            }
        }
        let Some((ret, arg_kinds)) = self.dpi_signature(spec) else {
            self.dpi_unsupported.insert(sv_name.to_string());
            eprintln!("[DPI] unsupported prototype for '{}'", sv_name);
            return;
        };
        let mut cname = spec.c_name.clone().into_bytes();
        cname.push(0);
        let arg_types: Vec<Type> = arg_kinds
            .iter()
            .map(|k| match k {
                DpiArgKind::Int8In(true) => Type::i8(),
                DpiArgKind::Int8In(false) => Type::u8(),
                DpiArgKind::Int16In(true) => Type::i16(),
                DpiArgKind::Int16In(false) => Type::u16(),
                DpiArgKind::Int8Out(_) | DpiArgKind::Int16Out(_) => Type::pointer(),
                DpiArgKind::Int32In => Type::i32(),
                DpiArgKind::Int32Out => Type::pointer(),
                DpiArgKind::LogicIn => Type::u8(),
                DpiArgKind::LogicOut => Type::pointer(),
                DpiArgKind::BitIn => Type::u8(),
                DpiArgKind::BitOut => Type::pointer(),
                DpiArgKind::Int64In => Type::i64(),
                DpiArgKind::Int64Out => Type::pointer(),
                DpiArgKind::Real32In => Type::f32(),
                DpiArgKind::Real32Out => Type::pointer(),
                DpiArgKind::Real64In => Type::f64(),
                DpiArgKind::Real64Out => Type::pointer(),
                DpiArgKind::ChandleIn => Type::pointer(),
                DpiArgKind::ChandleOut => Type::pointer(),
                DpiArgKind::StringIn => Type::pointer(),
                DpiArgKind::StringOut => Type::pointer(),
                DpiArgKind::OpenArrayIn(_) | DpiArgKind::OpenArrayOut(_) => Type::pointer(),
                DpiArgKind::VecLogicIn(_) => Type::pointer(),
                DpiArgKind::VecLogicOut(_) => Type::pointer(),
                DpiArgKind::VecBitIn(_) => Type::pointer(),
                DpiArgKind::VecBitOut(_) => Type::pointer(),
                DpiArgKind::StructIn | DpiArgKind::StructOut => Type::pointer(),
            })
            .collect();
        let ret_type = match ret {
            DpiRetKind::Void => Type::void(),
            DpiRetKind::Int8(true) => Type::i8(),
            DpiRetKind::Int8(false) => Type::u8(),
            DpiRetKind::Int16(true) => Type::i16(),
            DpiRetKind::Int16(false) => Type::u16(),
            DpiRetKind::Int32 => Type::i32(),
            DpiRetKind::Logic => Type::u8(),
            DpiRetKind::Int64 => Type::i64(),
            DpiRetKind::Real32 => Type::f32(),
            DpiRetKind::Real64 => Type::f64(),
            DpiRetKind::Chandle => Type::pointer(),
            DpiRetKind::String => Type::pointer(),
        };
        let cif = Cif::new(arg_types, ret_type);
        let fn_ptr = self
            .dpi_libraries
            .iter()
            .find_map(|lib| unsafe { lib.get::<*mut c_void>(cname.as_slice()) }.ok().map(|s| *s))
            // §35.5.1: an import names a C function wherever it is defined.
            // One that no --dpi-lib library defines is looked up among the
            // libraries the process already has loaded (the C library, the
            // xezim executable), so
            // `import "DPI-C" function string getenv(input string name);`
            // needs no library of its own. A name found nowhere stays
            // unbound and keeps its "no implementation" diagnostic.
            .or_else(|| loaded_c_symbol(&cname));
        if let Some(p) = fn_ptr {
            self.dpi_bindings.insert(
                sv_name.to_string(),
                DpiBinding {
                    ret,
                    arg_kinds,
                    cif,
                    fn_ptr: CodePtr::from_ptr(p),
                },
            );
        }
    }

    /// §35.5.6.1 / H.7.4: the svLogic code of a scalar 4-state value —
    /// sv_0 = 0, sv_1 = 1, sv_z = 2, sv_x = 3.
    pub(super) fn dpi_svlogic_code(v: &Value) -> u8 {
        match v.get_bit(0) {
            LogicBit::Zero => 0,
            LogicBit::One => 1,
            LogicBit::Z => 2,
            LogicBit::X => 3,
        }
    }

    /// The 1-bit SV value of an svLogic the C side wrote or returned. Only
    /// the two low bits are defined (H.7.4).
    pub(super) fn dpi_svlogic_value(code: u8) -> Value {
        let mut v = Value::new(1);
        v.set_bit(
            0,
            match code & 3 {
                0 => LogicBit::Zero,
                1 => LogicBit::One,
                2 => LogicBit::Z,
                _ => LogicBit::X,
            },
        );
        v
    }

    pub(super) fn dpi_value_to_logic_words(v: &Value, width: u32) -> (Vec<u32>, Vec<u32>) {
        let fitted;
        let v = if v.width < width || v.is_fill {
            fitted = v.resize_for_assign(width);
            &fitted
        } else {
            v
        };
        let nwords = width.div_ceil(32).max(1) as usize;
        let mut aval = vec![0u32; nwords];
        let mut bval = vec![0u32; nwords];
        for bit in 0..(width as usize) {
            let w = bit / 32;
            let m = 1u32 << (bit % 32);
            match v.get_bit(bit) {
                // §35.5.5 encoding: 0=(a0,b0) 1=(a1,b0) Z=(a0,b1) X=(a1,b1).
                // (Matches VPI's bit_code_to_ab and the shipped header — DPI
                // previously had X and Z swapped.)
                LogicBit::Zero => {}
                LogicBit::One => aval[w] |= m,
                LogicBit::Z => bval[w] |= m,
                LogicBit::X => {
                    aval[w] |= m;
                    bval[w] |= m;
                }
            }
        }
        (aval, bval)
    }

    /// Value -> svBitVecVal words for a two-state `bit [N]` formal: the actual
    /// converts as by assignment (IEEE 1800-2017 §35.6.1, §6.11.2), so X and Z
    /// bits read as 0. The aval plane alone carries X as 1.
    pub(super) fn dpi_value_to_bit_words(v: &Value, width: u32) -> Vec<u32> {
        let (aval, bval) = Self::dpi_value_to_logic_words(v, width);
        aval.iter().zip(&bval).map(|(a, b)| a & !b).collect()
    }

    /// Value -> the STANDARD svLogicVecVal buffer: an array of `s_vpi_vecval`
    /// {aval, bval} pairs, i.e. INTERLEAVED u32 words [a0, b0, a1, b1, ...]
    /// (§35.5.5 / Annex H.10.2). This is the layout xezim's shipped svdpi.h
    /// declares and what standard DPI code expects.
    pub(super) fn dpi_value_to_logic_interleaved(v: &Value, width: u32) -> Vec<u32> {
        let (aval, bval) = Self::dpi_value_to_logic_words(v, width);
        let n = aval.len();
        let mut out = Vec::with_capacity(n * 2);
        for i in 0..n {
            out.push(aval[i]);
            out.push(bval[i]);
        }
        out
    }

    /// The inverse: an interleaved [a0, b0, a1, b1, ...] buffer -> Value.
    pub(super) fn dpi_logic_interleaved_to_value(buf: &[u32], width: u32) -> Value {
        let n = buf.len() / 2;
        let mut aval = Vec::with_capacity(n);
        let mut bval = Vec::with_capacity(n);
        for i in 0..n {
            aval.push(buf[2 * i]);
            bval.push(buf[2 * i + 1]);
        }
        Self::dpi_logic_words_to_value(&aval, &bval, width)
    }

    pub(super) fn dpi_logic_words_to_value(aval: &[u32], bval: &[u32], width: u32) -> Value {
        let mut out = Value::zero(width.max(1));
        for bit in 0..(width as usize) {
            let w = bit / 32;
            let m = 1u32 << (bit % 32);
            let a = (aval.get(w).copied().unwrap_or(0) & m) != 0;
            let b = (bval.get(w).copied().unwrap_or(0) & m) != 0;
            let lb = match (a, b) {
                (false, false) => LogicBit::Zero,
                (true, false) => LogicBit::One,
                (false, true) => LogicBit::Z,
                (true, true) => LogicBit::X,
            };
            out.set_bit(bit, lb);
        }
        out.resize(width)
    }

    /// The elements of an open-array actual and its declared bounds
    /// (`left`, `right`): a fixed unpacked array (`[7:0]` gives 7, 0), a
    /// dynamic array or queue (0 .. size-1, empty when size is 0), or any
    /// other expression as a one-element array.
    fn dpi_is_known_open_array(&self, name: &str) -> bool {
        self.has_array_entry(name)
            || self.dpi_multi_dim_shape(name).is_some()
            || self.dpi_open_array_live_size(name).is_some()
    }

    /// Resolve an open-array DPI actual expression to its storage key (§35.5.6.1).
    /// Handles bare class members in methods, `h.m` / `this.m`, collection/member
    /// operands (`c.d`, `c.q`, packages), and plain/hierarchical identifiers.
    fn dpi_open_array_actual_name(&mut self, expr: &Expression) -> Option<String> {
        let plain = match &expr.kind {
            ExprKind::Ident(hier) => Some(self.resolve_hier_name(hier)),
            _ => None,
        };
        if let Some(ref p) = plain
            && let ExprKind::Ident(hier) = &expr.kind
            && hier.path.len() == 1
            && hier.root.is_none()
            && hier.path[0].selects.is_empty()
            && let Some(cand) = self.instance_assoc_member(p)
            && self.dpi_is_known_open_array(&cand)
        {
            return Some(cand);
        }
        if let Some(cand) = self.handle_member_array_name(expr)
            && self.dpi_is_known_open_array(&cand)
        {
            return Some(cand);
        }
        if let Some(cand) = self.array_operand_name(expr)
            && self.dpi_is_known_open_array(&cand)
        {
            return Some(cand);
        }
        plain
            .map(std::borrow::Cow::into_owned)
            .filter(|p| self.dpi_is_known_open_array(p))
    }

    fn dpi_open_array_fallback_is_scalar(&mut self, e: &Expression) -> bool {
        match &e.kind {
            ExprKind::Ident(h) => self.cmp_name_scalar(h),
            ExprKind::MemberAccess(_bx_member_access) => false,
            ExprKind::Range(..) => false,
            ExprKind::RangeSelect(_bx_range_select) => false,
            ExprKind::AssignmentPattern(_) => false,
            ExprKind::Index { index, .. } => {
                !matches!(index.kind, ExprKind::Range(..) | ExprKind::RangeSelect(_))
            }
            ExprKind::Paren(inner) => self.dpi_open_array_fallback_is_scalar(inner),
            _ => true,
        }
    }

    // §35.5.6.1: a fixed array within an unpacked struct may live in
    // object or collection storage without a signal-table entry. Keep the
    // original bounds and capture the containing element once for copy-out.
    fn dpi_struct_array(
        &mut self,
        e: &Expression,
    ) -> Option<(Vec<Value>, Vec<(i64, i64)>, OpenArrayTargets)> {
        let (ty, _, dims, member, unpacked, _) = self.struct_member_chain_decl(e)?;
        if !member
            || !unpacked
            || dims.is_empty()
            || dims.len() > 4
            || self.unpacked_struct_of(&ty).is_some()
        {
            return None;
        }
        let mut indices = self.member_dim_indices(&dims)?;
        let mut bounds = Vec::with_capacity(indices.len());
        for labels in &mut indices {
            let (left, right) = (*labels.first()?, *labels.last()?);
            bounds.push((left, right));
            // The DPI buffer is indexed from svLow even for descending ranges.
            if left > right {
                labels.reverse();
            }
        }
        let base = self.freeze_lvalue_indices(e);
        let values = Self::cartesian_indices(&indices)
            .into_iter()
            .map(|tuple| {
                let target = tuple
                    .into_iter()
                    .fold(base.clone(), |expr, i| Self::append_index_expr(&expr, i));
                self.eval_expr(&target)
            })
            .collect();
        Some((
            values,
            bounds,
            OpenArrayTargets::Member(Box::new(base), indices),
        ))
    }

    fn dpi_collect_open_array(
        &mut self,
        expr: Option<&Expression>,
    ) -> (Vec<Value>, Vec<(i64, i64)>, Option<OpenArrayTargets>) {
        let Some(e) = expr else {
            return (Vec::new(), vec![(0, -1)], None);
        };
        if let Some((values, bounds, targets)) = self.dpi_struct_array(e) {
            return (values, bounds, Some(targets));
        }
        if let Some(name) = self.dpi_open_array_actual_name(e) {
            // §35.5.6.1: a multi-dimensional actual (`int a[2][3]`) — every
            // element, row-major.
            if let Some(shape) = self.dpi_multi_dim_shape(&name) {
                let elem_w = self.dpi_multi_dim_elem_width(&name);
                let out = Self::dpi_multi_dim_names(&name, &shape)
                    .into_iter()
                    .map(|en| {
                        self.get_signal_value_by_name(&en)
                            .unwrap_or_else(|| Value::zero(elem_w))
                    })
                    .collect();
                return (out, shape, None);
            }
            // A dynamic array or queue also has a `module.arrays` entry, but
            // its range is storage capacity: the live size bounds it.
            let live = self.dpi_open_array_live_size(&name);
            if let Some((lo, hi, elem_w)) = self.array_bounds_opt(&name) {
                let hi = live.map_or(hi, |n| lo + n as i64 - 1);
                let mut out = Vec::with_capacity((hi - lo + 1).max(0) as usize);
                // Compact-resolver fast path: if the array is in
                // array_first_id, walk the contiguous id range with no
                // per-element name allocation.
                if let Some(&(first_id, _, _)) = self.array_first_id.get(name.as_str()) {
                    for off in 0..(hi - lo + 1).max(0) as usize {
                        out.push(self.cell_read(first_id + off));
                    }
                } else {
                    for idx in lo..=hi {
                        let elem_name = format!("{}[{}]", name, idx);
                        let vv = if let Some(&id) = self.signal_name_to_id.get(elem_name.as_str()) {
                            self.signal_table[id].clone()
                        } else {
                            self.sig_get(&elem_name)
                                .cloned()
                                .unwrap_or_else(|| Value::zero(elem_w.max(1) as u32))
                        };
                        out.push(vv);
                    }
                }
                let (left, right) =
                    if live.is_none() && self.module.descending_arrays.contains(&name) {
                        (hi, lo)
                    } else {
                        (lo, hi)
                    };
                return (out, vec![(left, right)], None);
            }
            if let Some(n) = live {
                let out = (0..n)
                    .map(|i| {
                        self.get_signal_value_by_name(&format!("{}[{}]", name, i))
                            .unwrap_or_else(|| Value::zero(32))
                    })
                    .collect();
                return (out, vec![(0, n as i64 - 1)], None);
            }
        }
        // §35.5.6.1, §7.4.6 (#1862): unpacked array slices (`a[1:3]`,
        // `a[i+:3]`, `desc[3:1]`, `dyn[1:3]`) and sub-array rows (`m[1]`).
        // Captures element storage names once so `inout`/`output` writeback
        // never re-evaluates side-effecting slice indices.
        if let Some((vals, shape, names, elem_w)) = self.dpi_collect_open_array_slice(e) {
            return (vals, shape, Some(OpenArrayTargets::Names(names, elem_w)));
        }
        // §10.9.1: an assignment pattern (`'{1, 2, 3}`, `'{'{1, 2}, '{3, 4}}`)
        // is an unpacked array value — every element, not just the last.
        if let Some((vals, shape)) = self.dpi_collect_pattern(e) {
            return (vals, shape, None);
        }
        if let Some((elems, shape)) = self.dpi_array_elements(e) {
            let vals = elems.iter().map(|x| self.eval_expr(x)).collect();
            return (vals, shape, None);
        }
        if !self.dpi_open_array_fallback_is_scalar(e) {
            let key = format!("dpi_open_array:{}:{}", e.span.start, e.span.end);
            if !self.warned_system_tasks.contains(&key) {
                let sf = self.stall_pid_src_file(self.current_pid);
                let msg = match self.span_file_line_in(e.span, sf) {
                    Some(loc) => format!(
                        "[xezim][warning] DPI open-array actual at {} could not be resolved as an unpacked array; falling back to 1-element scalar (§35.5.6.1)",
                        loc
                    ),
                    None => "[xezim][warning] DPI open-array actual could not be resolved as an unpacked array; falling back to 1-element scalar (§35.5.6.1)".to_string(),
                };
                self.warn_system_task_once(&key, &msg);
            }
        }
        (vec![self.eval_expr(e)], vec![(0, 0)], None)
    }

    /// §35.5.6.1, §7.2: the elements (row-major) and shape of an unpacked
    /// array that has no storage name of its own: a member of a struct held in
    /// a class property (`c.st.a`), in an array element or in a queue. Each
    /// element is an expression, read and written as such.
    fn dpi_array_elements(
        &mut self,
        e: &Expression,
    ) -> Option<(Vec<Expression>, Vec<(i64, i64)>)> {
        const MAX: i64 = 1 << 24;
        let (_, rank) = self.receiver_decl_type(e, 0)?;
        if rank.is_element() {
            return None;
        }
        let mut shape = Vec::new();
        let mut elems = vec![e.clone()];
        // A dimension of a queue or dynamic array is asked of the array itself.
        while let Some(first) = elems.first().cloned() {
            let (_, rank) = self.receiver_decl_type(&first, 0)?;
            if rank.is_element() {
                break;
            }
            let left = self.dpi_dimension_bound("$left", &first)?;
            let right = self.dpi_dimension_bound("$right", &first)?;
            let (lo, hi) = (left.min(right), left.max(right));
            if hi - lo >= MAX || shape.len() >= 8 {
                return None;
            }
            let empty = left == 0 && right == -1;
            shape.push((left, right));
            if empty {
                elems.clear();
                break;
            }
            elems = elems
                .iter()
                .flat_map(|base| {
                    (lo..=hi).map(move |i| {
                        let mut index = Value::from_u64(i as u64, 64);
                        index.is_signed = true;
                        let index = Self::literal_of(&index, base.span);
                        Expression::new(
                            ExprKind::Index {
                                expr: Box::new(base.clone()),
                                index: Box::new(index),
                            },
                            base.span,
                        )
                    })
                })
                .collect();
        }
        Some((elems, shape))
    }

    /// `$left` or `$right` (`query`) of array `e`.
    fn dpi_dimension_bound(&mut self, query: &str, e: &Expression) -> Option<i64> {
        let call = SystemCallData { name: query.to_string(), args: vec![e.clone()] };
        self.eval_expr(&Expression::new(ExprKind::SystemCall(Box::new(call)), e.span)).to_i64()
    }

    /// The elements (row-major) and shape of a positional assignment
    /// pattern used as an unpacked-array actual; None for anything else.
    pub(super) fn dpi_collect_pattern(
        &mut self,
        e: &Expression,
    ) -> Option<(Vec<Value>, Vec<(i64, i64)>)> {
        let ExprKind::AssignmentPattern(items) = &self.unpacked_pattern(e).kind else {
            return None;
        };
        if items.is_empty()
            || !items
                .iter()
                .all(|it| matches!(it, crate::ast::expr::AssignmentPatternItem::Ordered(_)))
        {
            return None;
        }
        let n = items.len() as i64;
        let nested = items.iter().all(|it| {
            matches!(
                self.unpacked_pattern(it.expr()).kind,
                ExprKind::AssignmentPattern(_)
            )
        });
        if nested {
            let mut out = Vec::new();
            let mut inner: Option<Vec<(i64, i64)>> = None;
            for it in items {
                let (vals, shape) = self.dpi_collect_pattern(it.expr())?;
                if inner.as_ref().is_some_and(|s| *s != shape) {
                    return None;
                }
                inner = Some(shape);
                out.extend(vals);
            }
            let mut shape = vec![(0, n - 1)];
            shape.extend(inner.unwrap_or_default());
            return (shape.len() <= 4).then_some((out, shape));
        }
        let out = items.iter().map(|it| self.eval_expr(it.expr())).collect();
        Some((out, vec![(0, n - 1)]))
    }

    /// The `(lo, hi)` of each unpacked dimension of a fixed MULTI-
    /// dimensional array (`int a[2][3]`), outermost first; `None` for a
    /// one-dimensional array or anything else.
    pub(super) fn dpi_multi_dim_shape(&self, name: &str) -> Option<Vec<(i64, i64)>> {
        let shape = self.foreach_dims(name)?;
        (shape.len() > 1 && shape.len() <= 4 && shape.iter().all(|&(lo, hi)| hi >= lo))
            .then_some(shape)
    }

    pub(super) fn dpi_multi_dim_elem_width(&self, name: &str) -> u32 {
        if let Some((_, _, w)) = self.array_2d_opt(name) {
            return w.max(1);
        }
        self.array_nd_opt(name).map_or(32, |(_, w)| w.max(1))
    }

    /// Element names of a multi-dimensional array, row-major, each
    /// dimension in ascending index order (`a[0][0]`, `a[0][1]`, ...).
    pub(super) fn dpi_multi_dim_names(name: &str, shape: &[(i64, i64)]) -> Vec<String> {
        let mut names = vec![name.to_string()];
        for &(lo, hi) in shape {
            let mut next = Vec::with_capacity(names.len() * (hi - lo + 1) as usize);
            for n in &names {
                for i in lo..=hi {
                    next.push(format!("{}[{}]", n, i));
                }
            }
            names = next;
        }
        names
    }

    /// The element count of a dynamic array or queue actual; None for a
    /// fixed-size array.
    pub(super) fn dpi_open_array_live_size(&self, name: &str) -> Option<u64> {
        let is_fixed = self.has_array_entry(name)
            && !self.has_dynamic_array(name)
            && !self.has_queue_var(name);
        (!is_fixed
            && (self.has_dynamic_array(name)
                || self.sig_contains_key(&Self::name_with_suffix(name, ".size"))))
        .then(|| self.get_queue_size(name))
    }

    /// Write an output open array back to its actual, element by element
    /// in the order `dpi_collect_open_array` read them.
    fn dpi_writeback_open_array(
        &mut self,
        expr: &Expression,
        data: &[Value],
        captured: Option<&OpenArrayTargets>,
    ) {
        if let Some(OpenArrayTargets::Member(base, indices)) = captured {
            for (tuple, value) in Self::cartesian_indices(indices).into_iter().zip(data) {
                let target = tuple.into_iter().fold((**base).clone(), |expr, i| {
                    Self::append_index_expr(&expr, i)
                });
                self.assign_value(&target, value);
            }
            return;
        }
        if let Some(OpenArrayTargets::Names(names, elem_w)) = captured {
            let elem_w = (*elem_w).max(1);
            for (name_opt, d) in names.iter().zip(data) {
                let Some(en) = name_opt.as_deref() else {
                    continue;
                };
                let mut val = if d.is_real {
                    d.clone()
                } else {
                    d.resize(elem_w)
                };
                if let Some(&id) = self.signal_name_to_id.get(en) {
                    if is_packed_id(id) {
                        self.packed_store_value(id, &val);
                        continue;
                    }
                    val.is_signed = self.signal_signed[id];
                    if self.signal_table[id] != val {
                        self.mark_dirty_id(id);
                        write_sig!(self, id, val);
                        self.table_modified = true;
                    }
                } else {
                    if !val.is_real && self.signed_signals.contains(en) {
                        val.is_signed = true;
                    }
                    self.set_signal_value_by_name(en, val);
                }
            }
            return;
        }
        if let Some(name) = self.dpi_open_array_actual_name(expr) {
            if let Some(shape) = self.dpi_multi_dim_shape(&name) {
                let elem_w = self.dpi_multi_dim_elem_width(&name);
                for (en, d) in Self::dpi_multi_dim_names(&name, &shape).iter().zip(data) {
                    let v = if d.is_real {
                        d.clone()
                    } else {
                        d.resize(elem_w)
                    };
                    self.set_signal_value_by_name(en, v);
                }
                return;
            }
            let live = self.dpi_open_array_live_size(&name);
            if let Some((lo, hi, elem_w)) = self.array_bounds_opt(&name) {
                let hi = live.map_or(hi, |n| lo + n as i64 - 1);
                let elem_w = elem_w.max(1) as u32;
                let fit = |v: &Value| {
                    if v.is_real {
                        v.clone()
                    } else {
                        v.resize(elem_w)
                    }
                };
                // Compact-resolver fast path.
                if let Some(&(first_id, _, _)) = self.array_first_id.get(name.as_str()) {
                    for (off, d) in data.iter().enumerate().take((hi - lo + 1).max(0) as usize) {
                        let id = first_id + off;
                        let mut val = fit(d);
                        if is_packed_id(id) {
                            self.packed_store_value(id, &val);
                            continue;
                        }
                        val.is_signed = self.signal_signed[id];
                        if self.signal_table[id] != val {
                            self.mark_dirty_id(id);
                            write_sig!(self, id, val);
                            self.table_modified = true;
                        }
                    }
                    return;
                }
                for (idx, d) in (lo..=hi).zip(data) {
                    let elem_name = format!("{}[{}]", name, idx);
                    let mut val = fit(d);
                    if let Some(&id) = self.signal_name_to_id.get(elem_name.as_str()) {
                        val.is_signed = self.signal_signed[id];
                        if self.signal_table[id] != val {
                            self.mark_dirty_id(id);
                            write_sig!(self, id, val);
                            self.table_modified = true;
                        }
                    } else {
                        if self.signed_signals.contains(&elem_name) {
                            val.is_signed = true;
                        }
                        let changed = self.sig_get(&elem_name).is_none_or(|p| *p != val);
                        if changed {
                            self.mark_dirty(&elem_name);
                        }
                        self.sig_insert(elem_name, val);
                    }
                }
                return;
            }
            if let Some(n) = live {
                for (i, d) in data.iter().enumerate().take(n as usize) {
                    let elem_name = format!("{}[{}]", name, i);
                    let mut val = d.clone();
                    if let Some(old) = self.get_signal_value_by_name(&elem_name) {
                        if !val.is_real && !old.is_real {
                            val = val.resize(old.width);
                            val.is_signed = old.is_signed;
                        }
                    }
                    self.set_signal_value_by_name(&elem_name, val);
                }
                return;
            }
        }
        if let Some((elems, _)) = self.dpi_array_elements(expr) {
            for (elem, v) in elems.iter().zip(data) {
                let v = if v.is_real { v.clone() } else { v.resize(self.infer_lhs_width(elem)) };
                self.assign_value(elem, &v);
            }
            return;
        }
        if let Some(v0) = data.first() {
            let w = self.infer_lhs_width(expr);
            let v = if v0.is_real {
                v0.clone()
            } else {
                v0.resize(w as u32)
            };
            self.assign_value(expr, &v);
        }
    }

    /// §35.5.3: the scope a context import called without an instance
    /// prefix runs in — where its declaration is. An import declared only in
    /// a package runs in that package wherever it is called from. One
    /// declared in a design scope runs in the scope of the code calling it:
    /// the declaring scope of the running subroutine when that was declared
    /// in another instance, interface, generate block or package (`u.f()`,
    /// `pkg::f()`), else the running process's instance. Every such call ran
    /// in the calling process's instance, so `svGetScope` in an import called
    /// from a package, interface or generate-block function named the module.
    pub(super) fn dpi_context_scope(&self, sv_name: &str) -> String {
        let pkg = self.module.dpi_import_pkg.get(sv_name);
        let in_design = self.module.dpi_import_in_design.contains(sv_name);
        let root = self
            .m_scope_stack
            .first()
            .and_then(|f| f.strip_prefix(M_ROOT_MARK));
        match (root, pkg) {
            (_, Some(p)) if !in_design => p.clone(),
            (Some(r), Some(p)) if self.module.packages.contains(r) => p.clone(),
            (Some(r), _) => r.to_string(),
            (None, _) => match self.module.pkg_subr_owner.get(sv_name) {
                Some(p) if !in_design => p.clone(),
                _ => self.hier_path(&self.active_instance_scope()),
            },
        }
    }

    /// The actuals of an import call in formal order, named ones bound to
    /// their formals and omitted ones taken from the defaults; None when the
    /// call is already positional and complete.
    pub(super) fn dpi_bind_call_args(
        proto: &crate::ast::decl::DPIProto,
        args: &[Expression],
    ) -> Option<Vec<Expression>> {
        let ports = match proto {
            crate::ast::decl::DPIProto::Function(fd) => &fd.ports,
            crate::ast::decl::DPIProto::Task(td) => &td.ports,
        };
        let mut out = Self::normalize_call_args(ports, args);
        let have = out.as_ref().map_or(args.len(), |v| v.len());
        if have < ports.len() && ports[have].default.is_some() {
            let v = out.get_or_insert_with(|| args.to_vec());
            for p in &ports[have..] {
                match &p.default {
                    Some(d) => v.push(d.as_ref().clone()),
                    None => break,
                }
            }
        }
        out
    }

    pub(super) fn exec_dpi_import_call(
        &mut self,
        sv_name: &str,
        args: &[Expression],
    ) -> Option<Value> {
        self.exec_dpi_import_call_in(sv_name, args, None)
    }

    /// §35.5.6 / §13.5: an actual bound to an integral DPI formal converts as
    /// an assignment to the formal would, so a real rounds (§6.12.2) instead
    /// of passing its f64 bit pattern (`c_add(2.6, 3.4)` handed C 0s).
    pub(super) fn dpi_int_actual(
        &mut self,
        port: Option<&crate::ast::decl::FunctionPort>,
        e: &Expression,
    ) -> Value {
        self.dpi_int_actual_w(port, e, 64)
    }

    /// `dpi_int_actual` for a packed-vector formal of `width` bits: a real
    /// fills all of them (`1.0e30` into a `bit [127:0]`).
    ///
    /// §13.5, §35.5.6: an INPUT actual is assigned to its formal on entry,
    /// so it is context-determined by the formal's width (§11.6.1, §11.8.1)
    /// as an ordinary call's is (`actual_context_width`). Evaluated
    /// self-determined and widened afterwards, `f(a | (b << 1))` over one-bit
    /// `a`, `b` passed 0 and `f(x + y)` over 8-bit operands lost the carry.
    pub(super) fn dpi_int_actual_w(
        &mut self,
        port: Option<&crate::ast::decl::FunctionPort>,
        e: &Expression,
        width: u32,
    ) -> Value {
        let v = match port.and_then(|p| self.dpi_formal_ctx_width(p)) {
            Some(w) => self.eval_expr_ctx(e, w),
            None => self.eval_expr(e),
        };
        if v.is_real {
            Self::real_to_int(v.to_f64(), width.max(64))
        } else {
            v
        }
    }

    /// The width an import's input actual is evaluated at: the formal's,
    /// spelled out (`actual_context_width`) or through a typedef of a
    /// fixed-width integral type (`input my_int_t v`), resolved as the
    /// import's C signature resolves it (`dpi_resolve_typedef`).
    pub(super) fn dpi_formal_ctx_width(
        &self,
        port: &crate::ast::decl::FunctionPort,
    ) -> Option<u32> {
        if let Some(w) = self.actual_context_width(port) {
            return Some(w);
        }
        let dt = Self::dpi_typedef_ctx_type(port, &self.module.typedef_types)?;
        let w = super::elaborate::resolve_type_width(
            &dt,
            Some(&self.module.parameters),
            Some(&self.module.typedefs),
        );
        (w > 0).then_some(w)
    }

    /// The fixed-width integral type an import's typedef'd input formal
    /// (`input my_int_t v`) names, or None (see `dpi_formal_ctx_width`).
    pub(crate) fn dpi_typedef_ctx_type(
        port: &crate::ast::decl::FunctionPort,
        typedef_types: &HashMap<String, DataType>,
    ) -> Option<DataType> {
        if !matches!(port.data_type, DataType::TypeReference { .. })
            || !port.dimensions.is_empty()
            || !matches!(port.direction, PortDirection::Input)
        {
            return None;
        }
        let dt = Self::dpi_resolve_typedef_in(&port.data_type, typedef_types);
        (matches!(dt, DataType::IntegerAtom { .. }) || Self::packed_dims_are_constant(&dt))
            .then_some(dt)
    }

    /// §23.9 / §26.3: ordinary declarations in the calling scope hide a
    /// wildcard-imported DPI name. A package-qualified call remains explicit.
    pub(super) fn resolve_dpi_call_name<'a>(
        &self,
        sv_name: &'a str,
        via: Option<&str>,
    ) -> Option<std::borrow::Cow<'a, str>> {
        use std::borrow::Cow;
        if sv_name.contains("::") {
            return Some(Cow::Borrowed(sv_name));
        }
        if via.is_none()
            && self
                .class_context_stack
                .last()
                .and_then(|c| c.as_deref())
                .is_some_and(|class| self.class_has_method(class, sv_name))
        {
            return None;
        }
        if via.is_none() {
            if let Some(key) = self
                .m_scope_stack
                .first()
                .and_then(|f| f.strip_prefix(M_ROOT_MARK))
                .filter(|p| self.module.packages.contains(*p))
                .map(|p| format!("{p}::{sv_name}"))
                .filter(|key| self.module.dpi_imports.contains_key(key))
            {
                return Some(Cow::Owned(key));
            }
        }
        let activation = self.activation_scope.borrow();
        let scope = via
            .or(activation.as_deref())
            .unwrap_or(self.current_scope.as_str());
        let key = if scope.is_empty() || sv_name.contains('.') {
            Cow::Borrowed(sv_name)
        } else {
            Cow::Owned(format!("{scope}.{sv_name}"))
        };
        if !self.module.func_decl_scope.contains_key(key.as_ref())
            && (self.module.functions.contains_key(key.as_ref())
                || self.module.tasks.contains_key(key.as_ref()))
        {
            return None;
        }
        Some(Cow::Borrowed(sv_name))
    }

    /// The storage an unpacked-struct DPI actual names — a variable, an
    /// element or member select of one (`s`, `a[i]`, `o.inner`, `q[i]`,
    /// `obj.arr[i]`) — with every selector evaluated now, once for all of
    /// its members. None for a value (a pattern, a call, a conditional).
    fn dpi_struct_storage(&mut self, arg: &Expression) -> Option<Expression> {
        fn storage(e: &Expression) -> bool {
            match &e.kind {
                ExprKind::Ident(_) | ExprKind::This => true,
                ExprKind::Index { expr, .. } => { storage(expr) },
            ExprKind::MemberAccess(bx_member_access1) => { let expr = &bx_member_access1.expr; storage(expr) },
                ExprKind::Paren(inner) => storage(inner),
                _ => false,
            }
        }
        let arg = Self::unparen(arg);
        (storage(arg) && !matches!(arg.kind, ExprKind::This))
            .then(|| self.freeze_conditional_path(arg, true))
    }

    /// The lvalue of the leaf `sfx` (`.a`, `[1].x`, `.inner.arr[2]`, as
    /// `dpi_store_leaves` spells it) below the storage `base`.
    fn dpi_leaf_expr(base: &Expression, sfx: &str) -> Option<Expression> {
        let mut e = base.clone();
        let mut rest = sfx;
        while !rest.is_empty() {
            if let Some(r) = rest.strip_prefix('.') {
                let end = r.find(['.', '[']).unwrap_or(r.len());
                e = Self::append_member_expr(&e, &r[..end]);
                rest = &r[end..];
            } else {
                let r = rest.strip_prefix('[')?;
                let end = r.find(']')?;
                e = Self::index_expr(&e, r[..end].parse().ok()?);
                rest = &r[end + 1..];
            }
        }
        Some(e)
    }

    /// §35.6.1, H.7.8: copy the actual `arg` of the unpacked-struct (or
    /// struct-array) formal `port` into the C object of `ty` at `p`. A
    /// variable or a select of one is read member by member with its
    /// selectors evaluated once; any other actual (an assignment pattern,
    /// a struct-returning call, a conditional) is evaluated once into
    /// storage of the formal's type and read from there.
    ///
    /// Returns the flat name of a plain-variable actual whose leaves are
    /// stored under it, for the copy-out.
    ///
    /// # Safety
    /// `p` points at a valid, writable object of type `ty`.
    unsafe fn dpi_struct_copy_in(
        &mut self,
        ty: &dpi_export::DpiCType,
        port: &crate::ast::decl::FunctionPort,
        arg: &Expression,
        p: *mut u8,
        keep: &mut Vec<Vec<u8>>,
    ) -> Option<String> {
        // A plain variable (`s`, `o.inner`) has its leaves under its flat
        // name; a leaf found nowhere else (a class property) is read as a
        // member select.
        if let Some(flat) = self.dpi_plain_struct_name(arg) {
            let base = Self::unparen(arg);
            let mut stored = true;
            let mut get = |sfx: &str| {
                self.get_signal_value_by_name(&format!("{flat}{sfx}"))
                    .or_else(|| {
                        stored = false;
                        Self::dpi_leaf_expr(base, sfx).map(|e| self.eval_expr(&e))
                    })
            };
            // SAFETY: as the caller guarantees.
            unsafe { Self::dpi_store_leaves(ty, p, "", &mut get, keep) };
            return stored.then_some(flat);
        }
        if let Some(base) = self.dpi_struct_storage(arg) {
            let mut get = |sfx: &str| Self::dpi_leaf_expr(&base, sfx).map(|e| self.eval_expr(&e));
            // SAFETY: as the caller guarantees.
            unsafe { Self::dpi_store_leaves(ty, p, "", &mut get, keep) };
            return None;
        }
        self.with_formal_value_storage(arg, &port.data_type, &port.dimensions, |sim, name| {
            let mut get = |sfx: &str| sim.get_signal_value_by_name(&format!("{name}{sfx}"));
            // SAFETY: as the caller guarantees.
            unsafe { Self::dpi_store_leaves(ty, p, "", &mut get, keep) };
        });
        None
    }

    /// The flat storage name of an actual that is a plain variable or
    /// member path without selects (`s`, `top.s`, `o.inner`).
    fn dpi_plain_struct_name(&self, arg: &Expression) -> Option<String> {
        match &Self::unparen(arg).kind {
            ExprKind::Ident(h) if h.path.iter().all(|s| s.selects.is_empty()) => {
                Some(self.resolve_hier_name(h).into_owned())
            }
            _ => None,
        }
    }

    /// §35.6.2: copy an `output`/`inout` struct formal's leaves back to the
    /// actual, as an assignment to it after the call returns: its selectors
    /// are evaluated again, once for all of its members.
    /// `flat` is the name the copy-in found a plain variable's leaves under.
    fn dpi_struct_copy_out(
        &mut self,
        actual: &Expression,
        flat: Option<&str>,
        leaves: Vec<(String, Value)>,
    ) {
        if let Some(flat) = flat {
            for (sfx, v) in leaves {
                self.set_signal_value_by_name(&format!("{flat}{sfx}"), v);
            }
            return;
        }
        let Some(base) = self.dpi_struct_storage(actual) else {
            return;
        };
        for (sfx, v) in leaves {
            if let Some(lv) = Self::dpi_leaf_expr(&base, &sfx) {
                self.assign_value(&lv, &v);
            }
        }
    }

    /// `exec_dpi_import_call` for a call reached through a hierarchical
    /// prefix (`u_a.c_fn()`): `via` is that instance path (`u_a`).
    pub(super) fn exec_dpi_import_call_in(
        &mut self,
        sv_name: &str,
        args: &[Expression],
        via: Option<&str>,
    ) -> Option<Value> {
        // Taken before the actuals are evaluated: an import called in one of
        // them sets and takes its own.
        let call_span = take_dpi_call_span();
        let resolved_name = self.resolve_dpi_call_name(sv_name, via)?;
        let sv_name = resolved_name.as_ref();
        // §13.5.3 / §13.5.4: an import call binds its actuals like any
        // subroutine call — `.name(expr)` to the named formal, an omitted
        // one from its default. They were taken by position only, so a
        // named actual bound nothing and an omitted one passed 0.
        let bound_args;
        let args: &[Expression] = match self
            .module
            .dpi_imports
            .get(sv_name)
            .and_then(|spec| Self::dpi_bind_call_args(&spec.proto, args))
        {
            Some(v) => {
                bound_args = v;
                &bound_args
            }
            None => args,
        };
        if !self.dpi_bindings.contains_key(sv_name) {
            let c_name = self.module.dpi_imports.get(sv_name)?.c_name.clone();
            // Binding is attempted once per import; UVM's regex helpers are
            // called often enough that re-cloning the prototype showed.
            if !self.dpi_unsupported.contains(sv_name) && self.dpi_bind_tried.insert(sv_name.into())
            {
                let spec = self.module.dpi_imports.get(sv_name)?.clone();
                self.try_bind_dpi(sv_name, &spec);
            }
            // Built-in implementations of the UVM distribution's DPI-C
            // helpers (src/compiler/simulator/uvm_dpi.rs), so UVM runs
            // without +define+UVM_NO_DPI. A user-loaded shared library that
            // defines one of these symbols wins — the builtin only serves
            // symbols no library resolved.
            if !self.dpi_bindings.contains_key(sv_name) {
                if let Some(v) = self.exec_uvm_dpi_builtin(&c_name, sv_name, args) {
                    return Some(v);
                }
            }
        }
        let spec = self.module.dpi_imports.get(sv_name)?.clone();
        if self.dpi_unsupported.contains(sv_name) {
            return Some(Value::zero(32));
        }
        // Foreign code may read what the design wrote to a file.
        self.flush_file_writes();
        let Some(binding) = self.dpi_bindings.get(sv_name) else {
            // Calling an import that no library implements is fatal, as in the
            // reference simulator (#201): returning 0 let a run whose DPI
            // layer never loaded finish and exit 0.
            if self.dpi_unresolved.insert(sv_name.to_string()) {
                let msg = format!(
                    "DPI import '{}' has no implementation: C function '{}' is not in any --dpi-lib library",
                    sv_name, spec.c_name
                );
                self.emit_severity_text("Fatal", &msg);
                self.fatal_finish_number = Some(1);
                self.finished = true;
            }
            return Some(Value::zero(32));
        };
        let ret_kind = binding.ret;
        let arg_kinds = binding.arg_kinds.clone();
        let cif = binding.cif.clone();
        let fn_ptr = binding.fn_ptr;

        let mut arg_refs = Vec::with_capacity(arg_kinds.len());
        let mut i32_vals: Vec<Box<i32>> = Vec::with_capacity(arg_kinds.len());
        let mut u8_vals: Vec<Box<u8>> = Vec::with_capacity(arg_kinds.len());
        let mut u16_vals: Vec<Box<u16>> = Vec::with_capacity(arg_kinds.len());
        let mut i64_vals: Vec<Box<i64>> = Vec::with_capacity(arg_kinds.len());
        let mut f32_vals: Vec<Box<f32>> = Vec::with_capacity(arg_kinds.len());
        let mut f64_vals: Vec<Box<f64>> = Vec::with_capacity(arg_kinds.len());
        // libffi argument cells and output pointers remain live through the
        // call. Reserve their storage before taking addresses. A chandle
        // output needs both the chandle cell and a pointer to that cell.
        let mut ptr_vals: Vec<Box<*mut c_void>> = Vec::with_capacity(2 * arg_kinds.len());
        let mut string_ptr_cells: Vec<Box<*const std::ffi::c_char>> =
            Vec::with_capacity(arg_kinds.len());
        let mut open_arrays: Vec<(DpiOpenArrayArg, Option<OpenArrayTargets>)> =
            Vec::with_capacity(arg_kinds.len());
        let mut cstrings: Vec<CString> = Vec::with_capacity(arg_kinds.len());
        let mut logic_aval: Vec<Vec<u32>> = Vec::with_capacity(arg_kinds.len());
        // Unpacked-struct arguments: the C object and its type; strings
        // stored in them stay alive for the call.
        let mut struct_bufs: Vec<(Vec<u64>, Option<dpi_export::DpiCType>, Option<String>)> =
            Vec::with_capacity(arg_kinds.len());
        let mut struct_keep: Vec<Vec<u8>> = Vec::new();
        let mut writebacks: Vec<(usize, DpiArgKind, Expression)> = Vec::new();
        // The formal each input actual is assigned to (see `dpi_int_actual_w`).
        let ports: &[crate::ast::decl::FunctionPort] = match &spec.proto {
            crate::ast::decl::DPIProto::Function(fd) => &fd.ports,
            crate::ast::decl::DPIProto::Task(td) => &td.ports,
        };
        let in_port = |i: usize| ports.get(i);

        for (i, kind) in arg_kinds.iter().enumerate() {
            match kind {
                DpiArgKind::Int8In(_) | DpiArgKind::Int8Out(_) => {
                    let initial = args
                        .get(i)
                        .map(|e| self.dpi_int_actual(in_port(i), e).to_i64().unwrap_or(0))
                        .unwrap_or(0) as u8;
                    u8_vals.push(Box::new(initial));
                    if matches!(kind, DpiArgKind::Int8Out(_)) {
                        let value = u8_vals.last_mut().unwrap();
                        ptr_vals.push(Box::new(
                            std::ptr::from_mut(value.as_mut()).cast::<c_void>(),
                        ));
                        arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                        if let Some(expr) = args.get(i) {
                            writebacks.push((u8_vals.len() - 1, *kind, expr.clone()));
                        }
                    } else {
                        arg_refs.push(Arg::new(u8_vals.last().unwrap().as_ref()));
                    }
                }
                DpiArgKind::Int16In(_) | DpiArgKind::Int16Out(_) => {
                    let initial = args
                        .get(i)
                        .map(|e| self.dpi_int_actual(in_port(i), e).to_i64().unwrap_or(0))
                        .unwrap_or(0) as u16;
                    u16_vals.push(Box::new(initial));
                    if matches!(kind, DpiArgKind::Int16Out(_)) {
                        let value = u16_vals.last_mut().unwrap();
                        ptr_vals.push(Box::new(
                            std::ptr::from_mut(value.as_mut()).cast::<c_void>(),
                        ));
                        arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                        if let Some(expr) = args.get(i) {
                            writebacks.push((u16_vals.len() - 1, *kind, expr.clone()));
                        }
                    } else {
                        arg_refs.push(Arg::new(u16_vals.last().unwrap().as_ref()));
                    }
                }
                DpiArgKind::Int32In => {
                    let v = Box::new(
                        args.get(i)
                            .map(|e| {
                                self.dpi_int_actual(in_port(i), e).to_i64().unwrap_or(0) as i32
                            })
                            .unwrap_or(0),
                    );
                    i32_vals.push(v);
                    arg_refs.push(Arg::new(i32_vals.last().unwrap().as_ref()));
                }
                DpiArgKind::LogicIn => {
                    let v = Box::new(
                        args.get(i)
                            .map(|e| Self::dpi_svlogic_code(&self.dpi_int_actual(in_port(i), e)))
                            .unwrap_or(0),
                    );
                    u8_vals.push(v);
                    arg_refs.push(Arg::new(u8_vals.last().unwrap().as_ref()));
                }
                DpiArgKind::LogicOut => {
                    // An inout passes the actual's current x / z in; C writes
                    // one byte. The slot is an i32 so a C side that wrongly
                    // writes an int stays inside it; byte 0 is the svLogic.
                    let code = args
                        .get(i)
                        .map(|e| Self::dpi_svlogic_code(&self.eval_expr(e)))
                        .unwrap_or(0);
                    i32_vals.push(Box::new(i32::from_ne_bytes([code, 0, 0, 0])));
                    let slot = i32_vals.last_mut().unwrap().as_mut();
                    ptr_vals.push(Box::new(std::ptr::from_mut(slot).cast::<c_void>()));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if let Some(expr) = args.get(i) {
                        writebacks.push((i32_vals.len() - 1, *kind, expr.clone()));
                    }
                }
                DpiArgKind::BitIn => {
                    // A scalar two-state `bit` is a 1-bit value crossed as an
                    // svBit (`unsigned char`): the actual converts as an
                    // assignment to the 1-bit formal would (a real rounds
                    // first), so only bit 0 crosses (2 -> svBit 0).
                    let v = Box::new(
                        args.get(i)
                            .map(|e| {
                                (self.dpi_int_actual(in_port(i), e).get_bit(0) == LogicBit::One)
                                    as u8
                            })
                            .unwrap_or(0),
                    );
                    u8_vals.push(v);
                    arg_refs.push(Arg::new(u8_vals.last().unwrap().as_ref()));
                }
                DpiArgKind::BitOut => {
                    // inout/out: seed byte 0 with the actual's bit 0; C writes
                    // an svBit byte. The slot is an i32 so a C side that
                    // wrongly writes an int stays inside it.
                    let bit = args
                        .get(i)
                        .map(|e| (self.dpi_int_actual(None, e).get_bit(0) == LogicBit::One) as u8)
                        .unwrap_or(0);
                    i32_vals.push(Box::new(i32::from_ne_bytes([bit, 0, 0, 0])));
                    let slot = i32_vals.last_mut().unwrap().as_mut();
                    ptr_vals.push(Box::new(std::ptr::from_mut(slot).cast::<c_void>()));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if let Some(expr) = args.get(i) {
                        writebacks.push((i32_vals.len() - 1, *kind, expr.clone()));
                    }
                }
                DpiArgKind::Int64In => {
                    let v = Box::new(
                        args.get(i)
                            .map(|e| self.dpi_int_actual(in_port(i), e).to_i64().unwrap_or(0))
                            .unwrap_or(0),
                    );
                    i64_vals.push(v);
                    arg_refs.push(Arg::new(i64_vals.last().unwrap().as_ref()));
                }
                DpiArgKind::Real32In => {
                    let v = Box::new(
                        args.get(i)
                            .map(|e| self.eval_expr(e).to_f64() as f32)
                            .unwrap_or(0.0),
                    );
                    f32_vals.push(v);
                    arg_refs.push(Arg::new(f32_vals.last().unwrap().as_ref()));
                }
                DpiArgKind::Real64In => {
                    let v = Box::new(
                        args.get(i)
                            .map(|e| self.eval_expr(e).to_f64())
                            .unwrap_or(0.0),
                    );
                    f64_vals.push(v);
                    arg_refs.push(Arg::new(f64_vals.last().unwrap().as_ref()));
                }
                DpiArgKind::ChandleIn => {
                    let p = Box::new(
                        args.get(i)
                            .map(|e| {
                                self.eval_expr(e).to_u64().unwrap_or(0) as usize as *mut c_void
                            })
                            .unwrap_or(std::ptr::null_mut()),
                    );
                    ptr_vals.push(p);
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                }
                DpiArgKind::StringIn => {
                    let s = args
                        .get(i)
                        .map(|e| {
                            if let ExprKind::StringLiteral(t) = &e.kind {
                                t.clone()
                            } else {
                                self.eval_expr(e).to_sv_string()
                            }
                        })
                        .unwrap_or_default();
                    let c = CString::new(s).unwrap_or_else(|_| CString::new("").unwrap());
                    cstrings.push(c);
                    let ptr = cstrings
                        .last()
                        .unwrap()
                        .as_ptr()
                        .cast_mut()
                        .cast::<c_void>();
                    ptr_vals.push(Box::new(ptr));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                }
                DpiArgKind::StringOut => {
                    let init_s = args
                        .get(i)
                        .map(|e| {
                            if let ExprKind::StringLiteral(t) = &e.kind {
                                t.clone()
                            } else {
                                self.eval_expr(e).to_sv_string()
                            }
                        })
                        .unwrap_or_default();
                    let init_ptr: *const std::ffi::c_char = if init_s.is_empty() {
                        std::ptr::null()
                    } else {
                        let c = CString::new(init_s).unwrap_or_else(|_| CString::new("").unwrap());
                        cstrings.push(c);
                        cstrings.last().unwrap().as_ptr()
                    };
                    string_ptr_cells.push(Box::new(init_ptr));
                    let cell = string_ptr_cells.last_mut().unwrap().as_mut();
                    ptr_vals.push(Box::new(std::ptr::from_mut(cell).cast::<c_void>()));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if let Some(expr) = args.get(i) {
                        writebacks.push((string_ptr_cells.len() - 1, *kind, expr.clone()));
                    }
                }
                DpiArgKind::OpenArrayIn(elem) | DpiArgKind::OpenArrayOut(elem) => {
                    let (mut values, shape, captured) = self.dpi_collect_open_array(args.get(i));
                    // §35.5.6.1: C must not rely on an output formal's entry
                    // value. The reference simulator hands an output array a
                    // zeroed buffer and copies all of it back, so elements C
                    // leaves unwritten come back 0. inout keeps the actual.
                    let out_only = match &spec.proto {
                        crate::ast::decl::DPIProto::Function(fd) => fd.ports.get(i),
                        crate::ast::decl::DPIProto::Task(td) => td.ports.get(i),
                    }
                    .is_some_and(|pt| matches!(pt.direction, PortDirection::Output));
                    if out_only {
                        let zero = if matches!(elem, DpiOaElem::F32 | DpiOaElem::F64) {
                            Value::from_f64(0.0)
                        } else {
                            Value::zero(elem.width())
                        };
                        values.iter_mut().for_each(|v| *v = zero.clone());
                    }
                    let oa = DpiOpenArrayArg::new(*elem, &values, &shape);
                    open_arrays.push((oa, captured));
                    let p = Box::new(open_arrays.last_mut().unwrap().0.handle());
                    ptr_vals.push(p);
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if matches!(kind, DpiArgKind::OpenArrayOut(_)) {
                        if let Some(expr) = args.get(i) {
                            writebacks.push((open_arrays.len() - 1, *kind, expr.clone()));
                        }
                    }
                }
                DpiArgKind::VecLogicIn(width) => {
                    // Standard svLogicVecVal*: pointer to an interleaved array
                    // of {aval, bval} u32 pairs (see dpi_value_to_logic_interleaved).
                    let vv = args
                        .get(i)
                        .map(|e| self.dpi_int_actual_w(in_port(i), e, *width))
                        .unwrap_or_else(|| Value::zero(*width));
                    let buf = Self::dpi_value_to_logic_interleaved(&vv, *width);
                    logic_aval.push(buf);
                    let raw_ptr = logic_aval.last_mut().unwrap().as_mut_ptr().cast::<c_void>();
                    ptr_vals.push(Box::new(raw_ptr));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                }
                DpiArgKind::VecLogicOut(width) => {
                    let init = args
                        .get(i)
                        .map(|e| self.dpi_int_actual_w(None, e, *width))
                        .unwrap_or_else(|| Value::zero(*width));
                    let buf = Self::dpi_value_to_logic_interleaved(&init, *width);
                    logic_aval.push(buf);
                    let raw_ptr = logic_aval.last_mut().unwrap().as_mut_ptr().cast::<c_void>();
                    ptr_vals.push(Box::new(raw_ptr));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if let Some(expr) = args.get(i) {
                        writebacks.push((logic_aval.len() - 1, *kind, expr.clone()));
                    }
                }
                DpiArgKind::VecBitIn(width) => {
                    // 2-state `bit [N]` -> svBitVecVal* (just uint32_t*).
                    // ABI differs from VecLogicIn: no bval field.
                    let vv = args
                        .get(i)
                        .map(|e| self.dpi_int_actual_w(in_port(i), e, *width))
                        .unwrap_or_else(|| Value::zero(*width));
                    let aval = Self::dpi_value_to_bit_words(&vv, *width);
                    // Store in a dedicated Vec<Vec<u32>> to keep storage stable.
                    logic_aval.push(aval);
                    let raw_ptr = logic_aval.last_mut().unwrap().as_mut_ptr().cast::<c_void>();
                    // Put the actual data pointer (not a pointer-to-pointer) in the Box.
                    ptr_vals.push(Box::new(raw_ptr));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                }
                DpiArgKind::VecBitOut(width) => {
                    let init = args
                        .get(i)
                        .map(|e| self.dpi_int_actual_w(None, e, *width))
                        .unwrap_or_else(|| Value::zero(*width));
                    let aval = Self::dpi_value_to_bit_words(&init, *width);
                    logic_aval.push(aval);
                    let p = Box::new(logic_aval.last_mut().unwrap().as_mut_ptr().cast::<c_void>());
                    ptr_vals.push(p);
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if let Some(expr) = args.get(i) {
                        // Track which logical_aval slot to read back.
                        writebacks.push((logic_aval.len() - 1, *kind, expr.clone()));
                    }
                }
                DpiArgKind::StructIn | DpiArgKind::StructOut => {
                    let port = match &spec.proto {
                        crate::ast::decl::DPIProto::Function(fd) => fd.ports.get(i),
                        crate::ast::decl::DPIProto::Task(td) => td.ports.get(i),
                    };
                    let ty =
                        port.and_then(|p| self.dpi_c_type(&p.data_type, &p.dimensions, false).ok());
                    let size = match ty.as_ref() {
                        Some(t) => match t.checked_size_align() {
                            Some((s, _)) => s,
                            None => {
                                self.emit_severity_text(
                                    "Error",
                                    &format!(
                                        "DPI import '{}' struct/array argument layout overflows",
                                        sv_name
                                    ),
                                );
                                return None;
                            }
                        },
                        None => 8,
                    };
                    let mut buf = vec![0u64; size.div_ceil(8).max(1)];
                    let mut flat = None;
                    if let (Some(t), Some(p), Some(arg)) = (&ty, port, args.get(i)) {
                        // SAFETY: `buf` holds `size` bytes, the C object of `t`.
                        flat = unsafe {
                            self.dpi_struct_copy_in(
                                t,
                                p,
                                arg,
                                buf.as_mut_ptr().cast::<u8>(),
                                &mut struct_keep,
                            )
                        };
                    }
                    struct_bufs.push((buf, ty, flat));
                    let p = struct_bufs
                        .last_mut()
                        .unwrap()
                        .0
                        .as_mut_ptr()
                        .cast::<c_void>();
                    ptr_vals.push(Box::new(p));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if matches!(kind, DpiArgKind::StructOut) {
                        if let Some(expr) = args.get(i) {
                            writebacks.push((struct_bufs.len() - 1, *kind, expr.clone()));
                        }
                    }
                }
                DpiArgKind::Int32Out => {
                    let init = args
                        .get(i)
                        .map(|e| self.dpi_int_actual(None, e).to_i64().unwrap_or(0) as i32)
                        .unwrap_or(0);
                    i32_vals.push(Box::new(init));
                    let slot = i32_vals.last_mut().unwrap().as_mut();
                    ptr_vals.push(Box::new(std::ptr::from_mut(slot).cast::<c_void>()));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if let Some(expr) = args.get(i) {
                        writebacks.push((i32_vals.len() - 1, *kind, expr.clone()));
                    }
                }
                DpiArgKind::Int64Out => {
                    let init = args
                        .get(i)
                        .map(|e| self.dpi_int_actual(None, e).to_i64().unwrap_or(0))
                        .unwrap_or(0);
                    i64_vals.push(Box::new(init));
                    let slot = i64_vals.last_mut().unwrap().as_mut();
                    ptr_vals.push(Box::new(std::ptr::from_mut(slot).cast::<c_void>()));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if let Some(expr) = args.get(i) {
                        writebacks.push((i64_vals.len() - 1, *kind, expr.clone()));
                    }
                }
                DpiArgKind::Real32Out => {
                    let init = args
                        .get(i)
                        .map(|e| self.eval_expr(e).to_f64() as f32)
                        .unwrap_or(0.0);
                    f32_vals.push(Box::new(init));
                    let slot = f32_vals.last_mut().unwrap().as_mut();
                    ptr_vals.push(Box::new(std::ptr::from_mut(slot).cast::<c_void>()));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if let Some(expr) = args.get(i) {
                        writebacks.push((f32_vals.len() - 1, *kind, expr.clone()));
                    }
                }
                DpiArgKind::Real64Out => {
                    let init = args
                        .get(i)
                        .map(|e| self.eval_expr(e).to_f64())
                        .unwrap_or(0.0);
                    f64_vals.push(Box::new(init));
                    let slot = f64_vals.last_mut().unwrap().as_mut();
                    ptr_vals.push(Box::new(std::ptr::from_mut(slot).cast::<c_void>()));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if let Some(expr) = args.get(i) {
                        writebacks.push((f64_vals.len() - 1, *kind, expr.clone()));
                    }
                }
                DpiArgKind::ChandleOut => {
                    let init = args
                        .get(i)
                        .map(|e| self.eval_expr(e).to_u64().unwrap_or(0) as usize as *mut c_void)
                        .unwrap_or(std::ptr::null_mut());
                    ptr_vals.push(Box::new(init));
                    let cell = ptr_vals.last_mut().unwrap().as_mut();
                    let slot = std::ptr::from_mut(cell).cast::<c_void>();
                    ptr_vals.push(Box::new(slot));
                    arg_refs.push(Arg::new(ptr_vals.last().unwrap().as_ref()));
                    if let Some(expr) = args.get(i) {
                        writebacks.push((ptr_vals.len() - 2, *kind, expr.clone()));
                    }
                }
            }
        }

        // Set active simulator for VPI callbacks
        let self_ptr = self as *mut Simulator;
        let _active_sim_guard = ActiveSimGuard::enter(self_ptr);

        // Set the active DPI scope to match the import's declaration
        // site. DPI routines rely on `svGetScope` returning the caller's
        // enclosing scope so that scope-aware helpers find the right
        // package/module context (§35.5.3). A package import is in its
        // package (`pkg::foo` → `pkg`, or a bare name the package owns); a
        // module import is in the instance it is called through or running
        // in (`top.u_a`). The bare import name used to be taken as the
        // scope, so a module's context import saw a scope named after
        // itself.
        let scope_name: String = if let Some((pkg, _)) = sv_name.split_once("::") {
            pkg.to_string()
        } else if let Some(prefix) = via {
            self.hier_path(prefix)
        } else {
            self.dpi_context_scope(sv_name)
        };
        let prev_scope = ACTIVE_SCOPE.with(|cell| cell.get());
        let site =
            (call_span != crate::ast::Span::dummy()).then(|| (call_span, self.current_src_file()));
        let prev_site = DPI_CALL_SITE.with(|cell| cell.replace(site));
        if !scope_name.is_empty() {
            // Look up or create a scope handle and pin it for the
            // duration of this call.
            let scope_ptr = self.dpi_scopes.get_or_insert(&scope_name);
            ACTIVE_SCOPE.with(|cell| cell.set(scope_ptr));
        }

        let mut result = match ret_kind {
            DpiRetKind::Void => {
                unsafe {
                    cif.call::<()>(fn_ptr, &arg_refs);
                }
                Value::zero(32)
            }
            DpiRetKind::Int8(signed) | DpiRetKind::Int16(signed) => {
                // libffi writes narrow integral results to an ffi_arg slot.
                let rv: libffi::low::ffi_arg = unsafe { cif.call(fn_ptr, &arg_refs) };
                let width = if matches!(ret_kind, DpiRetKind::Int8(_)) {
                    8
                } else {
                    16
                };
                let mut value = Value::from_u64(rv as u64, width);
                value.is_signed = signed;
                value
            }
            DpiRetKind::Int32 => {
                // libffi stores an integral result narrower than ffi_arg as a
                // whole ffi_arg (8 bytes on x86-64): an i32 buffer was
                // overrun by 4 bytes on every call.
                let rv: u64 = unsafe { cif.call(fn_ptr, &arg_refs) };
                let mut v = Value::from_u64(rv as u32 as u64, 32);
                v.is_signed = true;
                v
            }
            DpiRetKind::Logic => {
                // libffi widens a return narrower than ffi_arg to a full
                // ffi_arg and stores all of it, so the buffer is a u64.
                let rv: u64 = unsafe { cif.call(fn_ptr, &arg_refs) };
                Self::dpi_svlogic_value(rv as u8)
            }
            DpiRetKind::Int64 => {
                let rv: i64 = unsafe { cif.call(fn_ptr, &arg_refs) };
                let mut v = Value::from_u64(rv as u64, 64);
                v.is_signed = true;
                v
            }
            DpiRetKind::Real32 => {
                let rv: f32 = unsafe { cif.call(fn_ptr, &arg_refs) };
                Value::from_f64(rv as f64)
            }
            DpiRetKind::Real64 => {
                let rv: f64 = unsafe { cif.call(fn_ptr, &arg_refs) };
                Value::from_f64(rv)
            }
            DpiRetKind::Chandle => {
                let rv: *mut c_void = unsafe { cif.call(fn_ptr, &arg_refs) };
                Value::from_u64(rv as usize as u64, 64)
            }
            DpiRetKind::String => {
                let rv: *const std::ffi::c_char = unsafe { cif.call(fn_ptr, &arg_refs) };
                if rv.is_null() {
                    Value::from_string("")
                } else {
                    let s = unsafe { CStr::from_ptr(rv) }.to_string_lossy();
                    Value::from_string(&s)
                }
            }
        };
        // §35.5.5: the C ABI hands a small integral return back promoted to
        // 32/64 bits; the SV side sees the DECLARED type. `byte unsigned`
        // returning 256 and `shortint` reading 65530 in an expression were
        // the symptoms (an assignment to a typed variable fitted it, a direct
        // use in `$display` did not).
        if matches!(ret_kind, DpiRetKind::Int32 | DpiRetKind::Int64) {
            if let crate::ast::decl::DPIProto::Function(fd) = &spec.proto {
                if let Some((w, signed)) = self.dpi_result_integral(&fd.return_type) {
                    if w > 0 && w <= 64 && (w != result.width || signed != result.is_signed) {
                        result = result.resize(w);
                        result.is_signed = signed;
                    }
                }
            }
        }

        // §35.9: a task that returns because of a disable must return 1, and
        // its outputs are not propagated.
        if self.dpi_unwinding {
            if matches!(spec.proto, crate::ast::decl::DPIProto::Task(_))
                && result.to_i64() != Some(1)
            {
                self.dpi_protocol_fatal(&format!(
                    "imported task '{}' was disabled but did not return 1",
                    sv_name
                ));
            }
            writebacks.clear();
        }
        // Write back output/ref/inout values.
        for (idx, kind, expr) in writebacks {
            match kind {
                DpiArgKind::Int8Out(signed) => {
                    if let Some(v) = u8_vals.get(idx) {
                        let mut value = Value::from_u64(**v as u64, 8);
                        value.is_signed = signed;
                        self.assign_value(&expr, &value);
                    }
                }
                DpiArgKind::Int16Out(signed) => {
                    if let Some(v) = u16_vals.get(idx) {
                        let mut value = Value::from_u64(**v as u64, 16);
                        value.is_signed = signed;
                        self.assign_value(&expr, &value);
                    }
                }
                DpiArgKind::Int32Out => {
                    if let Some(v) = i32_vals.get(idx) {
                        let w = self.infer_lhs_width(&expr);
                        self.assign_value(&expr, &Value::from_u64(**v as u32 as u64, w));
                    }
                }
                DpiArgKind::StructOut => {
                    if let Some((buf, Some(t), flat)) = struct_bufs.get(idx) {
                        let mut leaves = Vec::new();
                        // SAFETY: `buf` is the C object of `t` the call filled.
                        unsafe {
                            Self::dpi_load_leaves(t, buf.as_ptr().cast::<u8>(), "", &mut leaves)
                        };
                        self.dpi_struct_copy_out(&expr, flat.as_deref(), leaves);
                    }
                }
                DpiArgKind::LogicOut => {
                    if let Some(v) = i32_vals.get(idx) {
                        let w = self.infer_lhs_width(&expr);
                        let out = Self::dpi_svlogic_value(v.to_ne_bytes()[0]);
                        self.assign_value(&expr, &out.resize(w));
                    }
                }
                DpiArgKind::BitOut => {
                    if let Some(v) = i32_vals.get(idx) {
                        let w = self.infer_lhs_width(&expr);
                        // An svBit carries 0 or 1: keep bit 0 of the byte C
                        // wrote, then widen to the actual.
                        let out = Value::from_u64((v.to_ne_bytes()[0] & 1) as u64, 1);
                        self.assign_value(&expr, &out.resize(w.max(1)));
                    }
                }
                DpiArgKind::Int64Out => {
                    if let Some(v) = i64_vals.get(idx) {
                        let w = self.infer_lhs_width(&expr);
                        let mut out = Value::from_u64(**v as u64, w.max(64));
                        out.is_signed = true;
                        self.assign_value(&expr, &out.resize(w));
                    }
                }
                DpiArgKind::Real64Out => {
                    if let Some(v) = f64_vals.get(idx) {
                        self.assign_value(&expr, &Value::from_f64(**v));
                    }
                }
                DpiArgKind::Real32Out => {
                    if let Some(v) = f32_vals.get(idx) {
                        self.assign_value(&expr, &Value::from_f64(**v as f64));
                    }
                }
                DpiArgKind::ChandleOut => {
                    if let Some(v) = ptr_vals.get(idx) {
                        self.assign_value(&expr, &Value::from_u64((**v) as usize as u64, 64));
                    }
                }
                DpiArgKind::StringOut => {
                    if let Some(v) = string_ptr_cells.get(idx) {
                        let s = if (**v).is_null() {
                            String::new()
                        } else {
                            unsafe { CStr::from_ptr(**v) }.to_string_lossy().to_string()
                        };
                        self.assign_value(&expr, &Value::from_string(&s));
                    }
                }
                DpiArgKind::OpenArrayOut(_) => {
                    if let Some((oa, captured)) = open_arrays.get(idx) {
                        let values = oa.values();
                        self.dpi_writeback_open_array(&expr, &values, captured.as_ref());
                    }
                }
                DpiArgKind::VecLogicOut(width) => {
                    if idx < logic_aval.len() {
                        let out = Self::dpi_logic_interleaved_to_value(&logic_aval[idx], width);
                        let w = self.infer_lhs_width(&expr);
                        self.assign_value(&expr, &out.resize(w));
                    }
                }
                DpiArgKind::VecBitOut(width) if idx < logic_aval.len() => {
                    // 2-state: only aval, no bval
                    let out = Self::dpi_logic_words_to_value(&logic_aval[idx], &[], width);
                    let w = self.infer_lhs_width(&expr);
                    self.assign_value(&expr, &out.resize(w));
                }
                _ => {}
            }
        }

        if spec.property == Some(crate::ast::decl::DPIProperty::Pure) {
            // No side effects expected; kept for future optimization hooks.
            let _ = &mut result;
        }
        // Restore the previous DPI scope so nested DPI calls don't
        // leak scope state across invocations.
        ACTIVE_SCOPE.with(|cell| cell.set(prev_scope));
        DPI_CALL_SITE.with(|cell| cell.set(prev_site));
        Some(result)
    }

    pub fn run(&mut self) {
        // `kill -USR1 <pid>` on a live run prints the hang report.
        install_hang_report_handler();
        self.compile();
        self.simulate();
    }
}

/// The address of the C symbol `cname` (NUL-terminated) in the global symbol
/// scope: the executable, the libraries it was linked with (the C library)
/// and every library opened `RTLD_GLOBAL`. `None` when no loaded object
/// defines it.
#[cfg(unix)]
fn loaded_c_symbol(cname: &[u8]) -> Option<*mut c_void> {
    // SAFETY: `cname` is NUL-terminated, and `dlsym` only looks the name up.
    let p = unsafe { libc::dlsym(libc::RTLD_DEFAULT, cname.as_ptr().cast()) };
    (!p.is_null()).then_some(p)
}

#[cfg(not(unix))]
fn loaded_c_symbol(_cname: &[u8]) -> Option<*mut c_void> {
    None
}

thread_local! {
    /// The span of the import call about to run, set where the call is
    /// evaluated and taken by `exec_dpi_import_call_in`.
    static DPI_CALL_SPAN: std::cell::Cell<crate::ast::Span> =
        const { std::cell::Cell::new(crate::ast::Span::dummy()) };
    /// §H.9.4: the span and source file of the import call running now.
    static DPI_CALL_SITE: std::cell::Cell<Option<(crate::ast::Span, Option<u32>)>> =
        const { std::cell::Cell::new(None) };
    /// The file name `svGetCallerInfo` last returned, valid until the next
    /// call.
    static DPI_CALLER_FILE: std::cell::RefCell<std::ffi::CString> =
        std::cell::RefCell::new(std::ffi::CString::default());
}

/// Remember the span of the import call about to be made.
pub(super) fn set_dpi_call_span(span: crate::ast::Span) {
    DPI_CALL_SPAN.with(|c| c.set(span));
}

fn take_dpi_call_span() -> crate::ast::Span {
    DPI_CALL_SPAN.with(|c| c.replace(crate::ast::Span::dummy()))
}

/// Backend of `svGetCallerInfo` (§H.9.4, `src/svdpi_shim.c`): the file and
/// line of the SystemVerilog call of the running import. Returns 0, leaving
/// both untouched, when that is not known (a call from compiled code).
///
/// # Safety
/// `file_name` and `line_number` must each be null or valid for a write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn xezim_dpi_caller_info(
    file_name: *mut *const libc::c_char,
    line_number: *mut libc::c_int,
) -> libc::c_int {
    let Some((span, src)) = DPI_CALL_SITE.with(|c| c.get()) else {
        return 0;
    };
    let Some((file, line)) =
        try_active_dpi("svGetCallerInfo", |sim| sim.span_file_and_line(span, src)).flatten()
    else {
        return 0;
    };
    let (Ok(file), Ok(line)) = (std::ffi::CString::new(file), libc::c_int::try_from(line)) else {
        return 0;
    };
    DPI_CALLER_FILE.with(|f| {
        let mut f = f.borrow_mut();
        *f = file;
        // SAFETY: the caller's contract; the string lives in this
        // thread-local until the next call replaces it.
        unsafe {
            if !file_name.is_null() {
                *file_name = f.as_ptr();
            }
            if !line_number.is_null() {
                *line_number = line;
            }
        }
    });
    1
}
