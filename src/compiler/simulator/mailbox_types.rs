//! IEEE 1800-2023 §15.4.6, §15.4.8: a typeless mailbox keeps the type of
//! each message `put` placed in it, and `try_get` / `try_peek` return a
//! negative integer, leaving the message in the box, when the message
//! variable's type is not equivalent to it.
//!
//! The type is kept as a coarse class: integral, real, string or class
//! handle. A message or variable whose class cannot be told statically is
//! `Unknown` and matches anything, so only a plain mismatch between two
//! known classes is refused (an `int` message into a `string`, a `string`
//! into an `int`, a handle into either). Integral types of different widths
//! or signedness are not told apart.

use super::*;
use crate::ast::expr::NumberLiteral;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum MbxMsgKind {
    Unknown,
    Integral,
    Real,
    String,
    Handle,
}

impl Simulator {
    /// The type class of a message `put` argument or a message variable.
    pub(super) fn mbx_msg_kind(&mut self, e: &Expression) -> MbxMsgKind {
        match &e.kind {
            ExprKind::Paren(inner) => return self.mbx_msg_kind(inner),
            // A string literal is put as a string message.
            ExprKind::StringLiteral(_) => return MbxMsgKind::String,
            ExprKind::Number(NumberLiteral::Real(_) | NumberLiteral::Time(_)) => {
                return MbxMsgKind::Real;
            }
            ExprKind::Number(NumberLiteral::Integer { .. }) => return MbxMsgKind::Integral,
            ExprKind::Ident(_) => {}
            _ => return MbxMsgKind::Unknown,
        }
        if self.expr_is_class_handle(e) {
            MbxMsgKind::Handle
        } else if self.expr_is_string_valued(e) {
            MbxMsgKind::String
        } else if self.expr_is_real_static(e) {
            MbxMsgKind::Real
        } else if self.mbx_ident_is_integral(e) {
            MbxMsgKind::Integral
        } else {
            MbxMsgKind::Unknown
        }
    }

    /// A plain variable whose declared type is a built-in integral type
    /// (`int`, `logic [7:0]`, ...). Typedefs, enums and structs are left out.
    fn mbx_ident_is_integral(&self, e: &Expression) -> bool {
        let ExprKind::Ident(h) = &e.kind else {
            return false;
        };
        if h.path.iter().any(|s| !s.selects.is_empty()) {
            return false;
        }
        let name = self.resolve_hier_name(h);
        let dt = self
            .hint_scoped(&name)
            .as_deref()
            .and_then(|s| self.module.var_decl_types.get(s))
            .or_else(|| self.module.var_decl_types.get(name.as_ref()));
        matches!(
            dt,
            Some(DataType::IntegerAtom { .. } | DataType::IntegerVector { .. })
        )
    }

    /// Record the type class of the message just queued at the back of
    /// `handle`'s box.
    pub(super) fn mbx_note_put(&mut self, handle: usize, kind: MbxMsgKind) {
        let len = self.mailboxes.get(&handle).map_or(0, VecDeque::len);
        let kinds = self.mbx_msg_kinds.entry(handle).or_default();
        kinds.push_back(kind);
        Self::mbx_kinds_resync(kinds, len);
    }

    /// Drop the type class of the message just taken from the front.
    pub(super) fn mbx_note_pop(&mut self, handle: usize) {
        let len = self.mailboxes.get(&handle).map_or(0, VecDeque::len);
        if let Some(kinds) = self.mbx_msg_kinds.get_mut(&handle) {
            kinds.pop_front();
            Self::mbx_kinds_resync(kinds, len);
        }
    }

    /// A box whose queue changed on a path that does not record types no
    /// longer knows which class goes with which message: forget them all.
    fn mbx_kinds_resync(kinds: &mut VecDeque<MbxMsgKind>, len: usize) {
        if kinds.len() != len {
            kinds.clear();
            kinds.resize(len, MbxMsgKind::Unknown);
        }
    }

    /// §15.4.6, §15.4.8: whether the front message of `handle`'s box is of
    /// a type `dest` cannot take.
    pub(super) fn mbx_front_mismatch(&mut self, handle: usize, dest: &Expression) -> bool {
        let len = self.mailboxes.get(&handle).map_or(0, VecDeque::len);
        let front = match self.mbx_msg_kinds.get(&handle) {
            Some(k) if k.len() == len => k.front().copied().unwrap_or(MbxMsgKind::Unknown),
            _ => MbxMsgKind::Unknown,
        };
        if front == MbxMsgKind::Unknown {
            return false;
        }
        let want = self.mbx_msg_kind(dest);
        want != MbxMsgKind::Unknown && want != front
    }

    /// The negative value `try_get` / `try_peek` return for a type mismatch.
    pub(super) fn mbx_type_mismatch_result() -> Value {
        let mut v = Value::from_u64(u32::MAX as u64, 32);
        v.is_signed = true;
        v
    }
}
