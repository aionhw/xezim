//! IEEE 1800-2023 §15.4.6, §15.4.8: preserve the type of a mailbox
//! message until it is delivered. A type mismatch leaves the front intact.

use super::*;
use crate::ast::{
    Span,
    expr::NumberLiteral,
    types::{RealType, SimpleType},
};
use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum MbxMsgKind {
    Unknown,
    Integral {
        width: u32,
        signed: bool,
        four_state: bool,
    },
    Real {
        short: bool,
    },
    String,
    Class(Option<String>),
    Chandle,
    Event,
    Enum(Span, Vec<String>),
    UnpackedRecord(Span, Vec<String>),
    VirtualInterface(String, Option<String>),
}

impl Simulator {
    /// Resolve the declared type first: an enum or class handle is not
    /// an integer just because its runtime representation is integral.
    pub(super) fn mbx_msg_kind(&mut self, e: &Expression) -> MbxMsgKind {
        let e = Self::unparen(e);
        match &e.kind {
            ExprKind::StringLiteral(_) => return MbxMsgKind::String,
            ExprKind::Number(bx_number) if matches!(&**bx_number, NumberLiteral::Real(_) | NumberLiteral::Time(_)) => {
                return MbxMsgKind::Real { short: false };
            }
            ExprKind::Null => return MbxMsgKind::Class(None),
            _ => {}
        }
        // Use the declaration walkers, which avoid evaluating operand
        // selectors while determining their type. Packed bit/part selects
        // fall through to the expression geometry.
        let declared = match &e.kind {
            ExprKind::TypedPattern { ty, .. } => Some((**ty).clone()),
            ExprKind::SystemCall(bx_system_call) if bx_system_call.name == "$__xz_type_cast" => {
                match bx_system_call.args.first().map(|arg| &arg.kind) {
                    Some(ExprKind::TypeLiteral(dt)) => Some((**dt).clone()),
                    _ => None,
                }
            }
            _ => self.typename_scalar_decl(e).or_else(|| {
                self.receiver_decl_type(e, 0)
                    .filter(|(_, rank)| rank.is_element())
                    .map(|(dt, _)| dt)
            }),
        };
        if let Some(dt) = declared
            && let Some(kind) = self.mbx_decl_kind(&dt)
        {
            return kind;
        }
        if self.expr_is_class_handle(e) {
            return MbxMsgKind::Class(self.cast_dest_declared_type(e));
        }
        if self.expr_is_string_valued(e) {
            return MbxMsgKind::String;
        }
        if self.expr_is_real_static(e) {
            return MbxMsgKind::Real { short: false };
        }
        self.typename_integral_expr(e)
            .and_then(|ty| ty.integral_geometry())
            .map(|(width, signed, four_state)| MbxMsgKind::Integral {
                width,
                signed,
                four_state,
            })
            .unwrap_or(MbxMsgKind::Unknown)
    }

    fn mbx_decl_kind(&self, declared: &DataType) -> Option<MbxMsgKind> {
        let dt = self.resolve_dt_ref(declared);
        Some(match dt {
            DataType::Real { kind, .. } => MbxMsgKind::Real {
                short: *kind == RealType::ShortReal,
            },
            DataType::Simple { kind, .. } => match kind {
                SimpleType::String => MbxMsgKind::String,
                SimpleType::Chandle => MbxMsgKind::Chandle,
                SimpleType::Event => MbxMsgKind::Event,
            },
            DataType::Enum(ty)
                if ty.dimensions.is_empty()
                    && !matches!(
                        declared,
                        DataType::TypeReference { dimensions, .. } if !dimensions.is_empty()
                    ) =>
            {
                MbxMsgKind::Enum(
                    ty.span,
                    ty.members
                        .iter()
                        .map(|member| member.name.name.clone())
                        .collect(),
                )
            }
            DataType::Struct(ty) if !ty.packed => MbxMsgKind::UnpackedRecord(
                ty.span,
                ty.members
                    .iter()
                    .flat_map(|member| &member.declarators)
                    .map(|decl| decl.name.name.clone())
                    .collect(),
            ),
            DataType::TypeReference { name, .. } => {
                let name = name.qualified();
                MbxMsgKind::Class(Some(
                    self.class_through_typedefs(&name)
                        .or_else(|| self.resolve_type_param_binding(&name))
                        .or_else(|| Self::container_base(&name).map(str::to_owned))?,
                ))
            }
            DataType::Interface { name, modport, .. } => MbxMsgKind::VirtualInterface(
                name.name.clone(),
                modport.as_ref().map(|identifier| identifier.name.clone()),
            ),
            DataType::IntegerAtom { .. }
            | DataType::IntegerVector { .. }
            | DataType::Implicit { .. }
            | DataType::Enum(_)
            | DataType::Struct(_) => {
                let width = super::elaborate::resolve_type_width(
                    declared,
                    Some(&self.module.parameters),
                    Some(&self.module.typedefs),
                );
                let types = &self.module.typedef_types;
                if width == 0 {
                    return None;
                }
                MbxMsgKind::Integral {
                    width,
                    signed: super::elaborate::is_type_signed_resolved(declared, types),
                    four_state: !super::elaborate::is_type_two_state_resolved(declared, types),
                }
            }
            DataType::Void(_) => return None,
        })
    }

    pub(super) fn mbx_enqueue(&mut self, handle: usize, value: Value, kind: MbxMsgKind) {
        let queue = self.mailboxes.get_mut(&handle).expect("mailbox exists");
        let kinds = self.mbx_msg_kinds.entry(handle).or_default();
        // Keep storage created by internal callers without type metadata
        // readable, while preserving the type of the newly queued value.
        kinds.resize(queue.len(), MbxMsgKind::Unknown);
        kinds.push_back(kind);
        queue.push_back(value);
    }

    pub(super) fn mbx_dequeue(&mut self, handle: usize) -> Option<Value> {
        let value = self.mailboxes.get_mut(&handle)?.pop_front()?;
        if let Some(kinds) = self.mbx_msg_kinds.get_mut(&handle) {
            kinds.pop_front();
            if kinds.is_empty() {
                self.mbx_msg_kinds.remove(&handle);
            }
        }
        Some(value)
    }

    /// §15.4.6, §15.4.8: whether the front message of `handle`'s box is of
    /// a type `dest` cannot take.
    pub(super) fn mbx_front_mismatch(&mut self, handle: usize, dest: &Expression) -> bool {
        let Some(queue) = self.mailboxes.get(&handle) else {
            return false;
        };
        let Some(front) = self
            .mbx_msg_kinds
            .get(&handle)
            .filter(|kinds| kinds.len() == queue.len())
            .and_then(VecDeque::front)
            .filter(|kind| **kind != MbxMsgKind::Unknown)
            .cloned()
        else {
            return false;
        };
        let value = matches!(front, MbxMsgKind::Class(_))
            .then(|| queue.front().cloned())
            .flatten();
        let want = self.mbx_msg_kind(dest);
        // A parameterized mailbox's put argument is assignment-converted
        // to T. Its source expression need not already have T's exact type.
        if self.typed_mailboxes.contains(&handle) {
            return match (&front, &want) {
                (_, MbxMsgKind::Unknown)
                | (MbxMsgKind::Integral { .. }, MbxMsgKind::Integral { .. })
                | (MbxMsgKind::Real { .. }, MbxMsgKind::Real { .. })
                | (MbxMsgKind::Class(_), MbxMsgKind::Class(_)) => false,
                _ => std::mem::discriminant(&front) != std::mem::discriminant(&want),
            };
        }
        match (&front, &want) {
            (_, MbxMsgKind::Unknown) => false,
            (MbxMsgKind::Class(source), MbxMsgKind::Class(target)) => {
                let Some(value) = value else { return false };
                // Mailboxes can hold a live subclass through a base-typed
                // message. Use the same runtime compatibility and
                // specialization checks as other class-handle transfers.
                if value.to_u64() == Some(0) {
                    if let (Some(source), Some(target)) = (source, target) {
                        return !self.class_is_a(source, target)
                            && !self.class_is_a(target, source);
                    }
                    return false;
                }
                !self.cast_type_ok_ex(dest, None, &value, target.as_deref(), None)
            }
            _ => want != front,
        }
    }

    /// The negative value `try_get` / `try_peek` return for a type mismatch.
    pub(super) fn mbx_type_mismatch_result() -> Value {
        let mut v = Value::from_u64(u32::MAX as u64, 32);
        v.is_signed = true;
        v
    }
}
