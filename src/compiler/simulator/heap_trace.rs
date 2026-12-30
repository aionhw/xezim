//! Conservative tracing of values and captured syntax for class reachability.
//!
//! This visits Serde's structural representation without building an encoding.
//! In particular it covers AST alternatives omitted by ad-hoc expression walkers.
//! It may retain an integer that happens to equal a handle. It never evaluates SV
//! expressions or treats a missing/unknown type as proof that a value is scalar.
//! The collector's root inventory and sweep are separate from this visitor.

use serde::{ser, Serialize, Serializer};

const DENSE_SLOT_LIMIT: usize = 1 << 20;
const PAGE_WORDS: usize = 64;

type SlotPage = [u64; PAGE_WORDS];

enum SlotWords {
    Dense(Vec<u64>),
    Paged(xezim_core::hasher::HashMap<usize, Box<SlotPage>>),
}

/// One bit per slot. Once the handle space grows large, only allocate pages
/// containing candidates. Handles stay monotonic even after slots are freed.
pub(super) struct SlotBits {
    len: usize,
    words: SlotWords,
}

impl SlotBits {
    pub fn new(len: usize) -> Self {
        let words = if len <= DENSE_SLOT_LIMIT {
            SlotWords::Dense(vec![0; len.div_ceil(64)])
        } else {
            SlotWords::Paged(Default::default())
        };
        Self { len, words }
    }

    pub fn get(&self, i: usize) -> bool {
        if i >= self.len {
            return false;
        }
        let index = i / 64;
        let word = match &self.words {
            SlotWords::Dense(words) => words[index],
            SlotWords::Paged(pages) => pages
                .get(&(index / PAGE_WORDS))
                .map_or(0, |page| page[index % PAGE_WORDS]),
        };
        word & (1 << (i % 64)) != 0
    }

    /// Sets bit `i`, returning whether it was clear. Out of range: false.
    pub fn set(&mut self, i: usize) -> bool {
        if i >= self.len {
            return false;
        }
        let index = i / 64;
        let word = match &mut self.words {
            SlotWords::Dense(words) => &mut words[index],
            SlotWords::Paged(pages) => {
                let page = pages
                    .entry(index / PAGE_WORDS)
                    .or_insert_with(|| Box::new([0; PAGE_WORDS]));
                &mut page[index % PAGE_WORDS]
            }
        };
        let mask = 1 << (i % 64);
        let was_clear = *word & mask == 0;
        *word |= mask;
        was_clear
    }
}

#[derive(Debug)]
pub(super) struct TraceError;
impl std::fmt::Display for TraceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("class reachability serialization failed")
    }
}
impl std::error::Error for TraceError {}
impl ser::Error for TraceError {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Self
    }
}

/// Candidates only: callers must intersect these with allocated heap slots.
/// False positives retain objects; a serialization error must abort collection.
pub(super) struct HandleTrace {
    pub candidates: SlotBits,
    found: Vec<usize>,
    value_words: Vec<u64>,
    xz_words: Vec<u64>,
    capture_words: u8,
}
impl HandleTrace {
    pub fn new(heap_len: usize) -> Self {
        Self {
            candidates: SlotBits::new(heap_len),
            found: Vec::new(),
            value_words: Vec::new(),
            xz_words: Vec::new(),
            capture_words: 0,
        }
    }
    pub fn can_candidate(&self, n: u64) -> bool {
        n != 0 && n < self.candidates.len as u64
    }

    pub fn candidate(&mut self, n: u64) {
        if n != 0
            && let Ok(n) = usize::try_from(n)
            && self.candidates.set(n)
        {
            self.found.push(n);
        }
    }
    /// Queue each newly reached handle once. Keep its bit set across
    /// subsequent edges so cycles and shared subgraphs are visited once.
    pub fn append_candidates(&mut self, target: &mut Vec<usize>) {
        target.append(&mut self.found);
    }
    /// Common small runtime values carry their bits inline. Apply the same
    /// candidate rules as the Serde visitor without traversing its fields.
    pub fn trace_value(&mut self, value: &super::Value) -> Result<(), TraceError> {
        if value.width > 64 {
            return self.trace(value);
        }
        let (bits, xz) = value.raw_bits();
        self.candidate(bits);
        if value.width >= 56 {
            self.packed_event_handle(&(bits & !xz).to_be_bytes());
        }
        Ok(())
    }

    pub fn trace_storage_key(&mut self, key: &str) {
        self.text_pieces(key);
    }

    pub fn trace<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TraceError> {
        value.serialize(&mut *self)
    }
    /// Trace the base of a positional run. Its implicit indices are offsets
    /// in a fixed array, queue or dynamic array (§7.4, §7.5, §7.10).
    /// Explicit keys, including class-handle associative keys, are traced
    /// separately through the ordinary keyed store.
    pub fn elem_run_base(&mut self, name: &str) {
        if let Some(rest) = name.strip_prefix("\u{2}inst")
            && let Some((owner, _)) = rest.split_once('#')
            && let Ok(handle) = owner.parse::<u64>()
        {
            self.candidate(handle);
        }
        // A nested run's base can itself contain an associative key.
        self.text_pieces(name);
    }
    fn text_pieces(&mut self, text: &str) {
        for piece in text.split(['.', '[', ']', ':']) {
            let number = piece
                .split_once('#')
                .map(|(owner, _)| owner)
                .unwrap_or(piece);
            if let Ok(n) = number.parse::<u64>() {
                self.candidate(n);
            }
        }
    }
    fn text(&mut self, text: &str) {
        if let Some(rest) = text.strip_prefix("\u{2}inst")
            && let Some((owner, _)) = rest.split_once('#')
            && let Ok(handle) = owner.parse::<u64>()
        {
            self.candidate(handle);
        }

        // Captured handle literals are decimal strings (see the owners built
        // from `format!("{}#{}", handle, member)` and `\u{2}inst<dec>#<event>`.
        // A handle index is never stored in hex; the radix-2/8/16 parses below
        // were pure false-positive surface (a hex-only identifier string such
        // as `dead` would otherwise claim a handle it does not hold). Only the
        // decimal parse is kept, so no live handle is ever dropped.
        if text
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'_' || b == b'+')
        {
            let digits = text.replace('_', "");
            if let Ok(n) = u64::from_str_radix(&digits, 10) {
                self.candidate(n);
            }
        }
        // Object-owned storage and class-handle associative keys can be the
        // only references in a continuation. Include numeric indices as well:
        // without the owner's key type, excluding them would be unsound.
        // (Only a piece of decimal digits parses.)
        if !text.bytes().any(|b| b.is_ascii_digit()) {
            return;
        }
        self.text_pieces(text);
    }
    fn finish_value(&mut self) {
        // SV event queues encode the owning object in a packed string. Match
        // the ASCII prefix as bytes: event names can contain non-UTF-8 content.
        // to_sv_string clears X/Z bits, so decode that same value plane.
        let words: Vec<u64> = self
            .value_words
            .iter()
            .enumerate()
            .map(|(i, value)| value & !self.xz_words.get(i).copied().unwrap_or(0))
            .collect();
        if !words.iter().any(|w| w.to_be_bytes().contains(&2)) {
            return;
        }
        let bytes: Vec<u8> = words.iter().rev().flat_map(|w| w.to_be_bytes()).collect();
        self.packed_event_handle(&bytes);
    }

    fn packed_event_handle(&mut self, bytes: &[u8]) {
        let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
        let Some(rest) = bytes[start..].strip_prefix(b"\x02inst") else {
            return;
        };
        let mut handle = 0u64;
        let mut digits = 0;
        for &byte in rest {
            if byte == b'#' && digits > 0 {
                self.candidate(handle);
                return;
            }
            if !byte.is_ascii_digit() {
                return;
            }
            let Some(next) = handle
                .checked_mul(10)
                .and_then(|h| h.checked_add((byte - b'0') as u64))
            else {
                return;
            };
            handle = next;
            digits += 1;
        }
    }
}

pub(super) struct Fields<'a> {
    trace: &'a mut HandleTrace,
    skip: bool,
    kind: &'static str,
}
impl<'a> Serializer for &'a mut HandleTrace {
    type Ok = ();
    type Error = TraceError;
    type SerializeSeq = Fields<'a>;
    type SerializeTuple = Fields<'a>;
    type SerializeTupleStruct = Fields<'a>;
    type SerializeTupleVariant = Fields<'a>;
    type SerializeMap = Fields<'a>;
    type SerializeStruct = Fields<'a>;
    type SerializeStructVariant = Fields<'a>;
    fn serialize_i8(self, v: i8) -> Result<(), TraceError> {
        if let Ok(n) = u64::try_from(v) {
            self.candidate(n);
        }
        Ok(())
    }
    fn serialize_i16(self, v: i16) -> Result<(), TraceError> {
        if let Ok(n) = u64::try_from(v) {
            self.candidate(n);
        }
        Ok(())
    }
    fn serialize_i32(self, v: i32) -> Result<(), TraceError> {
        if let Ok(n) = u64::try_from(v) {
            self.candidate(n);
        }
        Ok(())
    }
    fn serialize_i64(self, v: i64) -> Result<(), TraceError> {
        if let Ok(n) = u64::try_from(v) {
            self.candidate(n);
        }
        Ok(())
    }
    fn serialize_i128(self, v: i128) -> Result<(), TraceError> {
        if let Ok(n) = u64::try_from(v) {
            self.candidate(n);
        }
        Ok(())
    }
    fn serialize_u8(self, v: u8) -> Result<(), TraceError> {
        self.candidate(v as u64);
        Ok(())
    }
    fn serialize_u16(self, v: u16) -> Result<(), TraceError> {
        self.candidate(v as u64);
        Ok(())
    }
    fn serialize_u32(self, v: u32) -> Result<(), TraceError> {
        self.candidate(v as u64);
        Ok(())
    }
    fn serialize_u64(self, v: u64) -> Result<(), TraceError> {
        match self.capture_words {
            1 => self.value_words.push(v),
            2 => {
                self.xz_words.push(v);
                return Ok(());
            }
            _ => {}
        }
        self.candidate(v);
        Ok(())
    }
    fn serialize_u128(self, v: u128) -> Result<(), TraceError> {
        if let Ok(n) = u64::try_from(v) {
            self.candidate(n);
        }
        Ok(())
    }
    fn serialize_bool(self, _: bool) -> Result<(), TraceError> {
        Ok(())
    }
    fn serialize_f32(self, _: f32) -> Result<(), TraceError> {
        Ok(())
    }
    fn serialize_f64(self, _: f64) -> Result<(), TraceError> {
        Ok(())
    }
    fn serialize_char(self, _: char) -> Result<(), TraceError> {
        Ok(())
    }
    fn serialize_str(self, v: &str) -> Result<(), TraceError> {
        self.text(v);
        Ok(())
    }
    fn serialize_bytes(self, v: &[u8]) -> Result<(), TraceError> {
        // Serde AST/Value do not encode handles as bytes. Trace each aligned
        // word conservatively if a future serializable runtime state does.
        for bytes in v.windows(8) {
            let bytes: [u8; 8] = bytes.try_into().unwrap();
            self.candidate(u64::from_le_bytes(bytes));
            self.candidate(u64::from_be_bytes(bytes));
        }
        Ok(())
    }
    fn serialize_none(self) -> Result<(), TraceError> {
        Ok(())
    }
    fn serialize_some<T: Serialize + ?Sized>(self, v: &T) -> Result<(), TraceError> {
        v.serialize(self)
    }
    fn serialize_unit(self) -> Result<(), TraceError> {
        Ok(())
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<(), TraceError> {
        Ok(())
    }
    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
    ) -> Result<(), TraceError> {
        Ok(())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        v: &T,
    ) -> Result<(), TraceError> {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        v: &T,
    ) -> Result<(), TraceError> {
        v.serialize(self)
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, TraceError> {
        Ok(Fields {
            trace: self,
            skip: false,
            kind: "",
        })
    }
    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, TraceError> {
        Ok(Fields {
            trace: self,
            skip: false,
            kind: "",
        })
    }
    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct, TraceError> {
        Ok(Fields {
            trace: self,
            skip: false,
            kind: "",
        })
    }
    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, TraceError> {
        Ok(Fields {
            trace: self,
            skip: false,
            kind: "",
        })
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, TraceError> {
        Ok(Fields {
            trace: self,
            skip: false,
            kind: "",
        })
    }
    fn serialize_struct(
        self,
        name: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStruct, TraceError> {
        if name == "Value" {
            self.value_words.clear();
            self.xz_words.clear();
        }
        Ok(Fields {
            trace: self,
            skip: name == "Span",
            kind: name,
        })
    }
    fn serialize_struct_variant(
        self,
        name: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant, TraceError> {
        Ok(Fields {
            trace: self,
            skip: false,
            kind: name,
        })
    }
}
impl ser::SerializeSeq for Fields<'_> {
    type Ok = ();
    type Error = TraceError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TraceError> {
        self.trace.trace(value)
    }
    fn end(self) -> Result<(), TraceError> {
        Ok(())
    }
}
impl ser::SerializeTuple for Fields<'_> {
    type Ok = ();
    type Error = TraceError;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TraceError> {
        self.trace.trace(value)
    }
    fn end(self) -> Result<(), TraceError> {
        Ok(())
    }
}
impl ser::SerializeTupleStruct for Fields<'_> {
    type Ok = ();
    type Error = TraceError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TraceError> {
        self.trace.trace(value)
    }
    fn end(self) -> Result<(), TraceError> {
        Ok(())
    }
}
impl ser::SerializeTupleVariant for Fields<'_> {
    type Ok = ();
    type Error = TraceError;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TraceError> {
        self.trace.trace(value)
    }
    fn end(self) -> Result<(), TraceError> {
        Ok(())
    }
}
impl ser::SerializeMap for Fields<'_> {
    type Ok = ();
    type Error = TraceError;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TraceError> {
        self.trace.trace(value)
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), TraceError> {
        self.trace.trace(value)
    }
    fn end(self) -> Result<(), TraceError> {
        Ok(())
    }
}
impl ser::SerializeStruct for Fields<'_> {
    type Ok = ();
    type Error = TraceError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), TraceError> {
        if !self.skip
            && match self.kind {
                "Value" => key == "storage",
                "WidePlanes" => matches!(key, "val" | "xz"),
                _ => true,
            }
        {
            let old = self.trace.capture_words;
            if (self.kind == "ValueStorage" && key == "val_bits")
                || (self.kind == "WidePlanes" && key == "val")
            {
                self.trace.capture_words = 1;
            }
            if (self.kind == "ValueStorage" && key == "xz_bits")
                || (self.kind == "WidePlanes" && key == "xz")
            {
                self.trace.capture_words = 2;
            }
            let result = self.trace.trace(value);
            self.trace.capture_words = old;
            result?;
        }
        Ok(())
    }
    fn end(self) -> Result<(), TraceError> {
        if self.kind == "Value" {
            self.trace.finish_value();
        }
        Ok(())
    }
}
impl ser::SerializeStructVariant for Fields<'_> {
    type Ok = ();
    type Error = TraceError;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), TraceError> {
        if !self.skip {
            let old = self.trace.capture_words;
            if (self.kind == "ValueStorage" && key == "val_bits")
                || (self.kind == "WidePlanes" && key == "val")
            {
                self.trace.capture_words = 1;
            }
            if (self.kind == "ValueStorage" && key == "xz_bits")
                || (self.kind == "WidePlanes" && key == "xz")
            {
                self.trace.capture_words = 2;
            }
            let result = self.trace.trace(value);
            self.trace.capture_words = old;
            result?;
        }
        Ok(())
    }
    fn end(self) -> Result<(), TraceError> {
        if self.kind == "Value" {
            self.trace.finish_value();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{
        decl::ConstraintItem,
        expr::{AssignmentPatternItem, ExprKind, Expression, NumberBase, NumberLiteral, RandomizeWithData, SvaClockedData},
        stmt::Pattern,
        Span,
    };
    fn lit(n: u64) -> Expression {
        Expression::new(
            ExprKind::Number(Box::new(NumberLiteral::Integer {
                size: Some(64),
                signed: false,
                base: NumberBase::Decimal,
                value: n.to_string(),
                cached_val: crate::ast::cache::LiteralCache::new(None),
            })),
            Span::new(600, 601),
        )
    }
    #[test]
    fn traces_captures_in_nested_ast_alternatives_without_evaluation() {
        let expr = Expression::new(
            ExprKind::RandomizeWith(Box::new(RandomizeWithData {
                call: Box::new(lit(101)),
                constraints: vec![ConstraintItem::Expr(Expression::new(
                    ExprKind::Matches {
                        expr: Box::new(Expression::new(
                            ExprKind::WithClause {
                                expr: Box::new(lit(102)),
                                filter: Box::new(lit(103)),
                            },
                            Span::dummy(),
                        )),
                        pattern: Box::new(Pattern::Expr(Expression::new(
                            ExprKind::AssignmentPattern(vec![AssignmentPatternItem::Keyed(
                                lit(104),
                                Expression::new(
                                    ExprKind::SvaClocked(Box::new(SvaClockedData {
                                        events: vec![],
                                        body: Box::new(lit(105)),
                                    })),
                                    Span::dummy(),
                                ),
                            )]),
                            Span::dummy(),
                        ))),
                    },
                    Span::dummy(),
                ))],
            })),
            Span::dummy(),
        );
        let mut trace = HandleTrace::new(1000);
        trace.trace(&expr).unwrap();
        for h in 101..=105 {
            assert!(trace.candidates.get(h), "missing captured handle {h}");
        }
        assert!(
            !trace.candidates.get(600) && !trace.candidates.get(601),
            "source spans are not references"
        );
    }
    #[test]
    fn sparse_slot_bits_allocate_only_touched_pages() {
        use super::{SlotBits, SlotWords};
        let mut bits = SlotBits::new(100_000_001);
        assert!(bits.set(7));
        assert!(bits.set(100_000_000));
        assert!(!bits.set(100_000_001));
        assert!(bits.get(7));
        assert!(bits.get(100_000_000));
        assert!(!bits.set(7));
        assert!(!bits.get(500_000));
        let SlotWords::Paged(pages) = &bits.words else {
            panic!("large historic heap should use sparse pages");
        };
        assert_eq!(pages.len(), 2);
    }

    #[test]
    fn value_geometry_does_not_keep_heap_slots_live() {
        use crate::compiler::simulator::Value;
        let mut trace = HandleTrace::new(1000);
        trace.trace(&Value::zero(257)).unwrap();
        trace.trace(&Value::from_inline(0, 490, 64)).unwrap();
        assert!(!trace.candidates.get(257));
        assert!(!trace.candidates.get(490));
    }

    #[test]
    fn traces_owned_names_associative_keys_and_wide_values() {
        let mut trace = HandleTrace::new(1000);
        trace.trace(&["123#members[456]", "top.map[789]"]).unwrap();
        trace
            .trace(&crate::compiler::simulator::Value::from_u64(321, 128))
            .unwrap();
        trace
            .trace(&crate::compiler::simulator::Value::from_string(
                "\u{2}inst654#event",
            ))
            .unwrap();
        trace.trace("\u{2}inst655#event").unwrap();
        trace
            .trace(&crate::compiler::simulator::Value::from_string(
                "\u{2}inst656#é",
            ))
            .unwrap();
        for h in [123, 456, 789, 321, 654, 655, 656] {
            assert!(trace.candidates.get(h));
        }
    }

    /// Only the DECIMAL parse of a handle string may claim a candidate.
    /// Hex-digit-only strings must not grab a handle index they do not hold
    /// (a retained false positive); a decimal index must always be traced so
    /// no live handle is ever dropped.
    #[test]
    fn hex_only_strings_do_not_create_candidates_but_decimal_ones_do() {
        let mut trace = HandleTrace::new(1000);
        // Under the old radix-2/8/16 parses, `dead` claimed 0xDEAD = 57005 and
        // `1234` also claimed binaries/octals; a user object stored at those
        // indexes would have been falsely pinned.
        assert!(!trace.candidates.get(57_005));
        for s in ["dead", "1e3", "777", "0b11", "_ff_"] {
            trace.trace(s).unwrap();
        }
        // Hex-digit-only strings must not become root candidates.
        assert!(!trace.candidates.get(0xdead));
        assert!(!trace.candidates.get(0x1e3));
        assert!(!trace.candidates.get(0o777));
        assert!(!trace.candidates.get(0b11));
        assert!(!trace.candidates.get(0xff));
        // A plain decimal handle key is still a root.
        let trace2 = {
            let mut t = HandleTrace::new(1000);
            t.trace("987#member").unwrap();
            t
        };
        assert!(trace2.candidates.get(987));
        // Handle 0 is never a root: it is the null reference, not an object.
        assert!(!trace2.candidates.get(0));
    }
}

// A suspended loop can rewind before its current cursor. Visit its whole
// immutable frame, and walk continuation links iteratively to avoid stack growth.
impl Serialize for super::ProcCont {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use ser::SerializeSeq;
        if super::checkpoint::active() {
            return super::checkpoint::serialize_cont(self, serializer);
        }
        let mut seq = serializer.serialize_seq(None)?;
        let mut frame = Some(self);
        while let Some(cont) = frame {
            trace_stmt_runtime_captures(&cont.stmts, &mut seq)?;
            if let Some(intra) = &cont.pending_intra {
                seq.serialize_element(intra)?;
            }
            frame = cont.next.as_deref();
        }
        seq.end()
    }
}

/// Runtime fields of a synthesized [`crate::ast::stmt::ForeachTail`]
/// continuation that can be the sole owner of class-handle references. The
/// `body` and numeric fields are static syntax and are deliberately omitted.
struct ForeachTailRuntime<'a>(&'a crate::ast::stmt::ForeachTailData);
impl Serialize for ForeachTailRuntime<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(None)?;
        seq.serialize_element(&self.0.keys)?;
        seq.serialize_element(&self.0.live_size_name)?;
        seq.end()
    }
}

/// Serialize only the run-time handle-referencing captures reachable from a
/// suspended process's remaining statement AST, skipping all static syntax
/// (whose numeric literals are not object references). Walks nested blocks
/// iteratively to avoid stack growth.
fn trace_stmt_runtime_captures<S: ser::SerializeSeq>(
    stmts: &[crate::ast::stmt::Statement],
    seq: &mut S,
) -> Result<(), S::Error> {
    use crate::ast::stmt::StatementKind as SK;
    let mut stack: Vec<&crate::ast::stmt::Statement> = stmts.iter().collect();
    while let Some(stmt) = stack.pop() {
        match &stmt.kind {
            SK::ForeachTail(ft) => seq.serialize_element(&ForeachTailRuntime(ft))?,
            SK::SeqBlock { stmts, .. } | SK::ParBlock { stmts, .. } => {
                stack.extend(stmts.iter());
            }
            SK::If {
                then_stmt, else_stmt, ..
            } => {
                stack.push(then_stmt);
                if let Some(e) = else_stmt {
                    stack.push(e);
                }
            }
            SK::Case { items, .. } => stack.extend(items.iter().map(|it| &it.stmt)),
            SK::RandCase { items } => stack.extend(items.iter().map(|(_, s)| s)),
            SK::For { body, .. }
            | SK::Foreach { body, .. }
            | SK::While { body, .. }
            | SK::DoWhile { body, .. }
            | SK::Repeat { body, .. }
            | SK::Forever { body }
            | SK::ForeverTail { body }
            | SK::RsAction { body }
            | SK::TimingControl { stmt: body, .. }
            | SK::Wait { stmt: body, .. } => stack.push(body),
            SK::Assertion(a) => {
                if let Some(s) = &a.action {
                    stack.push(s);
                }
                if let Some(s) = &a.else_action {
                    stack.push(s);
                }
            }
            SK::WaitOrder { pass, .. } => {
                if let Some(s) = pass {
                    stack.push(s);
                }
            }
            _ => {}
        }
    }
    Ok(())
}
