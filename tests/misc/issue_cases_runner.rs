//! The reporters' own test cases from GitHub issues #17/#22/#23/#24/#25,
//! run verbatim as regressions (they were previously verified by hand only).
//! Plus two formerly-ORPHANED .sv testcases under tests/ that no cargo suite
//! ever executed: fork_wait_deadlock.sv (passing) and
//! dpi/force_release_compliance.sv (ratcheted — see its test).

use xezim::simulate;

fn outputs(src: &str, max_time: u64) -> Vec<String> {
    let sim = simulate(src, max_time).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn issue_17_dynamic_array_of_mailboxes() {
    let msgs = outputs(include_str!("../issue_cases/dyn.arr.of.mbox.sv"), 100_000);
    let data_lines = msgs.iter().filter(|m| m.starts_with("Data from")).count();
    assert_eq!(data_lines, 80, "all 5x16 mailbox entries must round-trip");
    assert!(
        !msgs.iter().any(|m| m.contains("[x]")),
        "no unbound foreach index may appear"
    );
}

#[test]
fn issue_17_mailbox_in_interface() {
    let msgs = outputs(
        include_str!("../issue_cases/mbox_in_interface.sv"),
        2_000_000,
    );
    let received = msgs.iter().filter(|m| m.contains("Received")).count();
    // 1000 post-reset cycles: sender0 every 3, sender1 every 5.
    assert_eq!(received, 533, "1000/3 + 1000/5 sender puts must arrive");
}

#[test]
fn issue_22_final_blocks() {
    let msgs = outputs(
        include_str!("../issue_cases/final.blocks.test.case.sv"),
        100_000,
    );
    assert!(msgs.iter().any(|m| m.contains("TEST PASSED")), "{:?}", msgs);
    let finals = msgs.iter().filter(|m| m.contains("inal block")).count();
    assert!(finals >= 4, "all four final blocks must run: {:?}", msgs);
}

#[test]
fn issue_23_string_methods() {
    let msgs = outputs(
        include_str!("../issue_cases/string.compliance.tests.sv"),
        100_000,
    );
    assert!(msgs.iter().any(|m| m.contains("TEST PASSED")), "{:?}", msgs);
}

#[test]
fn issue_24_swrite_sformat() {
    let msgs = outputs(
        include_str!("../issue_cases/data.to.string.fmt.sv"),
        100_000,
    );
    assert!(msgs.iter().any(|m| m.contains("TEST PASSED")), "{:?}", msgs);
}

#[test]
fn issue_25_format_specifiers() {
    let msgs = outputs(include_str!("../issue_cases/fmt.specifiers.sv"), 100_000);
    let pass = msgs.iter().filter(|m| m.starts_with("[PASS]")).count();
    let fail = msgs.iter().filter(|m| m.starts_with("[ERROR]")).count();
    assert_eq!(pass, 42, "passing-check count changed: {:?}", msgs);
    assert_eq!(fail, 0, "all format specifier checks should pass");
}

#[test]
fn orphan_fork_wait_deadlock() {
    let msgs = outputs(include_str!("../fork_wait_deadlock.sv"), 100_000);
    assert!(
        msgs.iter()
            .any(|m| m.contains("PASS: fork-local variable sharing works")),
        "{:?}",
        msgs
    );
}

#[test]
fn fork_child_blocking_live_share() {
    // The UVM sequencer watchdog (`m_safe_select_item`) writes a task-local
    // automatic from a `fork … join_none` child that then blocks forever on
    // `await()`, while the parent parks on `wait(select_process != null)`. A
    // merge-on-child-completion model can never deliver the value (the child
    // never completes) — the write must be LIVE-shared with the suspended
    // parent. This regression compiles that exact child-blocks-forever idiom.
    let msgs = outputs(include_str!("../fork_child_blocking_share.sv"), 100_000);
    assert!(
        msgs.iter()
            .any(|m| m.contains("PASS: fork-child live-shared write wakes a parked wait")),
        "{:?}",
        msgs
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:?}", msgs);
}

#[test]
fn fork_child_merge_wake() {
    // A fork...join_none child's write to the parent's task-local automatic
    // reaches the suspended parent through the child->parent frame merge, and
    // must wake the parked level-sensitive `wait` (§9.4.2) — inside a clock
    // edge's cascade, before that edge's NBA region (reference: seen=0,1).
    let msgs = outputs(include_str!("../fork_child_merge_wake.sv"), 100_000);
    assert!(
        msgs.iter().any(|m| m.contains("PASS result=1 seen=0,1")),
        "{:?}",
        msgs
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:?}", msgs);
}

#[test]
fn orphan_force_release_compliance_ratchet() {
    let msgs = outputs(include_str!("../dpi/force_release_compliance.sv"), 100_000);
    let fails = msgs.iter().filter(|m| m.starts_with("FAIL")).count();
    assert_eq!(
        fails,
        0,
        "force/release known-gap count changed — new regression or a fixed \
         gap (lower the count): {:?}",
        msgs.iter()
            .filter(|m| m.starts_with("FAIL"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn issue_21_timescale_handling() {
    // §3.14.3 precision quantization + per-module directive scales.
    let msgs = outputs(
        include_str!("../issue_cases/timescale.handling.sv"),
        1_000_000,
    );
    assert!(msgs.iter().any(|m| m.contains("TEST PASSED")), "{:?}", msgs);
}

#[test]
fn issue_18_type_parameters() {
    // §6.20.3 type params: structs, arrays, class handles.
    let msgs = outputs(
        include_str!("../issue_cases/type-parameter-compliance.sv"),
        100_000,
    );
    assert!(msgs.iter().any(|m| m.contains("TEST PASSED")), "{:?}", msgs);
}

#[test]
fn issue_28_constraint_foreach() {
    // §18.5.7 foreach constraint bodies beyond `inside`.
    let msgs = outputs(
        include_str!("../issue_cases/constraint.foreach.sv"),
        100_000,
    );
    assert!(msgs.iter().any(|m| m.contains("TEST_PASS")), "{:?}", msgs);
}

#[test]
fn issue_29_constraint_typecast() {
    // §18.3/§6.24.1/§11.6.1 casts inside constraint expressions.
    let msgs = outputs(
        include_str!("../issue_cases/constraint.typecast.sv"),
        100_000,
    );
    assert!(msgs.iter().any(|m| m.contains("TEST_PASS")), "{:?}", msgs);
}

#[test]
fn issue_26_static_init_sysfuncs() {
    // §6.21/§10.5 sim-time syscall inits + §20.6 type operands
    // ($size(logic [7:0])). The test reads plusargs, so it needs the
    // args-aware entry point.
    let src = include_str!("../issue_cases/static.init.sysfuncs.sv").to_string();
    let plusargs = vec!["TEST_MODE".to_string(), "SEED_VAL=42".to_string()];
    let sim = xezim::simulate_multi(
        &[src],
        100_000,
        None,
        &[],
        &[],
        None,
        false,
        None,
        None,
        &[],
        &plusargs,
        None,
        &[],
        0,
        u64::MAX,
        None,
        &[],
        None,
        None,
        None,
        None,
        false,
    )
    .expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert!(msgs.iter().any(|m| m.contains("TEST_PASS")), "{:?}", msgs);
}

/// Issue #233: the reporter's parenless-call matrix (enum methods on locals,
/// foreach keys and class members; free, package and interface functions;
/// string and queue built-ins), run verbatim.
#[test]
fn issue_233_parenless_calls() {
    let msgs = outputs(include_str!("../issue_cases/parenless.calls.sv"), 100_000);
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// Issue #246: the reporter's randomize()-over-struct-fields MWE, run
/// verbatim — member dist/inside/relational/equality targets, part-selects,
/// nested members, unpacked members, `unique` on a 2-D array, the handle vs
/// method storage views, and the nested rand-handle solve that used to spin
/// for minutes (it must finish well inside the run).
#[test]
fn issue_246_struct_rand_fields() {
    let start = std::time::Instant::now();
    let msgs = outputs(
        include_str!("../issue_cases/struct.rand.fields.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(60),
        "took {:?}",
        start.elapsed()
    );
}

/// The randomize() width-overflow family and dist obedience MWE, run
/// verbatim: `==` / `!=` forcing a value wider than its rand variable, a
/// >64-bit rand struct with member-sum constraints, and the dist-frequency
/// and width-boundary guards around them. `tests/classes/rand_width_overflow.rs`
/// restates each section as its own test.
#[test]
fn rand_width_overflow_and_dist_mwe() {
    let msgs = outputs(include_str!("../issue_cases/rand.width.dist.sv"), 100_000);
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// Issue #262: $fscanf %c must match exactly one character (§21.3.4.3) —
/// no whitespace skipping for %c or literal-only formats, newlines kept
/// across repeated %c, all 256 byte values round-tripping through
/// $fwrite/$fscanf %c, task-form $fscanf converting, and C-stdio pushback
/// semantics ($ftell subtracts, $fread drains, $fseek/$rewind discard).
#[test]
fn issue_262_fscanf_percent_c() {
    let msgs = outputs(include_str!("../issue_cases/fscanf_262.sv"), 100_000);
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// Issue #312: `foreach` over an associative array declared through a package
/// typedef of unpacked-struct elements, run verbatim (§12.7.3, §7.8).
#[test]
fn issue_312_foreach_typedef_assoc_of_structs() {
    let msgs = outputs(
        include_str!("../issue_cases/foreach_aa_typedef_312.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// Issue #313: a static task calling another static task of its class by bare
/// name must block like any task call, so `mailbox.get()` waits for the
/// puts at 10 and 20 (§8.10, §13.3, §15.4), run verbatim.
#[test]
fn issue_313_static_task_calls_block() {
    let msgs = outputs(
        include_str!("../issue_cases/static_task_blocking_313.sv"),
        100_000,
    );
    assert_eq!(
        msgs.iter()
            .filter(|m| m.starts_with("[t=") || m.starts_with("TEST"))
            .cloned()
            .collect::<Vec<_>>(),
        [
            "[t=10] execute_phase(42)",
            "[t=20] execute_phase(43)",
            "[t=20] phase runner finished",
            "TEST PASSED",
        ],
        "{:#?}",
        msgs
    );
}

/// Issue #316: an unpacked dimension sized by a class-scoped localparam
/// (`a[2 * model_c::BEATS]`) gets all 146 elements (§8.23, §7.4.2), run
/// verbatim.
#[test]
fn issue_316_class_scoped_dimension() {
    let msgs = outputs(
        include_str!("../issue_cases/class_scoped_dimension_316.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.contains("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "PASS"), "{:#?}", msgs);
}

/// Issue #317: `@(cb iff cb.sig ...)` judges its guard on the clockvars
/// sampled at that clocking event, so the monitor wakes at 25 on the first
/// beat (§14.13), run verbatim.
#[test]
fn issue_317_clocking_iff_sees_this_edge() {
    let msgs = outputs(
        include_str!("../issue_cases/clocking_iff_sample_317.sv"),
        100_000,
    );
    assert!(
        msgs.iter()
            .any(|m| m == "[25] woke: cb.cs_n=0 cb.data=0xf000"),
        "{:#?}",
        msgs
    );
    assert!(msgs.iter().any(|m| m == "PASS"), "{:#?}", msgs);
}

/// Issue #1241: a clocking block input bound to an EXPRESSION
/// (`input sum = a + 1;`) samples X instead of the expression's value
/// (IEEE 1800-2023 §14.5, §14.13). Arithmetic, concatenation, part-select,
/// signed arithmetic, conditional and constant defaults must all sample their
/// values at the clocking edge. Matched byte-for-byte against the reference
/// simulator.
#[test]
fn issue_1241_clocking_input_expression() {
    let msgs = outputs(
        include_str!("../issue_cases/clocking_input_expr_1241.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.contains("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "PASS"), "{:#?}", msgs);
    assert!(
        msgs.iter().any(|m| m.contains("sum=4")
            && m.contains("cat=")
            && m.contains("sx=5")
            && m.contains("mux=10")
            && m.contains("ci=42")),
        "{:#?}",
        msgs
    );
}

/// Issue #312 follow-up (reporter's survey, 41 cases): `foreach` and the
/// collection methods over typedef'd associative arrays, dynamic arrays and
/// queues at package, module, class, interface and block scope, every case
/// in its own top module, run verbatim. The reference passes all 41.
#[test]
fn issue_312_survey_multi_module() {
    let msgs = outputs(
        include_str!("../issue_cases/foreach_typedef_312_multi_module.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// The same 41-case survey with every case in one module, run verbatim. The
/// reference passes all 41.
#[test]
fn issue_312_survey_single_module() {
    let msgs = outputs(
        include_str!("../issue_cases/foreach_typedef_312_single_module.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// Issue #388 follow-up (reporter's survey)
#[test]
fn issue_388_unpacked_arr_in_params() {
    let msgs = outputs(
        include_str!("../issue_cases/unpacked_arr_in_params_388.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// Issue #390: a queue-of-structs element pushed as a function's struct
/// return (`q.push_back(make(...))`) keeps its string members when the queue
/// is passed to a function, copied to another queue, or iterated with
/// foreach (§7.10.2.2, §13.4.1). One integrated MWE: the issue's shape plus
/// the foreach-formal, queue-copy, multi-element and mixed-sourcing cousins,
/// with working shapes (ref formal, struct var from a call) as controls.
#[test]
fn issue_390_queue_struct_call_elems() {
    let msgs = outputs(
        include_str!("../issue_cases/issue390_queue_struct_call_elems.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// A call is evaluated once even when a deeply nested struct has no leaf
/// layout available (§13.5.1, §7.10.2.2). Expected counts and queue sizes
/// were checked with the reference simulator.
#[test]
fn queue_struct_value_arguments_run_once() {
    let msgs = outputs(
        include_str!("../issue_cases/queue_struct_value_once.sv"),
        100_000,
    );
    let mut rows: Vec<_> = msgs
        .iter()
        .filter(|m| m.starts_with("T|"))
        .cloned()
        .collect();
    rows.sort();
    assert_eq!(
        rows,
        [
            "T|back|1 1",
            "T|conditional|2 2",
            "T|front|1 1",
            "T|insert|1 1",
            "T|method|1 2",
            "T|parenthesized|2 2",
        ],
        "{msgs:#?}",
    );
}

/// A full-word first concatenation part is copied without a shift by 64
/// (§11.4.12). Adjacent widths, nesting and multi-part forms preserve both
/// value and X/Z planes. Expected rows match the reference simulator.
#[test]
fn full_word_concatenation_preserves_value_and_xz_planes() {
    let out = outputs(
        include_str!("../issue_cases/narrow_concat_boundaries.sv"),
        1000,
    );
    let mut rows: Vec<_> = out.into_iter().filter(|m| m.starts_with("T|")).collect();
    rows.sort();
    assert_eq!(
        rows,
        [
            "T|boundaries|x123456789abcdef 10123456789abcdez x123456789abcdezx123456789abcdez",
            "T|known_boundaries|7123456789abcdef 10123456789abcdef fedcba9876543210fedcba9876543210",
            "T|known|fedcba9876543210 fedcba9876543210 fedcba9876543210 fedcba9876543210 fedcba9876543210",
            "T|unknown|x123456789abcdez x123456789abcdez x123456789abcdez x123456789abcdez x123456789abcdez",
        ]
    );
}

/// Issue #391: appending one-character string casts — out = {out, string'(c)}
/// — padded every character with 127 NUL bytes once the function tiered up
/// to bytecode ("HELLO" came back with len 513 = 1 + 4*128). The cast now
/// converts to a string value (§6.16) and the concat takes the §11.4.12
/// string path; bare and prepended casts are covered as cousins.
#[test]
fn issue_391_string_cast_concat_padding() {
    let msgs = outputs(
        include_str!("../issue_cases/issue391_string_cast_concat.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

#[test]
fn issue_427_non_static_vif_elem_null() {
    let msgs = outputs(
        include_str!("../issue_cases/non_static_vif_elem_null_427.sv"),
        100_000,
    );
    assert!(msgs.iter().any(|m| m.contains("TEST_PASS")), "{:?}", msgs);
}

/// A static virtual-interface member reached through a TYPEDEF ALIAS of its
/// class never resolved. A static property belongs to the class, not to the
/// spelling used to reach it, so after `typedef box_c box_t;` `box_t::svif` is
/// the very same cell as `box_c::svif` — but the vif paths keyed class-scope
/// cells by the source name, so an alias forked a second cell: writing through
/// the alias landed where no real-class read looked, and reading through the
/// alias consulted a cell no write had filled. Both directions read as an
/// unbound vif.
#[test]
fn issue_430_static_vif_typedef_alias() {
    let msgs = outputs(
        include_str!("../issue_cases/static_vif_typedef_alias_430.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

// ---------------------------------------------------------------------------
// Static virtual-interface cells for qualified receivers (§8.9/§25.10/§26.3).
//
// A static property has ONE binding cell, keyed to its class (or
// specialization) at handle 0 and held in `static_vif_bindings`. A class-scope
// read resolved only through the per-object `virtual_iface_bindings` table,
// which cannot hold a static cell, and the chain rewriter's entry gate never
// consulted the static map at all — so a design whose only bound vifs are class
// statics was rejected before its chain could be walked. Both the package
// qualifier and the `#(spec)` qualifier then had no way to name the class.
// Rename these to issueNNN_* once the GitHub numbers are assigned.
// ---------------------------------------------------------------------------

/// A static virtual-interface member read as a VALUE yielded a placeholder, not
/// the bound interface handle. Member access through it worked
/// (`S::sa.count` read the right interface), but `==`/`!=` and use as an actual
/// argument did not see the binding: two statics bound to two different
/// interfaces always compared EQUAL, and a static never compared equal to the
/// interface it was bound to. A class-scope read reaches the comparison
/// classifier as `Ident([Holder]).sa`, and `eval_ident_handle` cannot name a
/// class at all, so the operand classified as unclassifiable and fell through
/// to value semantics.
#[test]
fn issue_428_static_vif_handle_value() {
    let msgs = outputs(
        include_str!("../issue_cases/static_vif_handle_value_428.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// A BARE read of a static virtual-interface member reported null while bound.
/// Inside an instance method the bare name was looked up only in the per-object
/// table, which cannot hold a static cell; inside a STATIC method there is no
/// object at all, so the operand fell out of the classifier entirely; and
/// `this.svif` parses as `MemberAccess { expr: This, .. }`, which neither the
/// one-segment ident arm nor `chain_handle` (Ident chains only) could name.
/// Member access through the same static was always correct, which is why only
/// the scalar/null reads failed.
#[test]
fn issue_432_static_vif_instance_method() {
    let msgs = outputs(
        include_str!("../issue_cases/static_vif_instance_method_432.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// #431: a static virtual-interface member of a PARAMETERIZED class never
/// resolved through the specialization `C#(T)::svif`. Write and read agreed on
/// the key (`a_pm_c#(int)::svif`), yet the qualified member read came back 0
/// while the same class bound through a static method read back correctly
/// through the very same spelling. `vif_prop_target` resolved a class-scope read
/// (handle 0) only through the per-object table, and `vif_rebase_expr`'s entry
/// gate tested `iface_alias_possible`, `virtual_iface_bindings` and
/// `vif_tokens_stored` but never `static_vif_bindings`. Per-specialization cells
/// (§8.26) must stay distinct, so the fix may not collapse the spec key.
#[test]
fn static_vif_param_class_431() {
    let msgs = outputs(
        include_str!("../issue_cases/static_vif_param_class_431.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// #431, the reporter's own case. A parameterized class keeps one static cell
/// per specialization (§8.26) and the write side files the binding under the
/// canonical spec key `C#(T)::p`; the class-scope reads went through `vif_slot`,
/// which canonicalises via `vif_class_of_scope_name` and DISCARDS the signature,
/// so they asked for `C::p` and read a bound static as null. The member-read
/// path does resolve the spec, which is why a member read could succeed while
/// `== null` on the same static still reported unbound — the comparison
/// classifier and the member read disagreed about which cell a static occupies.
/// Bare reads inside a static method are the other half: with no `this`, the
/// name resolves through the executing class context, which must carry the
/// specialization the call was made on. E is the check that stops the fix
/// collapsing the two specialization cells into one.
#[test]
fn static_vif_param_null_bare_431() {
    let msgs = outputs(
        include_str!("../issue_cases/static_vif_param_null_bare_431.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// #433: a frame-local virtual interface failed to shadow the class static of
/// the same name. A static property has one cell, keyed to the declaring class
/// at handle 0, and a bare vif name inside a method resolved against it on
/// BOTH sides without ever asking the executing frame (§6.21/§8.4). The read
/// side fell back to the class cell, so A's never-assigned local read the
/// bound static; the write side resolved a static method's missing `this` to
/// handle 0 and CLEARED that cell, so a declaration's synthesised initializer
/// assignment (`virtual counter_if svif = null;`) destroyed the binding for
/// every later reader — which is why D, a method with no local at all, failed.
/// The controls keep the fix honest: C and D must still reach the class
/// static, so neither guard may widen to "a bare name never reaches a static".
#[test]
fn static_vif_local_shadow_433() {
    let msgs = outputs(
        include_str!("../issue_cases/static_vif_local_shadow_433.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// #1050: the reporter's sweep of nonblocking-assignment shapes, simulated
/// once and checked per topic below. Each test compares the `SHAPE` lines of
/// its shapes with the reference simulator's transcript of the same file;
/// a failed self-check prints a `FAIL: sNN` line, which never matches.
const NBA_SHAPES_1050_REF: &[&str] = &[
    r#"SHAPE s01: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s02: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s03: vld=1 wr=1 addr=000000ba0b tag=1 sz=1 len=03 attr=1 mode=10 hold=1"#,
    r#"SHAPE s04: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s05: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s06: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s07: vec=c00000303792002 bit59=1"#,
    r#"SHAPE s08: vec=c00000303792002 bits33_30=1100"#,
    r#"SHAPE s09: hdr.vld=1 hdr.tag=5 addr=000000face"#,
    r#"SHAPE s10: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s11: vld=1 addr=0000000ff1 len=07"#,
    r#"SHAPE s12[0]: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s12[1]: vld=0 wr=1 addr=000000ba0b tag=1 sz=1 len=03 attr=1 mode=10 hold=1"#,
    r#"SHAPE s13: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s13: a_vld_events=5"#,
    r#"SHAPE s14: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s15: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s16: bus_b.vld=1 data=d00df00d strb=f last=1 b_vld_events=4"#,
    r#"SHAPE s17: uni=deadbeef w=deadbeef want=deadbeef"#,
    r#"SHAPE s18: n3=de000000face hdr2.vld=1 hdr2.tag=6"#,
    r#"SHAPE s19: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s20: v20=c00000303792002 want=c00000303792002"#,
    r#"SHAPE s21: v21=c00000303792002 want=c00000303792002"#,
    r#"SHAPE s22: v22=c00000303792002 want=c00000303792002"#,
    r#"SHAPE s23: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s24: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s25: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s26: vld=0 wr=0 addr=0000000000 tag=0 sz=0 len=00 attr=0 mode=00 hold=0"#,
    r#"SHAPE s27: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=11 attr=0 mode=01 hold=0"#,
    r#"SHAPE s28: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s29: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s30: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s31: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s32: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s33: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s34: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s35: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s36: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s37: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s38: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s39: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s40: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s41: hdl2.vec=deadbeefcafef00d want=deadbeefcafef00d"#,
    r#"SHAPE s42: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s43: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s44: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s45: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s46: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s47: wh.w32=ffffffff want=ffffffff"#,
    r#"SHAPE s48: wh.w33=1ffffffff want=1ffffffff"#,
    r#"SHAPE s49: wh.w64=0123456789abcdef want=0123456789abcdef"#,
    r#"SHAPE s50: wh.r=-1.500000 want=-1.500000"#,
    r#"SHAPE s51: wh.w64=0123456789abcdef wh.r=-1.500000 want=0123456789abcdef -1.500000"#,
    r#"SHAPE s52: wh.r=-1.500000 want=-1.500000"#,
    r#"SHAPE s53: static_holder::sv=0123456789abcdef want=0123456789abcdef"#,
    r#"SHAPE s54: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s61: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s55: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s56: dh.bp=c00000303792002 want=c00000303792002"#,
    r#"SHAPE s57: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s58: ci.bus_a=c00000303792002 ci.drv.bus_a=c00000303792002 want=c00000303792002"#,
    r#"SHAPE s59: vld=1 wr=1 addr=000000c0de tag=2 sz=2 len=00 attr=0 mode=01 hold=0"#,
    r#"SHAPE s60: static_holder::sp=c00000303792002 sp.vld=1 sp.wr=1 want=c00000303792002 1 1"#,
];

/// The `SHAPE`/`FAIL` lines of shapes `ids`: (simulated, reference).
fn nba_shapes_1050(ids: &[&str]) -> (Vec<String>, Vec<String>) {
    static OUT: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let msgs = OUT.get_or_init(|| {
        outputs(
            include_str!("../issue_cases/nba_struct_shapes_1050.sv"),
            100_000,
        )
    });
    let picked = |l: &str| {
        l.strip_prefix("SHAPE ")
            .or_else(|| l.strip_prefix("FAIL: "))
            .map(|r| {
                r.split(|c: char| !c.is_ascii_alphanumeric())
                    .next()
                    .unwrap_or("")
            })
            .is_some_and(|id| ids.contains(&id))
    };
    let got = msgs.iter().filter(|l| picked(l)).cloned().collect();
    let want = NBA_SHAPES_1050_REF
        .iter()
        .filter(|l| picked(l))
        .map(|l| l.to_string())
        .collect();
    (got, want)
}

/// §4.6 b), §10.4.2: nonblocking updates to one variable commit in the order
/// they were scheduled, so a whole-variable update after a partial one (a
/// member, a bit- or part-select, a concatenation piece) wins in every scope
/// and statement context; the reverse order keeps the partial (#1050).
#[test]
fn nba_partial_then_whole_shapes_1050() {
    let ids = [
        "s01", "s02", "s03", "s04", "s05", "s06", "s07", "s08", "s09", "s10", "s11", "s12", "s13",
        "s14", "s15", "s16", "s17", "s18", "s19", "s20", "s21", "s22", "s23", "s24", "s26", "s27",
        "s28", "s29", "s30", "s31", "s32", "s33", "s34", "s35", "s36", "s37", "s38", "s39", "s44",
        "s45", "s46",
    ];
    let (got, want) = nba_shapes_1050(&ids);
    assert_eq!(got, want);
}

/// §10.4.2, §8.5: a nonblocking update of a class property is sized by the
/// property's declared type — through a handle, `this`, `super` or the class
/// name, wider than 32 bits or `real` — and lands in the property, not in a
/// module signal of the same name (#1050).
#[test]
fn class_property_nba_shapes_1050() {
    let ids = [
        "s25", "s40", "s41", "s42", "s43", "s47", "s48", "s49", "s50", "s51", "s52", "s53", "s54",
        "s55", "s56", "s57", "s61",
    ];
    let (got, want) = nba_shapes_1050(&ids);
    assert_eq!(got, want);
}

/// §25.5: a reference through a modport of an interface instance
/// (`ci.drv.bus_a`) names the instance's own variable, for a blocking write
/// and for nonblocking updates (#1050).
#[test]
fn modport_qualified_reference_shapes_1050() {
    let (got, want) = nba_shapes_1050(&["s58", "s59"]);
    assert_eq!(got, want);
}

/// §8.9, §7.2.1: a member of a packed-struct static class property reads the
/// static cell the whole property is written to (#1050).
#[test]
fn static_packed_member_read_shapes_1050() {
    let (got, want) = nba_shapes_1050(&["s60"]);
    assert_eq!(got, want);
}

/// Issue #1177: a class property whose width comes from a package or module
/// parameter (64 bits), read in `%` / `/` / `>>` expressions assigned to a
/// NARROWER variable. The operands must take the width of the widest (64
/// bits) BEFORE the operation, and the result cut down only afterwards
/// (IEEE 1800-2017 §11.6.1, §11.8.2) — not truncated up front. Each compiled
/// method holds a loop that never runs, and the run drives each call 1100
/// times to exercise the bytecode tier. Expected values verified
/// byte-for-byte against the reference simulator.
#[test]
fn issue_1177_parameterized_property_width() {
    let msgs = outputs(
        include_str!("../issue_cases/width_parameterized_property_1177.sv"),
        1_000_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST PASSED"), "{:#?}", msgs);
}

/// Issue #1177 cousin sweep: the same parameter-width-vs-narrower-target
/// shape across `%` (odd and power-of-two divisors, function and variable
/// divisors), `/`, `<<`, `>>`, `>>>`, `**`, right-hand-side operands, nested
/// `%`+`>>`, and module-parameter vs literal-width controls. Expected values
/// verified byte-for-byte against the reference simulator.
#[test]
fn issue_1177_parameterized_property_width_cousins() {
    let msgs = outputs(
        include_str!("../issue_cases/width_parameterized_property_1177_cousins.sv"),
        1_000_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST PASSED"), "{:#?}", msgs);
}

/// Issue #1178: a package type sized by a parameter IMPORTED from another
/// package (`import widths::*` and `import widths::AW; import widths::BW;`)
/// must take the full width, not collapse to 1 bit (IEEE 1800-2017 §26.3).
/// Covers vectors, packed structs, packed unions, unpacked structs, package
/// variables, class-body typedefs and their associated arrays, and direct
/// `widths::AW` scoped references — `$bits` and stored values alike.
#[test]
fn issue_1178_package_import_width_typedef() {
    let msgs = outputs(
        include_str!("../issue_cases/package_import_width_typedef_1178.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST PASSED"), "{:#?}", msgs);
}

/// Issue #1178 cousin sweep: the same imported-parameter-typed shapes with
/// DEEPER nesting — a packed struct that itself contains a packed struct
/// typedef, package variables of nested type, `$bits` on the nested types —
/// plus imported-parameter keys referenced through a 3-segment scoped clause
/// like `$bits(user_mix::holder::key_t)` (the reported break that parses as
/// a multi-segment HierarchicalIdentifier). Expected values verified
/// byte-for-byte against the reference simulator.
#[test]
fn issue_1178_package_import_width_typedef_cousins() {
    let msgs = outputs(
        include_str!("../issue_cases/package_import_width_typedef_1178_cousins.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST PASSED"), "{:#?}", msgs);
}

/// The reporter's associative-array part-select sweep, run verbatim: writing a
/// slice of an ABSENT associative element must create that element (§7.8.6),
/// and the five defects that made it fail are pinned here together.
///
/// 1. A same-name collection local/formal in a class silently DROPPED the
///    write: the same-name/hiding guard consulted only the scalar local stack,
///    never the dynamic rename frames, so a local `em_t other;` in a class with
///    a same-named property looked like a hidden packed-property write and
///    matched no write arm (§8.4).
/// 2. An absent element of a 4-state element type was 0-filled instead of
///    X-filled: a typedef of a packed aggregate was recorded as a class-handle
///    element, so the array read as a handle collection and the missing element
///    took the null-handle `0` rather than the element type's `'x` default
///    (§6.19, §7.8.6). 2-state elements must still 0-fill.
/// 3. A select PAST the key into a multi-dimensional packed element
///    (`pretzel[1][1][3:2] = v`) was dropped entirely: only one level after the
///    key was peeled, so every index was not folded against its own declared
///    packed dimension (§7.4.1).
/// 4. The same shape on a NON-ZERO-BASED element (`typedef bit [7:4]`) wrote
///    the wrong bits: labels were not normalized against the declared range
///    (§7.4.1).
/// 5. A nonblocking part-select creating a new element of a SUBROUTINE-LOCAL
///    associative array was lost: the deferred update restored the frame's
///    `this`/class context but not its dynamic collection rename, so it
///    committed after the declaring frame was gone (§10.4).
///
/// `tests/collections/assoc_part_select_create.rs` restates each shape as its
/// own focused test.
#[test]
fn assoc_part_select_create_mwe_1907() {
    let msgs = outputs(
        include_str!("../issue_cases/assoc_part_select_1907.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// Issue #1940: an array of instances hands a 2-D port actual to every
/// element instead of the one slice that belongs to it (§23.3.2, §23.3.3.5),
/// through two independent defects. The shape scans behind the splitter did
/// not resolve a TypeReference, so every typedef-declared shape looked
/// shapeless: a packed dimension list inherited through a typedef
/// (`goop_t [0:3][0:3]`, `slab_t`, `flat_t` with the dims inside the typedef,
/// enum and struct bases, unpacked dims from `un_arr_t`, a typedef'd row
/// formal `un_row_t`); and a non-ANSI port list (§23.2.2.1) yielded no formal
/// widths at all, so the split was gated off whatever the actual looked like.
/// The reporter's 21-check MWE, run verbatim: the bug banks (packed and
/// unpacked actuals, every instance-range form, parent locals, a 3-D actual),
/// the root-cause isolation banks, the enum/struct/typedef cousin families,
/// and the controls that must keep working — the ANSI + unpacked shape, the
/// explicit `logic [7:0][0:3][0:3]` spelling, a generate loop, single
/// instances, and the $bits/$dimensions geometry (§7.4, #1940).
#[test]
fn issue_1940_instance_array_typedef_shapes() {
    let msgs = outputs(
        include_str!("../issue_cases/instance_array_typedef_shapes_1940.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{:#?}", msgs);
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{:#?}", msgs);
}

/// Issues #1991 (follow-ups to #1920 retrogressions): the consolidated
/// assertion-scope / `$assertcontrol`-identity / predicate-side-effects MWE,
/// run verbatim. The SV side is stimulus-only — it never reads back its own
/// stdout — and emits the assertion reports themselves plus one `STIM` line
/// and one `STATE name=value` line per observable counter at #100; the
/// checks below are the Rust twin of the issue's run.bash log parser. Every
/// report line (`   Time: N  Scope: S`) is canonicalised exactly like the
/// awk in run.bash (trim; drop a leading `worklib.` / `$unit_0x<hex>::`;
/// `::` to `.`; drop a trailing `.__assert_N` / `.__assume_N` /
/// `.__cover_N`), then counted per scope, per time window and per prefix:
/// the compiled-call-site banks (A*), the always_* callees (F*), the
/// $assertcontrol windows (CTL01-09), the fork-after-deferred cousins
/// (FD_*), the #1954 predicate-runs-once counters (DE*), the #1955
/// writing-predicate-while-off counters (WO*), the exotic callee shapes
/// (X*), the bind scopes (B*) and the inliner boundary (I*), with every
/// wrong-scope signature the unfixed build produced forbidden.
#[test]
fn issue_1991_assert_scope_followups() {
    let msgs = outputs(
        include_str!("../issue_cases/assert_scope_followups_1991.sv"),
        100_000,
    );

    fn canon(mut s: &str) -> String {
        s = s.trim();
        s = s.strip_prefix("worklib.").unwrap_or(s);
        if let Some(rest) = s.strip_prefix("$unit_0x") {
            if let Some((hex, tail)) = rest.split_once("::") {
                if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    s = tail;
                }
            }
        }
        let mut s = s.replace("::", ".");
        for suf in [".__assert_", ".__assume_", ".__cover_"] {
            if let Some(p) = s.rfind(suf) {
                if s.len() > p + suf.len()
                    && s[p + suf.len()..].bytes().all(|b| b.is_ascii_digit())
                {
                    s.truncate(p);
                    break;
                }
            }
        }
        s
    }

    // (time, canonical scope) per assertion report — run.bash's awk twin.
    let reports: Vec<(i64, String)> = msgs
        .iter()
        .filter_map(|m| {
            let p = m.find("Scope: ")?;
            let t = m
                .find("Time: ")
                .and_then(|t| m[t + 6..].split(|c: char| !c.is_ascii_digit()).next())
                .and_then(|d| d.parse::<i64>().ok())
                .unwrap_or(-1);
            Some((t, canon(&m[p + 7..])))
        })
        .collect();

    fn state_val<'a>(msgs: &'a [String], name: &str) -> Option<&'a str> {
        let pref = format!("STATE {name}=");
        msgs.iter()
            .rev()
            .find(|m| m.starts_with(&pref))
            .map(|m| &m[pref.len()..])
    }

    let mut bad: Vec<String> = Vec::new();
    macro_rules! eq {
        ($what:expr, $want:expr, $got:expr) => {{
            let (w, g) = ($want, $got);
            if w != g {
                bad.push(format!("{}: expected {}, got {}", $what, w, g));
            }
        }};
    }

    // ---- stimulus actually ran --------------------------------------------
    if !msgs.iter().any(|m| m.starts_with("DONE")) {
        bad.push("simulation did not reach DONE".to_string());
    }
    let stim = msgs
        .iter()
        .rev()
        .find(|m| m.starts_with("STIM "))
        .map(String::as_str)
        .unwrap_or("");
    eq!(
        "stimulus did not complete as expected",
        "STIM s=20 edge_count=6 as=50 aen=1",
        stim
    );

    let count_of = |s: &str| reports.iter().filter(|(_, sc)| sc == s).count();
    let count_prefix = |p: &str| reports.iter().filter(|(_, sc)| sc.starts_with(p)).count();
    let count_contains = |n: &str| reports.iter().filter(|(_, sc)| sc.contains(n)).count();
    let count_at = |t: i64| reports.iter().filter(|(tt, _)| *tt == t).count();

    // ---- A/K/F/X/7 total: 76 reports (K13 `assert #0` fires on both tools);
    // the raw total also counts the CTL and FD sections, so subtract them. --
    eq!(
        "expected 76 A/K/F/X/7 assertion reports",
        76,
        reports.len() - count_contains(".ctl_c") - count_prefix("top.fd_")
    );

    // ---- per-scope counts (A/K/F groups, exotic X*, bind B*, inliner I*) --
    for (scope, n) in [
        ("top.i0.f_bare", 14),
        ("top.i0.f_assume", 2),
        ("top.i0.f_lbl.mylbl", 2),
        ("top.i0.f_blk.inner", 2),
        ("top.i0.f_blklbl.inner.mylbl", 2),
        ("top.i0.f_two", 4),
        ("top.i0.f_if", 2),
        ("top.i0.f_inner", 2),
        ("top.i0.f_shared", 2),
        ("top.i1.f_shared", 2),
        ("top.m0.deep.f_bare", 2),
        ("cpkg.pkg_fn", 2),
        ("cls.m", 1),
        ("top.if0.c", 1),
        ("cpkg.pkg_inner", 1),
        ("top.i0.k_task", 1),
        ("top.i0.k_error", 1),
        ("top.gh.gb[0].gh_c", 1),
        ("top.gi.gif.gi_c", 1),
        ("top.gc.gcs.gc_c", 1),
        ("top.i0.k_deferred", 1),
        ("top.i0.k_final", 1),
        ("top.ai0.af_bare", 3),
        ("apkg.apkg_fn", 1),
        ("top.aif0.aif_c", 1),
        ("acls.acls_m", 1),
        ("ufn", 2),
        ("top.x02i.ofn", 1),
        ("top.x03i.xt", 1),
        ("top.x04i.xf", 1),
        ("top.x05i.xr", 1),
        ("top.xgb.gxf", 1),
        ("utn", 1),
        ("S.sf", 1),
        ("top.xbi.bf", 1),
        ("top.xbi.bfo", 1),
        ("top.m7.bi2.bf2", 1),
        ("top.xbh.bh_f", 1),
        ("top.xs_i.rp", 2),
        ("top.xs_i.sf2", 1),
        ("top.xs_i.rd", 1),
        ("top.xs_i.rp2", 1),
        ("top", 4),
    ] {
        eq!(format!("scope '{scope}' report count"), n, count_of(scope));
    }

    // ---- wrong-scope signatures must be absent (buggy build only) --------
    for scope in [
        "top.f_bare",
        "top.f_assume",
        "top.f_lbl.mylbl",
        "top.f_blk.inner",
        "top.f_blklbl.inner.mylbl",
        "top.f_two",
        "top.f_if",
        "top.f_inner",
        "top.f_shared",
        "top.pkg_fn",
        "top.cls.m",
        "top.c",
        "top.pkg_inner",
        "top.af_bare",
        "top.apkg_fn",
        "top.aif_c",
        "top.acls.acls_m",
        "top.ufn",
        "top.ofn",
        "top.utn",
        "top.S.sf",
        "top.bf",
        "top.bfo",
        "top.bf2",
        "top.rp",
        "top.sf2",
        "top.xs_i.rr",
        "top.rr",
    ] {
        eq!(
            format!("wrong scope '{scope}' must not appear"),
            0,
            count_of(scope)
        );
    }

    // ---- $assertcontrol identity: reports per scenario time window -------
    for (t, n) in [
        (30, 1),
        (31, 2),
        (32, 1),
        (33, 1),
        (34, 0),
        (35, 1),
        (36, 2),
        (37, 4),
        (38, 1),
    ] {
        eq!(format!("reports at time {t}"), n, count_at(t));
    }

    // ---- fork-after-deferred: reports per variant -------------------------
    for (p, n) in [
        ("top.fd_nothing", 1),
        ("top.fd_display", 1),
        ("top.fd_call", 2),
        ("top.fd_begin", 2),
        ("top.fd_fork", 2),
        ("top.fd_empty", 1),
        ("top.fd_jany", 3),
        ("top.fd_jnone", 2),
    ] {
        eq!(format!("FD prefix '{p}' report count"), n, count_prefix(p));
    }

    // ---- STATE counters: #1954 predicate runs exactly once per evaluation,
    // #1955 writing predicates must not run while off/killed, plus the
    // output-formal write-backs and the CTL09 levels guard. ----------------
    for (name, want) in [
        ("lv_n", "0"),
        ("de_edges", "2"),
        ("de_n", "2"),
        ("de_o_count", "2"),
        ("de_n3", "2"),
        ("an", "2"),
        ("de_n5", "2"),
        ("fe_n", "2"),
        ("dd_n", "2"),
        ("wo_o_count", "0"),
        ("wo_o2_count", "10"),
        ("wo3_n", "0"),
        ("wo4_n", "0"),
        ("wo5_n", "0"),
        ("wo_k_count", "0"),
        ("x02_q", "42"),
        ("x04_q", "44"),
        ("xbi_q", "61"),
        ("xbh_bh_n", "2"),
    ] {
        match state_val(&msgs, name) {
            Some(v) => eq!(format!("STATE {name}"), want, v),
            None => bad.push(format!(
                "STATE {name}: no 'STATE {name}=' line (simulation incomplete?)"
            )),
        }
    }

    assert!(
        bad.is_empty(),
        "#1991 follow-ups MWE regressions ({}):\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// §16.4: verify default reports by assertion label and explicit actions
/// by their message tag. Covers static, generated, bound and procedural
/// assertions, report ownership and action controls.
#[test]
fn issue_1997_deferred_assertion_scheduling() {
    let msgs = outputs(
        include_str!("../issue_cases/deferred_assertion_scheduling_1997.sv"),
        100_000,
    );
    let norm: Vec<&str> = msgs
        .iter()
        .map(|m| {
            m.strip_prefix("** Error: ")
                .or_else(|| m.strip_prefix("** Warning: "))
                .or_else(|| m.strip_prefix("** Info: "))
                .unwrap_or(m)
        })
        .collect();

    // BARE stream: `emit_severity_text_in` records the `   Time: <t>
    //  Scope: <hier>` context line immediately after each severity line,
    // so every default report is that pair; the label is the last
    // component of the scope hierarchy (`tb.g[1].p24` -> `p24`).
    fn bare_label_of<'a>(norm: &'a [&'a str], i: usize) -> Option<&'a str> {
        norm.get(i + 1)?
            .strip_prefix("   Time: ")
            .and_then(|ctx| ctx.split("  Scope: ").nth(1))
            .and_then(|scope| scope.rsplit('.').next())
    }
    let bare: Vec<&str> = (0..norm.len())
        .filter(|&i| norm[i] == "Assertion error.")
        .filter_map(|i| bare_label_of(&norm, i))
        .collect();
    let bare_count = |label: &str| bare.iter().filter(|&&l| l == label).count();
    let act_count =
        |tag: &str| norm.iter().filter(|m| m.starts_with(&format!("{tag} "))).count();

    // Expected default report count for each assertion label.
    const BARE_EXPECTED: &[(&str, usize)] = &[
        ("chk_eq", 1),  // A0 sub-module deferred mismatch
        ("top_eq", 1),  // A0 top-level deferred mismatch
        ("b1", 1),      // B1 deferred (labelled)
        ("p5", 1),      // B2 generate-if deferred
        ("p24", 2),     // B3 generate-for deferred (both iterations)
        ("p1", 1),      // B4 assert final (t=9 failure reported at final)
        ("p2", 1),      // B5 assume #0
        ("p16", 1),     // B6 hierarchical operands
        ("p7", 1),      // B7 function-read variable
        ("p18", 1),     // B8 NBA-driven operand
        ("p17", 1),     // B9 X-valued operand
        ("p23", 1),     // B10 pass-actions stripped; the t=9 failure remains
        ("p36", 1),     // B11 queue-time argument capture
        ("p32", 1),     // B12 stable mismatch at t=20
        ("p29", 2),     // B13 X-init at t=0 and re-failure at t=20
        ("p14", 1),     // B14 interface scope
        ("p15", 1),     // B15 checker scope
        ("c_prop", 1),  // C1 concurrent assert property
        ("c2", 1),      // C2 procedural assert #0 in initial
        ("c3", 1),      // C3 static deferred failing at t=0
        ("e1", 1),      // E1 nested generate in sub-module
        ("e2", 1),      // E2 parameterized module
        ("e6", 2),      // E6 NBA-driven operand (t=0 X, t=15 fail)
        ("e7", 1),      // E7 checker with clock input
        ("e7p", 1),     // E7P concurrent assertion in checker
        ("f2a", 1),     // F2 assign-driven wire
        ("f3", 1),      // F3 vector bit
        ("f4", 2),      // F4 array element (t=0 X, t=9 fail)
        ("f5", 1),      // F5 packed-struct field
        ("f6", 1),      // F6 $onehot
        ("f6b", 1),     // F6B $countones
        ("f6c", 1),     // F6C $isunknown
        ("f7c", 1),     // F7 == against X operand
        ("f8", 1),      // F8 real
        ("f9", 1),      // F9 string
        ("f10", 1),     // F10 let
        ("f11", 1),     // F11 function with default argument
        ("f12", 1),     // F12 function with static local
        ("f13", 1),     // F13 short-circuit && chain
        ("f14", 1),     // F14 inside
        ("f15", 1),     // F15 localparam-derived width
        ("f16a", 1),    // F16A assert #0
        ("f16b", 1),    // F16B assert final
        ("f17", 1),     // F17 generate loop (failing iteration)
        ("f18", 1),     // F18 hierarchical operand
        ("f19", 1),     // F19 ternary operand
        ("g3", 1),      // G3 always_latch
        ("g4", 5),      // G4 always_ff (t=15..55)
        ("g5", 1),      // G5 action-block-only read
        ("h1", 3),      // H1 for loop
        ("h2", 3),      // H2 while loop
        ("h3", 3),      // H3 foreach loop
        ("h4", 3),      // H4 repeat(3)
        ("h5", 3),      // H5 class task in a loop
        ("h6a", 1),     // H6A distinct statement 1
        ("h6b", 1),     // H6B distinct statement 2
        ("h6c", 1),     // H6C distinct statement 3
        ("h7", 4),      // H7 nested for 2x2
        ("h8a", 1),     // H8A separate initial 1
        ("h8b", 1),     // H8B separate initial 2
        ("h8c", 1),     // H8C separate initial 3
        ("l1", 1),      // L1 default disable iff must not disable a deferred assertion
        ("l2", 1),      // L2 checker with default clocking + disable iff
        ("l3", 1),      // L3 bound checker
        ("l4", 2),      // L4 two module instances
        ("l5", 2),      // L5 two interface instances
        ("l6", 2),      // L6 two checker instances
        ("l7", 1),      // L7 generate-for assertion (failing iteration)
        ("l8", 1),      // L8 generate-case (taken branch)
        ("l9", 1),      // L9 module inside generate-for
        ("l10", 1),     // L10 interface inside generate-for
        ("l11", 1),     // L11 checker inside generate-for
        ("l12", 1),     // L12 $assertoff then $asserton
        ("l14", 1),     // L14 default clocking without disable iff
        ("m1", 1),      // M1 enum
        ("m2", 1),      // M2 packed union
        ("m3", 1),      // M3 unpacked-struct field
        ("m5", 1),      // M5 queue size()
        ("m6", 1),      // M6 dynamic-array size()
        ("m7", 1),      // M7 associative-array size()
        ("m8", 1),      // M8 $clog2
        ("m9", 1),      // M9 $signed
        ("m10", 1),     // M10 $unsigned
        ("m11", 1),     // M11 $onehot0
        ("m12", 1),     // M12 $countbits
        ("m13", 1),     // M13 real
        ("m14", 1),     // M14 shortreal
        ("m15", 1),     // M15 realtime
        ("m16", 1),     // M16 array sum()
        ("m17", 1),     // M17 string len()
        ("m18", 1),     // M18 time variable
        ("m19", 1),     // M19 $sformatf
        ("m20", 1),     // M20 $itor
        ("m21", 1),     // M21 $rtoi
        ("m22", 1),     // M22 $sqrt
        ("m23", 1),     // M23 $pow
        ("n1", 12),     // N1 two always_comb + for + case + always_ff + initial
        ("n2", 6),      // N2 mixed always_latch / always @* / always_comb
        ("n3", 2),      // N3 sub-module task called twice from one always_comb
        ("n4", 2),      // N4 parent task from parent's and child's always_comb
        ("n9", 2),      // N9 one always_comb re-executing (t=0 and t=9)
        ("i10", 0),     // I10 final block (no default on either tool)
        ("l13", 0),     // L13 $assertoff without $asserton
        ("l8b", 0),     // L8B untaken generate-case branch
        ("n10", 0),     // N10 fail-then-pass in one slot is superseded
        ("e3", 0),      // E3 bind target never instantiated
        ("e4", 0),      // E4 bind monitor never instantiated
    ];

    // (tag, report count) — one row per ACTION probe (sections I/J/K).
    const ACT_EXPECTED: &[(&str, usize)] = &[
        ("I1", 1),         // I1 $warning severity
        ("I2", 1),         // I2 $info severity
        ("I3", 1),         // I3 $display severity
        ("I4", 2),         // I4 $display + if-nested $error (both tagged I4)
        ("I5", 1),         // I5 fork/join (fork first: nothing queued before the join)
        ("I6", 1),         // I6 function-call expression
        ("I8", 1),         // I8 $sampled in the action
        ("I9B", 1),        // I9B $asserton re-enables
        ("I-TASKCALL", 1), // I7 action = task call
        ("J1", 5),         // J1 disable iff
        ("J2", 5),         // J2 default disable iff
        ("J3", 5),         // J3 assume property
        ("J4", 5),         // J4 |->
        ("J5", 4),         // J5 |=>
        ("J6", 4),         // J6 $past
        ("J7", 5),         // J7 named property
        ("J8", 3),         // J8 ##[1:2]
        ("J9", 5),         // J9 [*2]
        ("J10", 2),        // J10 first_match
        ("J12", 5),        // J12 and
        ("J14", 5),        // J14 X-guard disable iff
        ("J15", 5),        // J15 Z-guard disable iff
        ("J-OFF", 2),      // J-OFF $assertoff silences a sub-instance
        ("I9A", 0),        // I9A suppressed by $assertoff
        ("J11", 0),        // J11 never fails
        ("K1", 1),         // K1 deferred cover pass action
    ];

    let mut bad = Vec::new();
    for &(label, want) in BARE_EXPECTED {
        let got = bare_count(label);
        if got != want {
            bad.push(format!(
                "{label}: expected {want} default report(s), got {got}"
            ));
        }
    }
    for &(tag, want) in ACT_EXPECTED {
        let got = act_count(tag);
        if got != want {
            bad.push(format!("{tag}: expected {want} action report(s), got {got}"));
        }
    }

    // The checker's totals: every default report and every action message
    // accounted for.
    let bare_total: usize = BARE_EXPECTED.iter().map(|&(_, n)| n).sum();
    if bare.len() != bare_total {
        bad.push(format!(
            "total default reports: expected {bare_total}, got {}",
            bare.len()
        ));
    }
    let act_total: usize = ACT_EXPECTED.iter().map(|&(_, n)| n).sum();
    let act_lines = norm
        .iter()
        .filter(|&&m| m != "Assertion error." && !m.starts_with("   Time: "))
        .count();
    if act_lines != act_total {
        bad.push(format!(
            "total action messages: expected {act_total}, got {act_lines}"
        ));
    }

    // …and nothing beyond the tables: apart from the `   Time: …  Scope: …`
    // context lines every severity message carries, each line must be
    // either a default report for a known label or an action message with
    // a known tag.
    for (i, &m) in norm.iter().enumerate() {
        if m.starts_with("   Time: ") {
            continue;
        }
        if m == "Assertion error." {
            match bare_label_of(&norm, i) {
                Some(label) if BARE_EXPECTED.iter().any(|&(l, _)| l == label) => {}
                Some(label) => bad.push(format!("unexpected default-failure label: {label:?}")),
                None => bad.push("default report without a Scope line".to_string()),
            }
            continue;
        }
        if !ACT_EXPECTED.iter().any(|&(t, _)| m.starts_with(&format!("{t} "))) {
            bad.push(format!("unexpected message line: {m:?}"));
        }
    }
    assert!(
        bad.is_empty(),
        "#1997 deferred-assertion master regressions ({}):\n{}",
        bad.len(),
        bad.join("\n")
    );
}


/// #2842/#2852 (+ cousins): an *indexed* read of a package- or class-qualified
/// packed parameter (`p::P[i]`, `p::P[i].f`, `p::P[i][b+:w]`, `C::CP[1].f`, …)
/// must keep its qualifier — the resolver must not strip the prefix to a bare
/// name that then binds to a same-named local, an imported name, another
/// package's item, another module's local, or nothing. Whole-array reads,
/// scalar reads, and the unshadowed controls already worked; the reporters'
/// 282-check matrix pairs every broken shape with its control.
#[test]
fn pkg_qualified_packed_param_2852() {
    let msgs = outputs(
        include_str!("../issue_cases/pkg_qualified_packed_param_2852.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{msgs:?}");
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{msgs:?}");
}

/// #3067 (filed under #2842): inside a class parameterized by TYPE
/// parameters, every width that depends on the parameter must bind to the
/// specialization's argument, not to the parameter's default (or to
/// nothing): property ranges (`logic [$bits(TD)-1:0] last`), method locals,
/// formals, return-type ranges, localparams, $clog2/$bits expressions,
/// part-selects, and the same through inheritance. The case extends the
/// reporter's original classes (Sets 1–2) with width-binding probes (Set 3)
/// and self-checks via the `C` macro, printing TEST_PASS only when every
/// check holds.
#[test]
fn class_type_param_width_3067() {
    let msgs = outputs(
        include_str!("../issue_cases/class_type_param_width_3067.sv"),
        100_000,
    );
    assert!(!msgs.iter().any(|m| m.starts_with("FAIL")), "{msgs:?}");
    assert!(msgs.iter().any(|m| m == "TEST_PASS"), "{msgs:?}");
}

/// IEEE 1800-2023 §§7.4.1, 8.9, 26.3. A package cell and a same-named
/// class static keep their own packed dimensions, including on the first
/// compiled call. Use a child process so tier settings stay local.
#[test]
fn scoped_packed_cells_keep_element_width() {
    let cases = [
        ("pkg_qualified_packed_param_2852.sv", "TEST_PASS"),
        ("packed_calls.sv", "bytes 11 81 56 1182"),
        ("packed_method_formals.sv", "DONE"),
    ];
    check_method_modes(&cases);
}

/// IEEE 1800-2023 §§6.24.2, 7.12.2, 11.4.11, 11.5.1, 23.9, 26.3.
#[test]
fn qualified_selects_and_method_scope() {
    check_method_modes(&[
        ("qualified_selects.sv", "DONE"),
        ("method_scope.sv", "DONE"),
        ("nested_formals.sv", "DONE"),
    ]);
}

fn check_method_modes(cases: &[(&str, &str)]) {
    for &(file, row) in cases {
        for mode in ["0", "1"] {
            let result = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
                .args(["--no-cache", "-s", "top"])
                .arg(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("tests/issue_cases")
                        .join(file),
                )
                .env("XEZIM_COMPILE_METHODS", mode)
                .env("XEZIM_METHOD_TIER", "0")
                .output()
                .expect("run scoped packed select case");
            let text = String::from_utf8_lossy(&result.stdout);
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert!(
                result.status.success()
                    && !text.contains("[error]")
                    && !stderr.contains("[error]")
                    && text.lines().any(|l| l.trim() == row)
                    && !text.contains("FAIL"),
                "{file}, XEZIM_COMPILE_METHODS={mode}: {text}{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }
}
