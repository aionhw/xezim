//! Regression guards for hot-path struct sizes.
//! These are compile-time packed by the current layout — if a future
//! change adds fields or inlines a larger variant, this test catches
//! the regression before it lands in c910-scale perf numbers.

use xezim::compiler::bytecode::Insn;
use xezim_core::ast::expr::{ExprKind, Expression, NumberLiteral};
use xezim_core::value::Value;

#[test]
fn insn_size_fits_cache_line() {
    let sz = std::mem::size_of::<Insn>();
    eprintln!("size_of Insn = {}", sz);
    // After condensing every >15-byte variant payload into a single boxed
    // `*Data` struct (on top of `RegId = u16` and `SigId = u32`), the enum
    // sits at 16 B — 4 instructions per 64-byte cache line and power-of-two
    // indexing (`shl 4` instead of `lea/add/lea`). Any variant whose inline
    // fields exceed 15 B (e.g., an unboxed `Box<str>` fat pointer or a
    // `Box<T>` paired with >7 B of inline scalars) will push `Insn` back to
    // 24 B and trip both the compile-time guard in `instructions.rs` and
    // this test.
    assert!(
        sz <= 16,
        "Insn enum grew to {} B (max-variant needs a Box?)",
        sz
    );
}

#[test]
fn value_size_bounded() {
    let sz = std::mem::size_of::<Value>();
    eprintln!("size_of Value = {}", sz);
    assert!(
        sz <= 24,
        "Value grew to {} B (Phase 5 item 1 shrank it 32 B -> 24 B)",
        sz
    );
}

#[test]
fn expression_size_fits_boxed_variants() {
    // Phase 5 item 1 (issue #2030): boxing the 14 fat ExprKind variants
    // (Number, Ident, MemberAccess, SystemCall, RangeSelect, Call, ...) cut
    // the AST node from 72-80 B to 48 B. 48 B is the accepted interim
    // target (issue asked for <=40, deferred because Binary/Conditional stay
    // inline as hot nodes).
    let expr = std::mem::size_of::<Expression>();
    let kind = std::mem::size_of::<ExprKind>();
    let num = std::mem::size_of::<NumberLiteral>();
    eprintln!("size_of Expression = {} B", expr);
    eprintln!("size_of ExprKind   = {} B", kind);
    eprintln!("size_of NumberLit  = {} B", num);
    assert!(
        expr <= 48,
        "Expression grew to {} B (re-box a fat variant to keep the AST node <=48 B)",
        expr
    );
    assert!(
        kind <= 32,
        "ExprKind grew to {} B",
        kind
    );
    assert!(
        num <= 48,
        "NumberLiteral grew to {} B",
        num
    );
}
