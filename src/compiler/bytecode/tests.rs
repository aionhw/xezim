//! Regression tests for bytecode compilation and lowering.
use super::*;

/// IEEE 1800-2023 §13.4.2: a bare callee with an instance-qualified twin
/// cannot borrow the top declaration's external names during inlining.
#[test]
fn function_scope_index_matches_suffix_guard_and_resets_with_table() {
    let (_, module) = xezim_core::parse_and_elaborate_multi(
        &["module top; function int calc(); calc = 1; endfunction endmodule".into()],
        Some("top"),
        &[],
        &[],
        &[],
    )
    .expect("elaborate function template");
    let fd = module.functions.get("calc").expect("calc declaration");
    let functions: HashMap<_, _> = [
        "calc",
        "u.calc",
        "u.nested.calc",
        "u.pkg::calc",
        "u.calc_suffix",
        "u.calc2",
    ]
    .into_iter()
    .map(|name| (name.to_string(), fd.clone()))
    .collect();
    let empty = HashMap::default();
    let index = FunctionScopeIndex::new(&functions);
    let empty_index = FunctionScopeIndex::new(&empty);
    assert_eq!(index.qualified_leaf_count(), 4);
    let signals = NameMap::default();
    let arrays = HashMap::default();
    let widths = HashMap::default();
    let mut compiler = BytecodeCompiler::new(&signals, &[], &[], &arrays, &widths);
    assert!(!compiler.callee_ext_reads_ok("calc"));
    assert!(compiler.callee_ext_reads_ok("u.calc"));
    compiler.set_functions(&functions);
    let names = ["", "calc", "calc2", "calc_suffix", "pkg::calc", "other", "u.calc"];
    let expected: Vec<_> = names
        .iter()
        .map(|name| compiler.callee_ext_reads_ok(name))
        .collect();
    assert_eq!(expected, [true, false, false, false, false, true, true]);
    compiler.set_function_scope_index(&index);
    for (name, expected) in names.into_iter().zip(expected) {
        assert_eq!(compiler.callee_ext_reads_ok(name), expected, "{name}");
    }
    compiler.set_functions(&empty);
    assert!(compiler.function_scope_index.is_none());
    assert!(compiler.callee_ext_reads_ok("calc"));
    compiler.set_function_scope_index(&index);
    assert!(!compiler.callee_ext_reads_ok("calc"));
    compiler.set_function_scope_index(&empty_index);
    assert!(compiler.callee_ext_reads_ok("calc"));
}

#[test]
fn function_scope_index_preserves_method_fact_cache() {
    let (_, module) = xezim_core::parse_and_elaborate_multi(
        &["module top; function int calc(); calc = 1; endfunction endmodule".into()],
        Some("top"),
        &[],
        &[],
        &[],
    )
    .expect("elaborate function template");
    let fd = module.functions.get("calc").expect("calc declaration");
    let functions: HashMap<_, _> = [("calc".into(), fd.clone()), ("u.calc".into(), fd.clone())]
        .into_iter()
        .collect();
    let index = FunctionScopeIndex::new(&functions);
    let signals = NameMap::default();
    let arrays = HashMap::default();
    let widths = HashMap::default();
    let mut compiler = BytecodeCompiler::new(&signals, &[], &[], &arrays, &widths);
    let admission = std::rc::Rc::new(MethodAdmission::default());
    compiler.method_admission = Some(admission.clone());
    compiler.set_function_scope_index(&index);
    assert!(!compiler.callee_ext_reads_ok("calc"));
    assert!(compiler.callee_ext_reads_ok("other"));
    assert!(compiler.callee_ext_reads_ok("u.calc"));
    let facts = admission.fn_facts.ext_reads_ok.borrow();
    assert_eq!(facts.get("calc"), Some(&false));
    assert_eq!(facts.get("other"), Some(&true));
    assert!(!facts.contains_key("u.calc"));
}

#[test]
fn concrete_typedef_kinds_keep_scopes_and_runtime_type_parameters() {
    use crate::ast::types::{DataType as D, IntegerAtomType as A, TypeName};
    let span = crate::ast::Span::dummy();
    let alias = |name: &str| D::TypeReference {
        name: Box::new(TypeName {
            scopes: vec![],
            name: crate::ast::Identifier {
                name: name.into(),
                span,
            },
            span,
            bound: Default::default(),
        }),
        dimensions: vec![],
        type_args: vec![],
        span,
    };
    let atom = |kind| D::IntegerAtom {
        kind,
        signing: None,
        span,
    };
    let signals = NameMap::default();
    let arrays = HashMap::default();
    let widths = HashMap::default();
    let types: HashMap<_, _> = [
        ("word".into(), atom(A::Int)),
        ("inst.word".into(), atom(A::Byte)),
        ("inst.chain".into(), alias("word")),
        ("T".into(), atom(A::Int)),
    ]
    .into_iter()
    .collect();
    let mut compiler = BytecodeCompiler::new(&signals, &[], &[], &arrays, &widths);
    compiler.set_typedef_types(&types);
    assert_eq!(
        compiler.local_kind_of(&alias("chain"), Some("inst.f")),
        Some(LocalKind::Int {
            width: 8,
            signed: true,
            two_state: true
        })
    );
    assert!(
        !compiler
            .type_default_value_in(&alias("chain"), 8, Some("inst.f"))
            .has_xz()
    );
    assert!(
        compiler
            .type_default_value_in(&alias("chain"), 8, Some("inst.f"))
            .is_signed
    );
    compiler.method_class = Some("C".into());
    compiler.set_local_typedef_types(
        [
            ("C::word".into(), atom(A::LongInt)),
            ("word".into(), atom(A::LongInt)),
        ]
        .into_iter()
        .collect(),
    );
    assert_eq!(compiler.decl_width(&alias("word")), 64);
    assert_eq!(compiler.decl_width_in(&alias("word"), Some("f")), 32);
    assert_eq!(compiler.decl_width_in(&alias("word"), Some("inst.f")), 8);
    compiler.set_unresolved_type_names(["T".into()].into_iter().collect());
    assert_eq!(compiler.local_kind_of(&alias("T"), None), None);
    assert_eq!(
        compiler.local_kind_of(&alias("T"), Some("inst.f")),
        Some(LocalKind::Int {
            width: 32,
            signed: true,
            two_state: true
        })
    );
    assert_eq!(compiler.local_kind_of(&alias("unknown_class"), None), None);
    compiler.local_typedef_types.insert(
        "C::dynamic".into(),
        D::IntegerVector {
            kind: crate::ast::types::IntegerVectorType::Logic,
            signing: None,
            dimensions: vec![crate::ast::types::PackedDimension::Range {
                left: Box::new(ident_expr("W")),
                right: Box::new(Expression::new(
                    ExprKind::Number(Box::new(NumberLiteral::UnbasedUnsized('0'))),
                    span,
                )),
                span,
            }],
            span,
        },
    );
    assert!(compiler.class_alias_dynamic_width(&alias("dynamic")));
    assert!(!compiler.class_alias_dynamic_width(&alias("word")));
}

#[test]
fn unsupported_selected_frame_target_never_resolves_module_homonym() {
    let mut signals = NameMap::default();
    signals.insert(Arc::from("k"), 0);
    let arrays = HashMap::default();
    let widths = HashMap::default();
    let mut compiler = BytecodeCompiler::new(&signals, &[false], &[8], &arrays, &widths);
    let reg = compiler.alloc_reg();
    let value = compiler.alloc_reg();
    compiler.local_var_regs.insert("k".into(), (reg, 8));
    let lhs = indexed_expr("k", '0');
    // No LocalKind: an unsupported declaration must decline, not store
    // to module k. The same holds for a deferred write to this local.
    assert!(!compiler.compile_blocking_target(&lhs, value, 1));
    assert!(!compiler.compile_nba_target(&lhs, value, 1));
    assert!(compiler.insns.is_empty());
    compiler.local_kinds.insert(
        reg,
        LocalKind::Int {
            width: 8,
            signed: false,
            two_state: false,
        },
    );
    assert!(compiler.compile_blocking_target(&lhs, value, 1));
    assert!(!compiler.insns.iter().any(|i| matches!(
        i,
        Insn::BlockingAssign(..)
            | Insn::BlockingAssignBitDyn(..)
            | Insn::BlockingAssignRange(..)
            | Insn::BlockingAssignRangeDyn(..)
    )));
}

#[test]
fn constant_branch_fusion_preserves_kinds_and_constants() {
    for kind in [BinOpConstKind::Eq, BinOpConstKind::CaseEq] {
        for k in [
            Value::from_u64(3, 8),
            Value::all_x(8),
            Value::all_z(8),
            Value::from_u128(1 << 80, 96),
        ] {
            let mut insns = vec![
                Insn::BinOpConst(BinOpConstData::boxed(2, 0, Box::new(k.clone()), kind)),
                Insn::Nop,
                Insn::BranchIfFalse(2, 4),
                Insn::Move(5, 0),
            ];
            BytecodeCompiler::fuse_cmp_branch_move_resize(&mut insns);
            let Insn::CmpBranchConst(d) = &insns[0] else {
                panic!("constant equality was not fused: {:?}", insns[0]);
            };
            assert_eq!(d.kind, kind);
            assert_eq!((d.src, d.tmp, d.target), (0, 2, 4));
            assert_eq!(*d.val, k);
            assert!(matches!(insns[2], Insn::Nop));
        }
    }
}

#[test]
fn constant_branch_fusion_preserves_live_results_and_branch_entries() {
    let compare =
        || Insn::BinOpConst(BinOpConstData::boxed(2, 0, Box::new(Value::from_u64(3, 8)), BinOpConstKind::Eq));
    let streams = [
        // The true path replaces the result; the false path still reads it.
        vec![
            compare(),
            Insn::BranchIfFalse(2, 4),
            Insn::LoadConst(2, Box::new(Value::zero(8))),
            Insn::Jump(5),
            Insn::Move(5, 2),
        ],
        // A backward edge reaches a read before the comparison redefines it.
        vec![Insn::Move(5, 2), compare(), Insn::BranchIfFalse(2, 0)],
        // Another branch enters the pair at its second instruction.
        vec![Insn::Jump(2), compare(), Insn::BranchIfFalse(2, 3)],
        // Opaque escapes may observe a register-backed local.
        vec![
            compare(),
            Insn::BranchIfFalse(2, 3),
            carrying_fallback(Some(2)),
        ],
    ];
    for mut insns in streams {
        BytecodeCompiler::fuse_cmp_branch_move_resize(&mut insns);
        assert!(!insns.iter().any(|i| matches!(i, Insn::CmpBranchConst(..))));
    }
}

#[test]
fn constant_branch_targets_and_read_operands_survive_rewrites() {
    let mut branch = Insn::CmpBranchConst(CmpBranchConstData::boxed(
        BinOpConstKind::CaseEq,
        1,
        Box::new(Value::from_u64(3, 8)),
        2,
        4,
    ));
    assert!(branch.offset_regs_and_targets(5, 7));
    assert!(matches!(&branch, Insn::CmpBranchConst(d) if (d.src, d.tmp, d.target) == (6, 7, 11)));
    assert!(BytecodeCompiler::insn_reads_reg(&branch, 6));
    assert!(!BytecodeCompiler::insn_reads_reg(&branch, 7));
    assert_eq!(BytecodeCompiler::dest_reg(&branch), None);
    assert!(BytecodeCompiler::replace_read_reg(&mut branch, 6, 9));
    assert!(matches!(&branch, Insn::CmpBranchConst(d) if (d.src, d.tmp, d.target) == (9, 7, 11)));

    let mut insns = vec![
        Insn::CmpBranchConst(CmpBranchConstData::boxed(
            BinOpConstKind::Eq,
            0,
            Box::new(Value::zero(8)),
            1,
            4,
        )),
        Insn::Nop,
        Insn::Move(3, 0),
        Insn::Nop,
    ];
    assert!(BytecodeCompiler::branch_target_map(&insns)[4]);
    BytecodeCompiler::compact_nops(&mut insns);
    assert!(matches!(&insns[0], Insn::CmpBranchConst(d) if d.target == 2));
    let mut live = RegLiveness::new(insns.len());
    assert!(live.read_before_write(&insns, &[0], 0));
    let back = [Insn::CmpBranchConst(CmpBranchConstData::boxed(
        BinOpConstKind::Eq,
        0,
        Box::new(Value::zero(8)),
        1,
        0,
    ))];
    assert!(BytecodeCompiler::has_backward_branch(&back));
}

#[test]
fn constant_branch_lowering_preserves_acceleration_and_case_equality_guard() {
    for kind in [BinOpConstKind::Eq, BinOpConstKind::CaseEq] {
        let cb = CompiledBlock {
            instructions: vec![
                Insn::LoadSignal(0, 0),
                Insn::CmpBranchConst(CmpBranchConstData::boxed(
                    kind,
                    0,
                    Box::new(Value::from_u64(3, 8)),
                    1,
                    3,
                )),
                Insn::NbaAssign(1, 0, 8),
            ],
            num_regs: 2,
            has_fallback: false,
            nba_dup_targets: false,
            foreach_slots: 0,
            static_locals: Box::new([]),
        };
        let ts = lower_two_state(
            &cb,
            &[8, 8],
            &[false, false],
            &[false, false],
            &HashMap::default(),
        )
        .expect("constant comparison remains two-state lowerable");
        assert!(ts.has_ctrl);
        assert!(matches!(
            ts.insns[1],
            TsInsn::EqCBrFalse {
                d: 1,
                s: 0,
                k: 3,
                t: 3
            }
        ));
        assert_eq!(ts.insns.len(), 3);
        assert_eq!(ts.tsx, kind == BinOpConstKind::Eq);
        // The existing signed widening, X/Z, fill, and wide-constant
        // admission rules must also govern the fused form. For CaseEq against
        // a narrow X/Z constant (`x === 8'bx`), a clean 2-state value never
        // matches, so it lowers to Const(0)+Jmp with `tsx == false` (X inputs
        // still bail to the 4-state VM).
        for k in [
            Value::all_x(8),
            Value::all_z(8),
            Value::from_u128(1 << 80, 96),
        ] {
            let mut cb = cb.clone();
            let narrow_xz_case_eq =
                kind == BinOpConstKind::CaseEq && k.has_xz() && k.width <= 64;
            cb.instructions[1] =
                Insn::CmpBranchConst(CmpBranchConstData::boxed(kind, 0, Box::new(k), 1, 3));
            let res = lower_two_state(
                &cb,
                &[8, 8],
                &[false, false],
                &[false, false],
                &HashMap::default(),
            );
            if narrow_xz_case_eq {
                let ts = res.expect("narrow X/Z CaseEq lowers with 2-state guard");
                assert!(ts.has_ctrl);
                assert!(!ts.tsx);
                assert!(matches!(ts.insns[1], TsInsn::Const { d: 1, v: 0 }));
                assert!(matches!(ts.insns[2], TsInsn::Jmp { t: 4 }));
            } else {
                assert!(res.is_none());
            }
        }
        let mut cb = cb.clone();
        let mut k = Value::from_u64(3, 16);
        k.is_signed = true;
        cb.instructions[1] = Insn::CmpBranchConst(CmpBranchConstData::boxed(kind, 0, Box::new(k), 1, 3));
        assert!(
            lower_two_state(
                &cb,
                &[8, 8],
                &[true, false],
                &[false, false],
                &HashMap::default()
            )
            .is_none()
        );
    }
}

#[test]
fn constant_two_state_branch_fusion_preserves_registers_and_entries() {
    for dest in [0, 1] {
        let mut stream = vec![
            TsInsn::EqC {
                d: dest,
                s: 0,
                k: u64::MAX,
            },
            TsInsn::BrFalse { s: dest, t: 3 },
            TsInsn::Const { d: 2, v: 19 },
        ];
        fuse_ts_pairs(&mut stream);
        assert!(matches!(stream[0], TsInsn::EqCBrFalse {
            d, s: 0, k: u64::MAX, t: 2
        } if d == dest));
        assert_eq!(stream.len(), 2);
        assert!(tsx_insn_ok(&stream[0]));
    }
    for condition in [0, 1] {
        let mut stream = vec![
            TsInsn::Jmp { t: 2 },
            TsInsn::EqC { d: 1, s: 0, k: 3 },
            TsInsn::BrFalse { s: condition, t: 3 },
        ];
        fuse_ts_pairs(&mut stream);
        assert_eq!(stream.len(), 3, "never erase an incoming branch entry");
    }
    let mut mismatched = vec![
        TsInsn::EqC { d: 1, s: 0, k: 3 },
        TsInsn::BrFalse { s: 0, t: 2 },
    ];
    fuse_ts_pairs(&mut mismatched);
    assert_eq!(mismatched.len(), 2, "branch must consume the comparison");
}

#[test]
fn constant_two_state_branch_fusion_relocates_tables_backedges_and_exit() {
    let mut stream = vec![
        TsInsn::CaseJmp {
            s: 0,
            cj: Box::new(CaseJumpData {
                table: vec![1, 3, 5],
                default: 6,
            }),
        },
        TsInsn::EqC { d: 1, s: 0, k: 3 },
        TsInsn::BrFalse { s: 1, t: 6 },
        TsInsn::Const { d: 2, v: 19 },
        TsInsn::Jmp { t: 1 },
        TsInsn::Const { d: 2, v: 23 },
    ];
    fuse_ts_pairs(&mut stream);
    assert_eq!(stream.len(), 5);
    let TsInsn::CaseJmp { cj, .. } = &stream[0] else {
        panic!("case dispatch")
    };
    assert_eq!(cj.table, [1, 2, 4]);
    assert_eq!(cj.default, 5);
    assert!(matches!(stream[1], TsInsn::EqCBrFalse { t: 5, .. }));
    assert!(matches!(stream[3], TsInsn::Jmp { t: 1 }));
}

/// §12.5: relocating a case preserves holes, duplicate targets and block exits.
#[test]
fn case_jump_relocation_adjusts_selector_and_all_targets() {
    let original = Insn::CaseJump(
        2,
        Box::new(CaseJumpData {
            table: vec![1, 5, 1],
            default: 5,
        }),
    );
    let mut relocated = original.clone();
    assert!(relocated.offset_regs_and_targets(7, 11));
    let Insn::CaseJump(selector, jump) = relocated else {
        panic!("case jump")
    };
    assert_eq!(selector, 9);
    assert_eq!(jump.table, vec![12, 16, 12]);
    assert_eq!(jump.default, 16);
    let Insn::CaseJump(selector, jump) = original else {
        panic!("original case jump")
    };
    assert_eq!(selector, 2);
    assert_eq!(jump.table, vec![1, 5, 1]);
    assert_eq!(jump.default, 5);
}

/// §12.5: each case arm's temporary definition has its own lifetime.
#[test]
fn comparison_fusion_accepts_recycled_temporaries() {
    let mut insns = vec![
        Insn::CaseEq(3, 0, 1),
        Insn::BranchIfFalse(3, 4),
        Insn::Move(5, 0),
        Insn::Jump(7),
        Insn::CaseEq(3, 0, 2),
        Insn::BranchIfFalse(3, 7),
        Insn::Move(5, 1),
    ];
    BytecodeCompiler::fuse_cmp_branch_move_resize(&mut insns);
    assert!(matches!(
        insns[0],
        Insn::CmpBranch(ref cb)
            if cb.kind == CmpKind::CaseEq
                && cb.l == 0 && cb.r == 1 && cb.r#tmp == 3 && cb.target == 4
    ));
    assert!(matches!(
        insns[4],
        Insn::CmpBranch(ref cb)
            if cb.kind == CmpKind::CaseEq
                && cb.l == 0 && cb.r == 2 && cb.r#tmp == 3 && cb.target == 7
    ));
    assert!(matches!(insns[1], Insn::Nop));
    assert!(matches!(insns[5], Insn::Nop));
}

/// §12.4: an untaken arm can bypass a definition and keep the old value live.
#[test]
fn comparison_fusion_keeps_a_value_read_on_the_other_branch() {
    let mut insns = vec![
        Insn::CaseEq(3, 0, 1),
        Insn::BranchIfFalse(3, 4),
        Insn::LoadConst(3, Box::new(Value::from_u64(0, 1))),
        Insn::Jump(5),
        Insn::Move(5, 3),
    ];
    BytecodeCompiler::fuse_cmp_branch_move_resize(&mut insns);
    assert!(matches!(insns[0], Insn::CaseEq(3, 0, 1)));
    assert!(matches!(insns[1], Insn::BranchIfFalse(3, 4)));
}

/// §12.5: loads in later case arms replace the earlier constant definition.
#[test]
fn constant_fusion_accepts_recycled_temporaries() {
    let mut insns = vec![
        Insn::LoadConst(2, Box::new(Value::from_u64(1, 8))),
        Insn::CaseEq(3, 0, 2),
        Insn::BranchIfFalse(3, 4),
        Insn::Jump(7),
        Insn::LoadConst(2, Box::new(Value::from_u64(2, 8))),
        Insn::CaseEq(3, 0, 2),
        Insn::Move(5, 3),
    ];
    BytecodeCompiler::fuse_binop_const(&mut insns);
    assert!(matches!(insns[0], Insn::Nop));
    assert!(matches!(insns[4], Insn::Nop));
    assert!(matches!(
        insns[1],
        Insn::BinOpConst(ref b)
            if b.dest == 3 && b.src == 0 && b.kind == BinOpConstKind::CaseEq
    ));
    assert!(matches!(
        insns[5],
        Insn::BinOpConst(ref b)
            if b.dest == 3 && b.src == 0 && b.kind == BinOpConstKind::CaseEq
    ));
}

/// §12.4: a branch can bypass the next textual constant definition.
#[test]
fn constant_fusion_keeps_a_value_read_on_the_other_branch() {
    let mut insns = vec![
        Insn::LoadConst(2, Box::new(Value::from_u64(1, 8))),
        Insn::CaseEq(3, 0, 2),
        Insn::BranchIfFalse(3, 5),
        Insn::LoadConst(2, Box::new(Value::from_u64(2, 8))),
        Insn::Jump(6),
        Insn::Move(5, 2),
    ];
    BytecodeCompiler::fuse_binop_const(&mut insns);
    assert!(matches!(insns[0], Insn::LoadConst(2, _)));
    assert!(matches!(insns[1], Insn::CaseEq(3, 0, 2)));
}

/// §12.7: liveness follows loop back-edges and reads before in-place writes.
#[test]
fn definition_liveness_handles_loops_in_place_reads_and_fallbacks() {
    let streams = [
        vec![Insn::Move(5, 2), Insn::Jump(0)],
        vec![Insn::Add(2, 2, 1)],
        vec![carrying_fallback(Some(2))],
    ];
    for insns in streams {
        let mut live = RegLiveness::new(insns.len());
        assert!(live.read_before_write(&insns, &[insns.len() - 1], 2));
    }
    let insns = vec![Insn::Jump(0)];
    let mut live = RegLiveness::new(insns.len());
    assert!(!live.read_before_write(&insns, &[0], 2));
    // Epoch reuse must not carry an earlier query's visited nodes forward.
    assert!(!live.read_before_write(&insns, &[0], 3));
    live.epoch = u32::MAX;
    assert!(!live.read_before_write(&insns, &[0], 2));
}

/// §12.5: every dispatch successor must kill the definition before reading it.
#[test]
fn definition_liveness_checks_all_dispatch_successors() {
    let mut insns = vec![
        Insn::CaseJump(
            0,
            Box::new(CaseJumpData {
                table: vec![1, 3],
                default: 5,
            }),
        ),
        Insn::LoadConst(2, Box::new(Value::from_u64(0, 8))),
        Insn::Jump(6),
        Insn::Move(5, 2),
        Insn::Jump(6),
        Insn::LoadConst(2, Box::new(Value::from_u64(0, 8))),
    ];
    let mut live = RegLiveness::new(insns.len());
    assert!(live.read_before_write(&insns, &[0], 2));
    insns[3] = Insn::LoadConst(2, Box::new(Value::from_u64(0, 8)));
    assert!(!live.read_before_write(&insns, &[0], 2));
    // Long paths retain the original instruction conservatively rather
    // than making compilation quadratic or overlooking a distant use.
    let mut insns = vec![Insn::Nop; 1025];
    insns.push(Insn::Move(5, 2));
    let mut live = RegLiveness::new(insns.len());
    assert!(live.read_before_write(&insns, &[0], 2));
}

#[test]
fn constant_fusion_preserves_the_consumers_replacement_definition() {
    let mut insns = vec![
        Insn::LoadConst(2, Box::new(Value::from_u64(3, 8))),
        Insn::Add(2, 0, 2),
        Insn::Move(5, 2),
    ];
    BytecodeCompiler::fuse_binop_const(&mut insns);
    assert!(matches!(insns[0], Insn::Nop));
    assert!(matches!(
        insns[1],
        Insn::BinOpConst(ref b)
            if b.dest == 2 && b.src == 0 && b.kind == BinOpConstKind::Add
    ));
    assert!(matches!(insns[2], Insn::Move(5, 2)));
}

/// §12.5: short dense tables preserve first-match dispatch; sparse cases stay chains.
#[test]
fn case_jump_admits_short_dense_tables() {
    let span = crate::ast::Span::dummy();
    for (count, stride, expected) in [
        (3, 1, false),
        (4, 1, true),
        (7, 1, true),
        (7, 100, false),
        (8, 100, true),
    ] {
        let mut signals = NameMap::default();
        signals.insert(Arc::from("selector"), 0);
        let arrays = HashMap::default();
        let widths = HashMap::default();
        let mut compiler = BytecodeCompiler::new(&signals, &[false], &[16], &arrays, &widths);
        let items: Vec<_> = (0..count)
            .map(|index| crate::ast::stmt::CaseItem {
                patterns: vec![Expression::new(
                    ExprKind::Number(Box::new(NumberLiteral::Integer {
                        size: Some(16),
                        signed: false,
                        base: NumberBase::Decimal,
                        value: (index * stride).to_string(),
                        cached_val: crate::ast::cache::LiteralCache::new(None),
                    })),
                    span,
                )],
                is_default: false,
                stmt: Statement::new(StatementKind::Null, span),
                span,
                pattern: None,
                guard: None,
            })
            .collect();
        assert_eq!(
            compiler.compile_case_jump(&ident_expr("selector"), &items, None, span),
            expected
        );
        assert_eq!(
            compiler
                .insns
                .iter()
                .any(|insn| matches!(insn, Insn::CaseJump(..))),
            expected
        );
    }
}

/// The read counts the peephole passes use must answer exactly what a
/// scan of the block with `insn_reads_reg` answers, before and after
/// the edits they track.
#[test]
fn reg_readers_match_a_full_scan() {
    let k = || Box::new(Value::from_u64(3, 8));
    let fallback = || {
        Insn::EvalExprFallback(EvalExprFallbackData::boxed(
            Box::new((
                Arc::new(ident_expr("x")),
                Arc::from(""),
                FbLocals::default(),
            )),
            9,
            8,
        ))
    };
    let mut insns = vec![
        Insn::LoadConst(1, k()),
        Insn::Add(2, 1, 1),
        Insn::Select(SelectData::boxed(3, 2, 1, 4)),
        Insn::Concat(5, Box::new(vec![1, 3, 3])),
        Insn::BranchIfFalse(5, 0),
        Insn::Move(6, 2),
        Insn::Nop,
    ];
    let scan = |insns: &[Insn], r: RegId, skip: &[usize]| {
        insns
            .iter()
            .enumerate()
            .any(|(j, x)| !skip.contains(&j) && BytecodeCompiler::insn_reads_reg(x, r))
    };
    let skips: [&[usize]; 5] = [&[], &[0], &[1], &[1, 2], &[2, 3, 5]];
    let check = |insns: &[Insn], rr: &RegReaders| {
        for r in 0..12 {
            for skip in skips {
                assert_eq!(
                    rr.read_outside(insns, r, skip),
                    scan(insns, r, skip),
                    "r={r} skip={skip:?}"
                );
            }
        }
    };
    let mut rr = RegReaders::new(&insns);
    check(&insns, &rr);
    // Edit the way the passes do: remove the old form, add the new one.
    rr.remove(&insns[1]);
    insns[1] = Insn::BinOpConst(BinOpConstData::boxed(2, 4, k(), BinOpConstKind::Add));
    rr.add(&insns[1]);
    check(&insns, &rr);
    // A fallback reads every register.
    rr.remove(&insns[6]);
    insns[6] = fallback();
    rr.add(&insns[6]);
    check(&insns, &rr);
    rr.remove(&insns[6]);
    insns[6] = Insn::Nop;
    check(&insns, &rr);
}

fn ident_expr(name: &str) -> Expression {
    let span = crate::ast::Span::dummy();
    Expression::new(
        ExprKind::Ident(Box::new(HierarchicalIdentifier {
            root: None,
            module_scoped: false,
            path: vec![HierPathSegment {
                name: crate::ast::Identifier {
                    name: name.to_owned(),
                    span,
                },
                selects: Vec::new(),
                scoped: false,
            }],
            span,
            cached_signal_id: crate::ast::cache::SignalCache::new(None),
            cached_resolved_name: crate::ast::cache::NameCache::new(),
            bound: crate::ast::binding::Bound::UNSET,
        })),
        span,
    )
}

fn indexed_expr(name: &str, index: char) -> Expression {
    let span = crate::ast::Span::dummy();
    Expression::new(
        ExprKind::Index {
            expr: Box::new(ident_expr(name)),
            index: Box::new(Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::UnbasedUnsized(index))),
                span,
            )),
        },
        span,
    )
}

fn nested_indexed_expr(name: &str, outer: char, inner: char) -> Expression {
    let span = crate::ast::Span::dummy();
    Expression::new(
        ExprKind::Index {
            expr: Box::new(indexed_expr(name, outer)),
            index: Box::new(Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::UnbasedUnsized(inner))),
                span,
            )),
        },
        span,
    )
}

#[test]
fn generated_nonzero_outer_index_resolves_to_flattened_signal() {
    let mut signals = NameMap::default();
    signals.insert(Arc::from("flat"), 0);
    let arrays: HashMap<String, (i64, i64, u32)> = HashMap::default();
    let widths: HashMap<String, u32> = HashMap::default();
    let compiler = BytecodeCompiler::new(&signals, &[false], &[160], &arrays, &widths);

    assert_eq!(
        compiler.flattened_outer_const_signal_id(&indexed_expr("flat", '1')),
        Some(0)
    );
}

#[test]
fn genuine_array_shapes_do_not_resolve_as_flattened_signals() {
    let mut signals = NameMap::default();
    signals.insert(Arc::from("flat"), 0);
    let widths: HashMap<String, u32> = HashMap::default();
    let expr = indexed_expr("flat", '1');

    let mut arrays: HashMap<String, (i64, i64, u32)> = HashMap::default();
    arrays.insert("flat".to_owned(), (0, 3, 160));
    let compiler = BytecodeCompiler::new(&signals, &[false], &[160], &arrays, &widths);
    assert_eq!(compiler.flattened_outer_const_signal_id(&expr), None);

    let arrays: HashMap<String, (i64, i64, u32)> = HashMap::default();
    let mut packed_elem_widths: xezim_core::shared_names::SharedNameMap<u32> = Default::default();
    packed_elem_widths.insert("flat".to_owned(), 32);
    let mut compiler = BytecodeCompiler::new(&signals, &[false], &[160], &arrays, &widths);
    compiler.set_packed_elem_widths(&packed_elem_widths);
    assert_eq!(compiler.flattened_outer_const_signal_id(&expr), None);

    let mut multi_dim_arrays: HashSet<String> = HashSet::default();
    multi_dim_arrays.insert("flat".to_owned());
    let mut compiler = BytecodeCompiler::new(&signals, &[false], &[160], &arrays, &widths);
    compiler.set_multi_dim_arrays(&multi_dim_arrays);
    assert_eq!(compiler.flattened_outer_const_signal_id(&expr), None);
}

#[test]
fn constant_multi_dim_array_element_uses_scalar_bytecode() {
    let mut signals = NameMap::default();
    signals.insert(Arc::from("m[1][0]"), 0);
    let arrays: HashMap<String, (i64, i64, u32)> = HashMap::default();
    let widths: HashMap<String, u32> = HashMap::default();
    let mut multi_dim_arrays: HashSet<String> = HashSet::default();
    multi_dim_arrays.insert("m".to_owned());
    let lhs = nested_indexed_expr("m", '1', '0');

    let mut compiler = BytecodeCompiler::new(&signals, &[false], &[8], &arrays, &widths);
    compiler.set_multi_dim_arrays(&multi_dim_arrays);
    assert_eq!(compiler.const_multi_dim_array_elem_signal_id(&lhs), Some(0));
    assert!(compiler.compile_nba_target(&lhs, 0, 8));
    let block = compiler.finish();
    assert!(matches!(
        block.instructions.as_slice(),
        [Insn::NbaAssign(0, 0, 8)]
    ));

    let mut compiler = BytecodeCompiler::new(&signals, &[false], &[8], &arrays, &widths);
    compiler.set_multi_dim_arrays(&multi_dim_arrays);
    assert!(compiler.compile_expr(&lhs, 0).is_some());
    let block = compiler.finish();
    assert!(matches!(
        block.instructions.as_slice(),
        [Insn::LoadSignal(0, 0)]
    ));
}

/// §9.4.1 / §22.7: a root expression's result is read after the block
/// runs, so the peepholes must not drop it. `1 * 2.0` is the form a
/// bare delay takes when the module's time unit is not the global tick
/// (`#1` under `timescale 1ns/100ps` becomes `1 * 10.0`); constant
/// folding reduced it to a `LoadConst` nothing in the block read, which
/// was then deleted — the fast `always #d` path read a stale register
/// and looped at zero delay.
#[test]
fn root_expr_result_survives_constant_folding() {
    let signals = NameMap::default();
    let arrays: HashMap<String, (i64, i64, u32)> = HashMap::default();
    let widths: HashMap<String, u32> = HashMap::default();
    let sp = crate::ast::Span::dummy();
    let one = Expression::new(
        ExprKind::Number(Box::new(NumberLiteral::Integer {
            size: None,
            signed: true,
            base: crate::ast::expr::NumberBase::Decimal,
            value: "1".into(),
            cached_val: crate::ast::cache::LiteralCache::new(None),
        })),
        sp,
    );
    let two = Expression::new(ExprKind::Number(Box::new(NumberLiteral::Real(2.0))), sp);
    let expr = Expression::new(
        ExprKind::Binary {
            op: crate::ast::expr::BinaryOp::Mul,
            left: Box::new(one),
            right: Box::new(two),
        },
        sp,
    );
    let mut compiler = BytecodeCompiler::new(&signals, &[], &[], &arrays, &widths);
    let result = compiler.compile_root_expr(&expr).expect("compiles");
    let block = compiler.finish();
    assert!(
        block.instructions.iter().any(|i| matches!(
            i,
            Insn::LoadConst(r, v) if *r == result && v.is_real && v.to_f64() == 2.0
        )),
        "result register {result} not written: {:?}",
        block.instructions
    );
}

#[test]
fn register_ids_do_not_wrap_at_u16_limit() {
    let signals = NameMap::default();
    let arrays: HashMap<String, (i64, i64, u32)> = HashMap::default();
    let widths: HashMap<String, u32> = HashMap::default();
    let mut compiler = BytecodeCompiler::new(&signals, &[], &[], &arrays, &widths);

    let mut last = 0;
    for _ in 0..=u16::MAX {
        last = compiler.alloc_reg();
    }
    compiler.emit(Insn::LoadConst(last, Box::new(Value::zero(1))));

    let block = compiler.finish();
    assert_eq!(last, u16::MAX);
    assert_eq!(block.num_regs, u16::MAX as u32 + 1);
    assert!(matches!(
        block.instructions.last(),
        Some(Insn::LoadConst(reg, _)) if u32::from(*reg) < block.num_regs
    ));

    // The next temporary is the first ID that cannot be represented by
    // the compact instruction encoding. It must request fallback instead
    // of wrapping to register zero as it did in BUG_REPORT.md.
    let mut compiler = BytecodeCompiler::new(&signals, &[], &[], &arrays, &widths);
    for _ in 0..=u16::MAX {
        compiler.alloc_reg();
    }
    let expr = Expression::new(
        ExprKind::Number(Box::new(NumberLiteral::UnbasedUnsized('0'))),
        crate::ast::Span::dummy(),
    );
    assert_eq!(compiler.compile_root_expr(&expr), None);
    assert!(compiler.register_overflow);
    assert_eq!(compiler.next_reg, u16::MAX as u32 + 1);
}

#[test]
fn redundant_resizes_become_nops_and_narrowing_ones_survive() {
    // Signal 0 is 8 bits, so the first resize is already satisfied; the
    // second genuinely narrows; the third is satisfied by the second.
    let mut insns = vec![
        Insn::LoadSignal(0, 0),
        Insn::Resize(0, 8),
        Insn::Resize(0, 4),
        Insn::Resize(0, 4),
    ];
    BytecodeCompiler::elide_redundant_resizes(&mut insns, &[8], None, 1);
    assert!(matches!(
        insns.as_slice(),
        [
            Insn::LoadSignal(0, 0),
            Insn::Nop,
            Insn::Resize(0, 4),
            Insn::Nop
        ]
    ));
}

#[test]
fn a_resize_that_is_a_branch_target_is_never_removed() {
    // Control can arrive at index 3 without having run index 2, so the
    // width of r0 there depends on the path taken.
    let mut insns = vec![
        Insn::LoadSignal(0, 0),
        Insn::BranchIfFalse(0, 3),
        Insn::Resize(0, 8),
        Insn::Resize(0, 8),
    ];
    BytecodeCompiler::elide_redundant_resizes(&mut insns, &[8], None, 1);
    assert!(matches!(insns[2], Insn::Nop));
    assert!(matches!(insns[3], Insn::Resize(0, 8)));
}

fn carrying_fallback(reg: Option<RegId>) -> Insn {
    let stmt = Statement::new(
        StatementKind::Expr(ident_expr("x")),
        crate::ast::Span::dummy(),
    );
    let locals: FbLocals = match reg {
        Some(reg) => vec![FbLocal {
            name: Arc::from("x"),
            reg,
            kind: LocalKind::Int {
                width: 8,
                signed: false,
                two_state: false,
            },
            via_binding: false,
            class: None,
        }]
        .into_boxed_slice(),
        None => FbLocals::default(),
    };
    Insn::StmtFallback(Box::new((Arc::new(stmt), Arc::from(""), locals)))
}

/// A fallback that carries a register-backed local copies it back, so
/// nothing known about that register before it may be used after it.
#[test]
fn constant_folding_stops_at_a_fallback_that_carries_the_register() {
    let run = |fb: Insn| {
        let mut insns = vec![
            Insn::LoadConst(0, Box::new(Value::from_u64(3, 8))),
            Insn::LoadSignal(2, 0),
            fb,
            Insn::BitSelect(1, 2, 0),
            Insn::BlockingAssign(0, 1, 8),
        ];
        BytecodeCompiler::fold_const_regs(&mut insns, &[8]);
        insns
    };
    let carried = run(carrying_fallback(Some(0)));
    assert!(
        matches!(carried[3], Insn::BitSelect(1, 2, 0)),
        "{:?}",
        carried[3]
    );
    // An ordinary fallback cannot see registers: the index still folds.
    let plain = run(carrying_fallback(None));
    assert!(
        matches!(plain[3], Insn::BitSelectConst(1, 2, 3)),
        "{:?}",
        plain[3]
    );
}

/// Carried locals live in the four-state register file; the two-state
/// lowering must leave such a block alone.
#[test]
fn two_state_lowering_refuses_a_fallback_that_carries_locals() {
    let block = |fb: Insn| CompiledBlock {
        instructions: vec![
            Insn::LoadConst(0, Box::new(Value::from_u64(3, 8))),
            fb,
            Insn::NbaAssign(0, 0, 8),
        ],
        num_regs: 1,
        has_fallback: true,
        nba_dup_targets: false,
        foreach_slots: 0,
        static_locals: Box::new([]),
    };
    let lower =
        |cb: &CompiledBlock| lower_two_state(cb, &[8], &[false], &[false], &HashMap::default());
    assert!(lower(&block(carrying_fallback(Some(0)))).is_none());
    assert!(lower(&block(carrying_fallback(None))).is_some());
}

#[test]
fn wide_ashr_lowers_to_washr_in_the_wide_bank() {
    // A signed wide (128-bit) source loaded via `LoadSignalSigned`, an
    // arithmetic shift right by a narrow register amount, and a same-width
    // blocking store back to the signed signal. Previously the `wide signed
    // signal` load gate bailed the whole block; now the signed wide load is
    // admitted into the wide bank and the AShr lowers to `WAShr`.
    let cb = CompiledBlock {
        instructions: vec![
            Insn::LoadSignalSigned(0, 0),
            Insn::LoadConst(1, Box::new(Value::from_u64(4, 8))),
            Insn::AShr(2, 0, 1),
            Insn::BlockingAssign(0, 2, 128),
        ],
        num_regs: 3,
        has_fallback: false,
        nba_dup_targets: false,
        foreach_slots: 0,
        static_locals: Box::new([]),
    };
    let ts = lower_two_state(
        &cb,
        &[128],
        &[true],
        &[false],
        &HashMap::default(),
    )
    .expect("signed wide AShr lowers into the wide bank");
    assert!(ts.has_wide);
    assert!(ts
        .insns
        .iter()
        .any(|i| matches!(i, TsInsn::WAShr { w: 128, .. })));
    // A narrow AShr still lowers to the narrow `AShr` (not `WAShr`).
    let narrow = CompiledBlock {
        instructions: vec![
            Insn::LoadSignalSigned(0, 0),
            Insn::LoadConst(1, Box::new(Value::from_u64(2, 8))),
            Insn::AShr(2, 0, 1),
            Insn::BlockingAssign(0, 2, 8),
        ],
        num_regs: 3,
        has_fallback: false,
        nba_dup_targets: false,
        foreach_slots: 0,
        static_locals: Box::new([]),
    };
    let ts = lower_two_state(
        &narrow,
        &[8],
        &[true],
        &[false],
        &HashMap::default(),
    )
    .expect("narrow AShr lowers");
    assert!(ts
        .insns
        .iter()
        .any(|i| matches!(i, TsInsn::AShr { w: 8, .. }) && !matches!(i, TsInsn::WAShr { .. })));
    // An amount >= the bank's max (513 bits) still bails to 4-state.
    let too_wide = CompiledBlock {
        instructions: vec![
            Insn::LoadSignalSigned(0, 0),
            Insn::LoadConst(1, Box::new(Value::from_u64(2, 8))),
            Insn::AShr(2, 0, 1),
        ],
        num_regs: 3,
        has_fallback: false,
        nba_dup_targets: false,
        foreach_slots: 0,
        static_locals: Box::new([]),
    };
    assert!(
        lower_two_state(
            &too_wide,
            &[513],
            &[true],
            &[false],
            &HashMap::default()
        )
        .is_none(),
        ">512-bit signed wide AShr must stay on the 4-state path"
    );
}

#[test]
fn arithmetic_on_a_possibly_real_operand_keeps_its_resize() {
    // A signal's declared type may be `real`, and `Value::add` then returns
    // a 64-bit `from_f64` instead of `max(width)` — so the result width is
    // not established here even though both operand widths are known.
    // `bitwise_or` has no such special case, so its resize does go.
    let mut insns = vec![
        Insn::LoadSignal(0, 0),
        Insn::LoadSignal(1, 0),
        Insn::Add(2, 0, 1),
        Insn::Resize(2, 8),
        Insn::BitOr(3, 0, 1),
        Insn::Resize(3, 8),
    ];
    BytecodeCompiler::elide_redundant_resizes(&mut insns, &[8], None, 4);
    assert!(matches!(insns[3], Insn::Resize(2, 8)));
    assert!(matches!(insns[5], Insn::Nop));
}

// Phase 4 deferred-item-2: dead-constant branch folding in
// `fold_const_regs_masked`. `BranchIfFalse` on a known true condition
// becomes a Nop (never taken); on a known false/x condition it becomes an
// unconditional Jump to the same target (always taken).
#[test]
fn dead_constant_branch_folding() {
    let fold = |insns: &mut Vec<Insn>| {
        BytecodeCompiler::fold_const_regs(insns, &[]);
    };
    let truev = Value::from_u64(3, 8); // nonzero
    let falsev = Value::from_u64(0, 8);
    // cond = known true -> BranchIfFalse never fires -> Nop.
    let mut t = vec![
        Insn::LoadConst(0, Box::new(truev.clone())),
        Insn::BranchIfFalse(0, 7),
    ];
    fold(&mut t);
    assert!(matches!(t[1], Insn::Nop), "{:?}", t[1]);
    // cond = known false -> BranchIfFalse always fires -> Jump(target).
    let mut f = vec![
        Insn::LoadConst(0, Box::new(falsev.clone())),
        Insn::BranchIfFalse(0, 9),
    ];
    fold(&mut f);
    assert!(matches!(f[1], Insn::Jump(9)), "{:?}", f[1]);
    // BranchUnlessZero: known false -> never fires -> Nop; known true -> Jump.
    let mut uf = vec![
        Insn::LoadConst(0, Box::new(falsev.clone())),
        Insn::BranchUnlessZero(0, 3),
    ];
    fold(&mut uf);
    assert!(matches!(uf[1], Insn::Nop), "{:?}", uf[1]);
    let mut ut = vec![
        Insn::LoadConst(0, Box::new(truev.clone())),
        Insn::BranchUnlessZero(0, 4),
    ];
    fold(&mut ut);
    assert!(matches!(ut[1], Insn::Jump(4)), "{:?}", ut[1]);
    // CmpBranchConst Eq: known src == K -> comparison true -> Nop.
    let mut e2 = vec![
        Insn::LoadConst(0, Box::new(Value::from_u64(5, 8))),
        Insn::CmpBranchConst(CmpBranchConstData::boxed(
            BinOpConstKind::Eq,
            0,
            Box::new(Value::from_u64(5, 8)),
            2,
            11,
        )),
    ];
    fold(&mut e2);
    assert!(matches!(e2[1], Insn::Nop), "{:?}", e2[1]);
    // CmpBranch (two-register): both comparison operands known -> fold.
    // 7 < 3 is false -> branch fires -> Jump.
    let mut cb = vec![
        Insn::LoadConst(0, Box::new(Value::from_u64(7, 8))),
        Insn::LoadConst(1, Box::new(Value::from_u64(3, 8))),
        Insn::CmpBranch(CmpBranchData::boxed(CmpKind::Lt, 0, 1, 2, 13)),
    ];
    fold(&mut cb);
    assert!(matches!(cb[2], Insn::Jump(13)), "{:?}", cb[2]);
    // 3 == 3 is true -> branch never fires -> Nop.
    let mut ce = vec![
        Insn::LoadConst(0, Box::new(Value::from_u64(3, 8))),
        Insn::LoadConst(1, Box::new(Value::from_u64(3, 8))),
        Insn::CmpBranch(CmpBranchData::boxed(CmpKind::Eq, 0, 1, 2, 5)),
    ];
    fold(&mut ce);
    assert!(matches!(ce[2], Insn::Nop), "{:?}", ce[2]);
}

// Phase 4 deferred-item-2: width-gated identity / zero strength reductions in
/// §11.4.3: a zero divisor can produce X from two-state operands, so
/// folding a later multiply by zero would change the result.
#[test]
fn const_folder_preserves_unknown_arithmetic_results() {
    for op in [Insn::Div(2, 0, 1), Insn::Mod(2, 0, 1), Insn::Pow(2, 0, 1)] {
        let zero = Box::new(Value::zero(8));
        let mut insns = vec![
            Insn::LoadSignal(0, 0),
            Insn::DropXz(0),
            Insn::LoadSignal(1, 1),
            Insn::DropXz(1),
            op,
            Insn::BinOpConst(BinOpConstData::boxed(3, 2, zero, BinOpConstKind::Mul)),
        ];
        BytecodeCompiler::fold_const_regs(&mut insns, &[8, 8]);
        assert!(matches!(insns[5], Insn::BinOpConst(_)), "{insns:?}");
    }
}

// `fold_const_regs_masked`: x+0 -> Move(x), x-0 -> Move(x), x*1 -> Move(x),
// x*0 -> LoadConst(0). These fire only when the magnitude operand's width is
// tracked AND it is PROVABLY 2-STATE (an x/z-capable live signal must not be
// folded per §11.4.3) AND the constant is an unsigned non-real x/z-free
// integer no wider than the operand (so max(x.w, k.w) == x.w and the result
// is bit-, width- and sign-identical).
#[test]
fn identity_strength_reductions() {
    let fold = |insns: &mut Vec<Insn>| BytecodeCompiler::fold_const_regs(insns, &[8]);
    // x = LoadSignal 8-bit unsigned; then x + 0 -> Move(d, x).
    let zero = Value::from_u64(0, 8);
    let one = Value::from_u64(1, 8);
    // A live 8-bit signal is NOT provably 2-state, so the identity/zero
    // folds must NOT fire: `x + 0 -> x` would copy x's raw x/z bits instead
    // of the all-x result IEEE requires (Add, Sub, Mul each stay in place).
    let mut a0 = vec![
        Insn::LoadSignal(0, 0),
        Insn::LoadConst(1, Box::new(zero.clone())),
        Insn::Add(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut a0);
    assert!(matches!(a0[2], Insn::Add(2, 0, 1)), "{:?}", a0[2]);
    let mut s0 = vec![
        Insn::LoadSignal(0, 0),
        Insn::LoadConst(1, Box::new(zero.clone())),
        Insn::Sub(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut s0);
    assert!(matches!(s0[2], Insn::Sub(2, 0, 1)), "{:?}", s0[2]);
    let mut m0 = vec![
        Insn::LoadSignal(0, 0),
        Insn::LoadConst(1, Box::new(one.clone())),
        Insn::Mul(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut m0);
    assert!(matches!(m0[2], Insn::Mul(2, 0, 1)), "{:?}", m0[2]);
    let mut z0 = vec![
        Insn::LoadSignal(0, 0),
        Insn::LoadConst(1, Box::new(zero.clone())),
        Insn::Mul(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut z0);
    assert!(matches!(z0[2], Insn::Mul(2, 0, 1)), "{:?}", z0[2]);
    // The same folds fire once the magnitude is PROVABLY 2-state (DropXz
    // discards x/z, so reg 0 is known 2-state but not a known constant).
    let mut a = vec![
        Insn::LoadSignal(0, 0),
        Insn::DropXz(0),
        Insn::LoadConst(1, Box::new(zero.clone())),
        Insn::Add(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut a);
    assert!(matches!(a[3], Insn::Move(2, 0)), "{:?}", a[3]);
    // x - 0
    let mut s = vec![
        Insn::LoadSignal(0, 0),
        Insn::DropXz(0),
        Insn::LoadConst(1, Box::new(zero.clone())),
        Insn::Sub(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut s);
    assert!(matches!(s[3], Insn::Move(2, 0)), "{:?}", s[3]);
    // x * 1
    let mut m = vec![
        Insn::LoadSignal(0, 0),
        Insn::DropXz(0),
        Insn::LoadConst(1, Box::new(one.clone())),
        Insn::Mul(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut m);
    assert!(matches!(m[3], Insn::Move(2, 0)), "{:?}", m[3]);
    // x * 0 -> LoadConst(2, 0) at width max(8, 8) = 8.
    let mut z = vec![
        Insn::LoadSignal(0, 0),
        Insn::DropXz(0),
        Insn::LoadConst(1, Box::new(zero.clone())),
        Insn::Mul(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut z);
    assert!(
        matches!(z[3], Insn::LoadConst(2, ref k) if k.width == 8 && k.is_nonzero() == Some(false)),
        "{:?}",
        z[3]
    );
    // A WIDER constant must NOT fold the Move identity (would narrow the
    // result): x + 16'd0 on an 8-bit x keeps the Add.
    let wide = Value::from_u64(0, 16);
    let mut w = vec![
        Insn::LoadSignal(0, 0),
        Insn::DropXz(0),
        Insn::LoadConst(1, Box::new(wide)),
        Insn::Add(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut w);
    assert!(matches!(w[3], Insn::Add(2, 0, 1)), "{:?}", w[3]);
}

// Strength reduction of a variable against a constant power-of-two, on the
// two-register Mul/Div/Mod forms BEFORE fuse_binop_const absorbs them
// (`issue-2025` item-2 register-width work). `x/a/b` are 8-bit unsigned
// signals (signal 0); signal 1 is signed and must NOT be reduced (its Div
// rounds toward zero, a `>>` would floor). A bare live signal is not provably
// 2-state, so the magnitude is wrapped in `DropXz` (making it provably 2-state
// while staying a runtime variable) for the reductions that must fire — an
// x/z-capable live magnitude must NOT reduce (§11.4.3).
#[test]
fn strength_reduce_shift_unsigned() {
    let sw: &[u32] = &[8, 8]; // signals 0,1 both 8-bit
    let red = |insns: &mut Vec<Insn>| BytecodeCompiler::strength_reduce_shift(insns, sw);
    // A live signal magnitude is NOT provably 2-state: no reduction.
    let mut live = vec![
        Insn::LoadSignal(0, 0),
        Insn::LoadConst(1, Box::new(Value::from_u64(8, 8))),
        Insn::Mul(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    red(&mut live);
    assert!(matches!(live[2], Insn::Mul(2, 0, 1)), "{:?}", live[2]);
    // x * 8 -> x << 3  (magnitude provably 2-state via DropXz).
    let mut a = vec![
        Insn::LoadSignal(0, 0),
        Insn::DropXz(0),
        Insn::LoadConst(1, Box::new(Value::from_u64(8, 8))),
        Insn::Mul(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    red(&mut a);
    assert!(matches!(a[3], Insn::Shl(2, 0, 1)), "{:?}", a[3]);
    assert!(matches!(&a[2], Insn::LoadConst(_, k) if k.to_u64() == Some(3)), "{:?}", a[2]);
    // unsigned a / 4 -> a >> 2
    let mut d = vec![
        Insn::LoadSignal(0, 0),
        Insn::DropXz(0),
        Insn::LoadConst(1, Box::new(Value::from_u64(4, 8))),
        Insn::Div(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    red(&mut d);
    assert!(matches!(d[3], Insn::Shr(2, 0, 1)), "{:?}", d[3]);
    assert!(matches!(&d[2], Insn::LoadConst(_, k) if k.to_u64() == Some(2)), "{:?}", d[2]);
    // unsigned y % 16 -> y & 15
    let mut m = vec![
        Insn::LoadSignal(0, 0),
        Insn::DropXz(0),
        Insn::LoadConst(1, Box::new(Value::from_u64(16, 8))),
        Insn::Mod(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    red(&mut m);
    assert!(matches!(m[3], Insn::BitAnd(2, 0, 1)), "{:?}", m[3]);
    assert!(matches!(&m[2], Insn::LoadConst(_, k) if k.to_u64() == Some(15)), "{:?}", m[2]);
    // Signed DIV must NOT reduce: x is LoadSignalSigned (signal 1).
    let mut s = vec![
        Insn::LoadSignalSigned(0, 1),
        Insn::LoadConst(1, Box::new(Value::from_u64(4, 8))),
        Insn::Div(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    red(&mut s);
    assert!(matches!(s[2], Insn::Div(2, 0, 1)), "{:?}", s[2]);
    assert!(matches!(&s[1], Insn::LoadConst(_, k) if k.to_u64() == Some(4)), "{:?}", s[1]);
    // `signed_t x; x = unsigned_signal; x / 4` (a Move then Div): the copy
    // severs sign provenance, so the SIGNED magnitude must not reduce even
    // though the source signal is unsigned.
    let mut mv = vec![
        Insn::LoadSignal(0, 0),
        Insn::Move(3, 0),
        Insn::LoadConst(1, Box::new(Value::from_u64(4, 8))),
        Insn::Div(2, 3, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    red(&mut mv);
    assert!(matches!(mv[3], Insn::Div(2, 3, 1)), "{:?}", mv[3]);
    assert!(matches!(&mv[2], Insn::LoadConst(_, k) if k.to_u64() == Some(4)), "{:?}", mv[2]);
}

// class-perf: an all-or-nothing method-body compile lowers `this.<member>`
// reads and writes to LoadClassMember/StoreClassMember, never an AST
// fallback, for a body the compiler fully understands.
#[test]
fn method_body_this_member_lowers() {
    fn span() -> crate::ast::Span {
        crate::ast::Span::dummy()
    }
    fn this_member(member: &str) -> Expression {
        Expression::new(
            ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(Expression::new(ExprKind::This, span())),
                member: crate::ast::Identifier {
                    name: member.to_string(),
                    span: span(),
                },
                scoped: false,
            })),
            span(),
        )
    }
    fn num(n: u64) -> Expression {
        Expression::new(
            ExprKind::Number(Box::new(NumberLiteral::Integer {
                size: None,
                signed: false,
                base: NumberBase::Decimal,
                value: n.to_string(),
                cached_val: Default::default(),
            })),
            span(),
        )
    }
    // function int f(int delta); this.acc = 5; return this.acc; endfunction
    let formals = vec![("delta".to_string(), 32u32)];
    let class_formals: HashSet<String> = Default::default();
    let stmt_store = Statement::new(
        StatementKind::BlockingAssign {
            lvalue: this_member("acc"),
            rvalue: num(5),
        },
        span(),
    );
    let stmt_ret = Statement::new(StatementKind::Return(Some(this_member("acc"))), span());
    let body: Vec<&Statement> = vec![&stmt_store, &stmt_ret];

    let sigmap: NameMap = Default::default();
    let sig_signed: Vec<bool> = Vec::new();
    let sig_w: Vec<u32> = Vec::new();
    let arrays: HashMap<String, (i64, i64, u32)> = Default::default();
    let widths: HashMap<String, u32> = Default::default();
    let mut compiler = BytecodeCompiler::new(&sigmap, &sig_signed, &sig_w, &arrays, &widths);

    let mut admission = MethodAdmission::default();
    admission
        .instance_fields
        .insert(String::new(), ["acc".to_string()].into_iter().collect());
    compiler.method_admission = Some(std::rc::Rc::new(admission));

    let empty_fns: HashMap<String, FunctionDeclaration> = HashMap::default();
    let out = compiler.compile_class_method(
        &formals,
        &class_formals,
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &None,
        &HashMap::default(),
        &HashMap::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashMap::default(),
        &HashSet::default(),
        &HashMap::default(),
        &HashSet::default(),
        &empty_fns,
        &HashMap::default(),
        "",
        &HashMap::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &[],
        Some(("f", 32, false, false)),
        false,
        &body,
    );
    let (block, this_reg, _result_reg, _ret_reg) =
        out.expect("simple this.member body should compile all-or-nothing");
    // `this` is the method's first allocated register, kept OUT of register 0
    // (the runtime's bare/null-receiver sentinel for collection-element
    // dispatch arms — issue-1714), so it lands in register 1.
    assert_eq!(this_reg, 1);
    // Exactly one store and one load of the `acc` member.
    let stores = block
        .instructions
        .iter()
        .filter(|i| matches!(i, Insn::StoreClassMember(..)))
        .count();
    let loads = block
        .instructions
        .iter()
        .filter(|i| matches!(i, Insn::LoadClassMember(..)))
        .count();
    assert_eq!(stores, 1, "expected one StoreClassMember, got {stores}");
    assert_eq!(loads, 1, "expected one LoadClassMember, got {loads}");
    assert!(!block.has_fallback, "method body must have no AST fallback");
}

// class-perf: a body that CALLS a method (`this.compute(1)`) in an
// EXPRESSION position on `this` now LOWERS to a CallMethod instruction
// (Step 4): the compiled body re-enters the interpreter's method
// dispatcher for the callee, so the caller stays 100% VM. Still
// byte-identical by construction (the callee keeps full AST semantics).
#[test]
fn method_body_with_call_lowers_to_callmethod() {
    fn span() -> crate::ast::Span {
        crate::ast::Span::dummy()
    }
    fn this_member(member: &str) -> Expression {
        Expression::new(
            ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(Expression::new(ExprKind::This, span())),
                member: crate::ast::Identifier {
                    name: member.to_string(),
                    span: span(),
                },
                scoped: false,
            })),
            span(),
        )
    }
    // return this.compute(1);   (a virtual method call)
    let call = Expression::new(
        ExprKind::Call(Box::new(CallData {
            func: Box::new(this_member("compute")),
            args: vec![Expression::new(
                ExprKind::Number(Box::new(NumberLiteral::UnbasedUnsized('1'))),
                span(),
            )],
        })),
        span(),
    );
    let stmt_ret = Statement::new(StatementKind::Return(Some(call)), span());
    let body: Vec<&Statement> = vec![&stmt_ret];

    let sigmap: NameMap = Default::default();
    let sig_signed: Vec<bool> = Vec::new();
    let sig_w: Vec<u32> = Vec::new();
    let arrays: HashMap<String, (i64, i64, u32)> = Default::default();
    let widths: HashMap<String, u32> = Default::default();
    let mut compiler = BytecodeCompiler::new(&sigmap, &sig_signed, &sig_w, &arrays, &widths);
    compiler.method_admission = Some(std::rc::Rc::new(MethodAdmission::default()));

    let empty_fns: HashMap<String, FunctionDeclaration> = HashMap::default();
    let out = compiler.compile_class_method(
        &[],
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &None,
        &HashMap::default(),
        &HashMap::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashMap::default(),
        &HashSet::default(),
        &HashMap::default(),
        &HashSet::default(),
        &empty_fns,
        &HashMap::default(),
        "",
        &HashMap::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &[],
        Some(("f", 32, false, false)),
        false,
        &body,
    );
    let compiled =
        out.expect("a body whose only call is this.compute(1) must now compile (CallMethod)");
    let cm = compiled
        .0
        .instructions
        .iter()
        .filter(|i| {
            matches!(
                i,
                Insn::CallMethod(..)
                    | Insn::CallCollMethod(..)
                    | Insn::LoadCollElem(..)
                    | Insn::StoreCollElem(..)
            )
        })
        .count();
    assert_eq!(cm, 1, "expected one CallMethod, got {cm}");
    assert!(
        !compiled.0.has_fallback,
        "method body must have no AST fallback"
    );
}

// A class method with an unresolved bare name must decline compilation
// so the interpreter can resolve the name against its lexical class scope.
#[test]
fn method_body_with_unresolved_class_scope_name_bails() {
    // return os; (no register, member metadata, or module signal binds os)
    let stmt_ret = Statement::new(
        StatementKind::Return(Some(ident_expr("os"))),
        crate::ast::Span::dummy(),
    );
    let body: Vec<&Statement> = vec![&stmt_ret];

    let sigmap: NameMap = Default::default();
    let sig_signed: Vec<bool> = Vec::new();
    let sig_w: Vec<u32> = Vec::new();
    let arrays: HashMap<String, (i64, i64, u32)> = Default::default();
    let widths: HashMap<String, u32> = Default::default();

    let mut compiler = BytecodeCompiler::new(&sigmap, &sig_signed, &sig_w, &arrays, &widths);
    let empty_fns: HashMap<String, FunctionDeclaration> = HashMap::default();
    assert!(
        compiler
            .compile_class_method(
                &[],
                &HashSet::default(),
                &HashSet::default(),
                &HashSet::default(),
                &HashSet::default(),
                &None,
                &HashMap::default(),
                &HashMap::default(),
                &HashSet::default(),
                &HashSet::default(),
                &HashMap::default(),
                &HashSet::default(),
                &HashMap::default(),
                &HashSet::default(),
                &empty_fns,
                &HashMap::default(),
                "",
                &HashMap::default(),
                &HashSet::default(),
                &HashSet::default(),
                &HashSet::default(),
                &HashSet::default(),
                &HashSet::default(),
                &HashSet::default(),
                &HashSet::default(),
                &HashSet::default(),
                &HashSet::default(),
                &[],
                Some(("f", 32, false, false)),
                false,
                &body
            )
            .is_none(),
        "an unresolved class-scope name must leave the method on the interpreter"
    );
}

#[test]
fn method_body_with_shallow_copy_lowers_to_shallow_copy_insn() {
    // function int clone_val(C src, C p2); p2 = new src; return p2.x; endfunction
    fn span() -> crate::ast::Span {
        crate::ast::Span::dummy()
    }
    let stmt_assign = Statement::new(
        StatementKind::BlockingAssign {
            lvalue: ident_expr("p2"),
            rvalue: Expression::new(
                ExprKind::ShallowCopy {
                    source: Box::new(ident_expr("src")),
                },
                span(),
            ),
        },
        span(),
    );
    let stmt_ret = Statement::new(
        StatementKind::Return(Some(Expression::new(
            ExprKind::MemberAccess(Box::new(MemberAccessData {
                expr: Box::new(ident_expr("p2")),
                member: crate::ast::Identifier {
                    name: "x".to_string(),
                    span: span(),
                },
                scoped: false,
            })),
            span(),
        ))),
        span(),
    );
    let body: Vec<&Statement> = vec![&stmt_assign, &stmt_ret];

    let sigmap: NameMap = Default::default();
    let sig_signed: Vec<bool> = Vec::new();
    let sig_w: Vec<u32> = Vec::new();
    let arrays: HashMap<String, (i64, i64, u32)> = Default::default();
    let widths: HashMap<String, u32> = Default::default();

    let mut compiler = BytecodeCompiler::new(&sigmap, &sig_signed, &sig_w, &arrays, &widths);
    let mut admission = MethodAdmission::default();
    admission
        .instance_fields
        .insert("C".to_string(), ["x".to_string()].into_iter().collect());
    compiler.method_admission = Some(std::rc::Rc::new(admission));
    let empty_fns: HashMap<String, FunctionDeclaration> = HashMap::default();
    let class_formals: HashSet<String> = ["src".to_string(), "p2".to_string()].into_iter().collect();
    let handle_local_types: HashMap<String, String> =
        [("src".to_string(), "C".to_string()), ("p2".to_string(), "C".to_string())]
            .into_iter()
            .collect();
    let mut handle_member_types: HashMap<String, HashMap<String, String>> = HashMap::default();
    handle_member_types.insert("C".to_string(), HashMap::default());
    let out = compiler.compile_class_method(
        &[("src".to_string(), 32), ("p2".to_string(), 32)],
        &class_formals,
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &None,
        &HashMap::default(),
        &HashMap::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashMap::default(),
        &HashSet::default(),
        &handle_local_types,
        &HashSet::default(),
        &empty_fns,
        &HashMap::default(),
        "C",
        &handle_member_types,
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &HashSet::default(),
        &[],
        Some(("clone_val", 32, true, false)),
        false,
        &body,
    );
    let compiled = out.expect("method body with `p2 = new src;` should compile to bytecode");
    let shallow_ops = compiled
        .0
        .instructions
        .iter()
        .filter(|i| matches!(i, Insn::ShallowCopy(..)))
        .count();
    assert_eq!(shallow_ops, 1, "expected one Insn::ShallowCopy");
    assert!(!compiled.0.has_fallback, "expected no AST fallback");
}

// `0 - x` must NOT fold to `Move(x)` in the peephole: `x - 0 == x` but
// `0 - x == -x`, and the one-constant-one-variable fold is only valid when the
// constant zero is the RIGHT operand of `Sub` (`Add`/`Mul` are commutative).
#[test]
fn zero_minus_x_is_not_identity() {
    let fold = |insns: &mut Vec<Insn>| BytecodeCompiler::fold_const_regs(insns, &[8]);
    let zero = Value::from_u64(0, 8);
    // 0 - x: register 0 = LoadConst(0) [known], register 1 = LoadSignal x.
    let mut s = vec![
        Insn::LoadConst(0, Box::new(zero.clone())),
        Insn::LoadSignal(1, 0),
        Insn::Sub(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut s);
    // Must remain a Sub (or some negation), NOT Move(d, x).
    assert!(
        matches!(s[2], Insn::Sub(2, 0, 1)),
        "0 - x was miscompiled: got {:?}",
        s[2]
    );
}

// §11.8.1 sign-preservation: `signed_x + unsigned_0` has an UNSIGNED result,
// so the peephole must NOT fold it to `Move(d, signed_x)` (which would retain
// signedness and make `(-8'sd5 + 8'd0) < 0` evaluate to 1 instead of 0).
#[test]
fn signed_plus_unsigned_zero_is_not_identity() {
    let fold = |insns: &mut Vec<Insn>| BytecodeCompiler::fold_const_regs(insns, &[8, 8]);
    let zero = Value::from_u64(0, 8);
    // x = LoadSignalSigned (signed), then x + 0 (const unsigned).
    let mut a = vec![
        Insn::LoadSignalSigned(0, 0),
        Insn::LoadConst(1, Box::new(zero.clone())),
        Insn::Add(2, 0, 1),
        Insn::BlockingAssign(0, 2, 8),
    ];
    fold(&mut a);
    // Must stay an Add (unsigned result, not `Move(d, signed_x)`).
    assert!(
        matches!(a[2], Insn::Add(2, 0, 1)),
        "signed_x + unsigned_0 miscompiled: got {:?}",
        a[2]
    );
}

// `x ** e` must only fold to `x`/`x*x` when the exponent is EXACTLY 1/2. An
// x/z exponent (`4'b0x01`), a signed negative (-1 via `1'sb1`, -2 via `2'sb10`),
// or a >64-bit value whose low word looks like 1/2 (`128'h...0001`) must NOT
// fold (each demands an all-`x` result / non-idempotent multiply).
#[test]
fn pow_to_u64_rejects_xz_big_and_negative_exponent() {
    let fold = |insns: &mut Vec<Insn>| BytecodeCompiler::fold_const_regs(insns, &[8]);
    let x = Insn::LoadSignal(0, 0);
    // x ** 4'b0x01 (x/z exponent) must not fold to Move / x*x.
    let xz = Value::from_inline(0b0001, 0b0010, 4); // 4'b0x01
    let mut a = vec![x.clone(), Insn::LoadConst(1, Box::new(xz)), Insn::Pow(2, 0, 1)];
    fold(&mut a);
    assert!(
        matches!(a[2], Insn::Pow(2, 0, 1)),
        "x/z exponent folded: {:?}",
        a[2]
    );
    // x ** (128'h1_0000_0000_0000_0001): low word is 1 but the exponent value
    // is NOT 1 (>64-bit truncation): must not fold.
    let big = Value::from_u128((1u128 << 64) | 1, 128);
    let mut b = vec![x.clone(), Insn::LoadConst(1, Box::new(big)), Insn::Pow(2, 0, 1)];
    fold(&mut b);
    assert!(
        matches!(b[2], Insn::Pow(2, 0, 1)),
        ">64-bit exponent folded: {:?}",
        b[2]
    );
    // x ** 1'sb1 (= -1, signed): must not fold to Move (x ** -1 is all-x).
    let mut neg1 = Value::from_inline(1, 0, 1);
    neg1.is_signed = true;
    let mut c = vec![x.clone(), Insn::LoadConst(1, Box::new(neg1)), Insn::Pow(2, 0, 1)];
    fold(&mut c);
    assert!(
        matches!(c[2], Insn::Pow(2, 0, 1)),
        "signed-negative exponent folded: {:?}",
        c[2]
    );
}

// §11.4.3: `x + 0 -> x` (and the sibling identity/zero folds) must NOT fire
// on a live-signal magnitude: `x` may hold x/z at runtime, and a `Move` fold
// would copy x's raw x-bits instead of the all-x result IEEE requires.
#[test]
fn xplus_zero_guarded_on_live_signal() {
    let fold = |insns: &mut Vec<Insn>| BytecodeCompiler::fold_const_regs(insns, &[4]);
    let zero = Value::from_u64(0, 4);
    // A live 4-bit signal (potentially x/z): the Add must survive the fold.
    let mut a = vec![
        Insn::LoadSignal(0, 0),
        Insn::LoadConst(1, Box::new(zero)),
        Insn::Add(2, 0, 1),
        Insn::BlockingAssign(0, 2, 4),
    ];
    fold(&mut a);
    assert!(matches!(a[2], Insn::Add(2, 0, 1)), "{:?}", a[2]);
    // Once the magnitude is provably 2-state (DropXz discards x/z), the fold
    // is sound and fires: x + 0 -> Move(d, x).
    let mut b = vec![
        Insn::LoadSignal(0, 0),
        Insn::DropXz(0),
        Insn::LoadConst(1, Box::new(Value::from_u64(0, 4))),
        Insn::Add(2, 0, 1),
        Insn::BlockingAssign(0, 2, 4),
    ];
    fold(&mut b);
    assert!(matches!(b[3], Insn::Move(2, 0)), "{:?}", b[3]);
}

/// §6.12.2: `ts_real_to_bits` is `Value::from_real_wrapped`'s low word at
/// every width up to 64: ties away from zero, two's complement wrap,
/// NaN and infinities to 0, including magnitudes past 2^63.
#[test]
fn ts_real_to_bits_matches_from_real_wrapped() {
    let vals = [
        0.0,
        -0.0,
        0.5,
        -0.5,
        1.5,
        2.5,
        -2.5,
        -7.49,
        300.0,
        -129.5,
        4503599627370495.5,
        9.223372036854775e18,
        9.223372036854775808e18,
        -9.223372036854775808e18,
        1.0e19,
        -1.0e19,
        1.8446744073709552e19,
        3.0e19,
        1.0e30,
        -1.0e30,
        f64::MAX,
        f64::MIN,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MIN_POSITIVE,
    ];
    for &f in &vals {
        for w in [1u32, 4, 8, 16, 31, 32, 33, 63, 64] {
            let mask = if w == 64 { u64::MAX } else { (1u64 << w) - 1 };
            let want = Value::from_real_wrapped(f, w).raw_bits();
            assert_eq!(
                (ts_real_to_bits(f) & mask, 0),
                want,
                "f={f:e} w={w}"
            );
        }
    }
}

/// §6.12: a block of real arithmetic lowers with real registers: a real
/// load, a real constant, `+`, a compare against an integral operand
/// (converted, signed), a conditional over reals, and a real store; a real
/// operand of an integral-only operation keeps the block on the VM.
#[test]
fn real_block_lowers_to_real_instructions() {
    let real = |f: f64| Box::new(Value::from_f64(f));
    let cb = CompiledBlock {
        instructions: vec![
            Insn::LoadSignalSigned(0, 0),
            Insn::LoadConst(1, real(1.5)),
            Insn::Add(2, 0, 1),
            Insn::LoadSignalSigned(3, 1),
            Insn::Lt(4, 2, 3),
            Insn::Negate(5, 2),
            Insn::Select(Box::new(SelectData {
                dest: 6,
                cond: 4,
                r#then: 5,
                r#else: 2,
                kind: SelectKind::Bits,
            })),
            Insn::Resize(6, 64),
            Insn::BlockingAssign(0, 6, 64),
        ],
        num_regs: 7,
        has_fallback: false,
        nba_dup_targets: false,
        foreach_slots: 0,
        static_locals: Box::new([]),
    };
    let ts = lower_two_state(&cb, &[64, 8], &[false, true], &[true, false], &HashMap::default())
        .expect("real block lowers");
    assert!(!ts.tsx, "real blocks stay off the x-plane executor");
    assert!(ts.insns.iter().any(|i| matches!(i, TsInsn::FAdd { .. })));
    assert!(ts.insns.iter().any(|i| matches!(
        i,
        TsInsn::IToF { sh: 56, signed: true, .. }
    )));
    assert!(ts.insns.iter().any(|i| matches!(i, TsInsn::FCmp { kind: 0, .. })));
    assert!(ts.insns.iter().any(|i| matches!(i, TsInsn::FNeg { .. })));
    assert!(ts.insns.iter().any(|i| matches!(i, TsInsn::FStore { sig: 0, .. })));
    assert_eq!(&*ts.writes, &[0]);
    // The integral operand's conversion lands in a scratch register.
    assert_eq!(ts.num_regs, 9);

    let bitand = CompiledBlock {
        instructions: vec![
            Insn::LoadSignalSigned(0, 0),
            Insn::LoadConst(1, Box::new(Value::from_u64(1, 8))),
            Insn::BitAnd(2, 0, 1),
            Insn::BlockingAssign(1, 2, 8),
        ],
        num_regs: 3,
        has_fallback: false,
        nba_dup_targets: false,
        foreach_slots: 0,
        static_locals: Box::new([]),
    };
    assert!(
        lower_two_state(&bitand, &[64, 8], &[false, false], &[true, false], &HashMap::default())
            .is_none()
    );
}
