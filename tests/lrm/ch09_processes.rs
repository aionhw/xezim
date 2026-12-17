//! IEEE 1800-2023 clause 9: processes.

use crate::harness::Order;
use crate::harness::check;

/// Run `src` and require ELABORATION to fail with a message containing
/// `needle`. Compile errors surface as `Err` from the simulate API (unlike
/// runtime errors, which `check_error` handles via `Simulator::error_count`).
fn expect_elab_error(name: &str, src: &str, top: &str, needle: &str) {
    let res = xezim::simulate_multi(
        &[src.to_string()],
        100_000_000,
        Some(top),
        &[format!("{}/tests/lrm/sv", env!("CARGO_MANIFEST_DIR"))],
        &[],
        None,
        false,
        None,
        None,
        &[],
        &[],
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
    );
    match res {
        Ok(_) => panic!("{name}: expected an elaboration error, but it simulated"),
        Err(e) => assert!(
            e.contains(needle),
            "{name}: expected an error containing {needle:?}\n{e}"
        ),
    }
}

// §9.6.2: disable of a named block from inside a fork child of that block
#[test]
fn c9_6_2_disable_block_from_fork() {
    check(
        "9.6.2_disable_block_from_fork",
        include_str!("sv/9.6.2_disable_block_from_fork.sv"),
        "rdf",
        Order::Exact,
        &[r#"T|r1|'{"H"} t=6"#],
        &[],
    );
}

// §9.6.2: a `fork..join_none` spawned inside a named block, followed by a
// `disable` of that block in the same synchronous block, must terminate the
// child (it must not fire its `#5` body afterwards).
#[test]
fn c9_6_2_disable_block_terminates_sync_fork_child() {
    check(
        "9.6.2_disable_block_sync_fork",
        include_str!("sv/9.6.2_disable_block_sync_fork.sv"),
        "dsync",
        Order::Exact,
        &["T|9.6.2d|child_done=0"],
        &[],
    );
}

// §9.6.2: a multi-segment hierarchical `disable p2.outer.inner;` must target
// the `inner` block of p2's process, not the same-named block in sibling p1.
#[test]
fn c9_6_2_disable_hier_path() {
    check(
        "9.6.2_disable_hier_path",
        include_str!("sv/9.6.2_disable_hier_path.sv"),
        "dhier",
        Order::Exact,
        &["T|9.6.2e|p1_done=1 p2_done=0"],
        &[],
    );
}

// §9.6.2: `disable <function_name>` is illegal (a function cannot be disabled)
#[test]
fn c9_6_2_disable_function() {
    let err = match xezim::simulate(include_str!("sv/9.6.2_disable_function.sv"), 1000) {
        Ok(_) => panic!("disable of a function must be rejected at compile time"),
        Err(e) => e,
    };
    assert!(
        err.contains("cannot target a function"),
        "disable-of-function error message; got: {err}"
    );
}

// §9.6.2: `disable <variable_name>` is illegal (a variable is not a task or
// named block)
#[test]
fn c9_6_2_disable_variable() {
    let err = match xezim::simulate(include_str!("sv/9.6.2_disable_variable.sv"), 1000) {
        Ok(_) => panic!("disable of a variable must be rejected at compile time"),
        Err(e) => e,
    };
    assert!(
        err.contains("cannot target a data object"),
        "disable-of-variable error message; got: {err}"
    );
}

// §9.2.1, §9.2.2.2, §9.2.2.3, §9.2.3, §9.3.1, §9.3.2, ...: always variants, fork/join variants, wait fork, disable fork, process class
#[test]
fn c9_processes() {
    check(
        "c09_proc",
        include_str!("sv/c09_proc.sv"),
        "c09",
        Order::Exact,
        &[
            "T|9.2.2.2a|y_comb=0 y_star=x cnt=1",
            "T|9.2.2.2b|y_comb=3 y_star=x",
            "T|9.2.2.2c|y_comb=4 y_star=4",
            "T|9.2.2.3|latch=7",
            "T|9.2.2.3b|latch=7",
            "T|9.2.2.4|ff=8",
            r#"T|9.3.1a|'{"B", "A"} t=19"#,
            r#"T|9.3.1b|'{"D", "after_any"}"#,
            r#"T|9.6.1|'{"D", "after_any", "C"}"#,
            r#"T|9.3.1c|'{"after_none"}"#,
            r#"T|9.3.1d|'{"after_none", "E"}"#,
            r#"T|9.3.2|'{"k0", "k1", "k2"}"#,
            r#"T|9.6.3|'{"G"}"#,
            r#"T|9.6.2|'{"H"}"#,
            "T|9.4.1a|2",
            "T|9.4.1b|0",
            "T|9.4.2a|ev_cnt=2",
            "T|9.4.2b|mb_pos=2",
            "T|9.4.2c|'{2, 1}",
            "T|9.4.2d|edge ok 2",
            "T|9.4.3|woke t=7",
            "T|9.4.5a|ib=2",
            "T|9.4.5b|ib=2",
            "T|9.4.5c|ib=3",
            "T|9.4.5d|ib=5",
            "T|9.4.5e|ib=5",
            "T|9.4.5f|ib=9",
            "T|9.7a|WAITING WAITING",
            "T|9.7b|SUSPENDED",
            "T|9.7c|FINISHED",
            "T|9.7d|KILLED",
            "T|9.7e|RUNNING",
            "T|9.7f|await FINISHED",
            "T|9.2.3|final",
        ],
        &[],
    );
}

// §9.2.2.1, §9.2.2.2.1, §9.2.2.4, §9.4.2.1, §9.4.3, §9.6.2: always_comb/always_latch/always_ff, event controls, disable
#[test]
fn c9_processes_more() {
    check(
        "c09_more",
        include_str!("sv/c09_more.sv"),
        "c09x",
        Order::Exact,
        &[
            "T|9.4.2.1|pe=4 ne=4",
            "T|9.2.2.2d|10 10",
            "T|9.2.2.2e|12 12",
            "T|9.2.2.2f|22 22",
            "T|9.2.2.2g|3",
            "T|9.2.2.2h|0",
            "T|9.4.2e|sab_cnt=1",
            "T|9.4.2f|arr_cnt=1",
            "T|9.2.2.1|fo=a",
            "T|9.2.2.4b|cnt=0",
            "T|9.2.2.4c|cnt=1",
            "T|9.4.2g|rcnt=2",
            "T|9.4.3b|dt=0",
            "T|9.6.2b|after disable task t=32 done=0",
            "T|9.6.2c|k=5",
            "T|9.4.2h|ce_pos=1 ce_neg=1",
        ],
        &[],
    );
}

// §9.4.2.1 / §15.5 (#1717): an event-control EXPRESSION must result in a
// singular type. `@(arr)` naming a WHOLE unpacked array is a compile error
// (reference: "Event expressions must result in a singular type"); only an
// indexed element is singular. `@(us)` naming a WHOLE non-packed struct is
// likewise rejected; packed structs and selected members stay legal.
#[test]
fn c9_4_2_event_singular_array() {
    expect_elab_error(
        "9.4.2_singular_array",
        include_str!("sv/c09_4_2_singular_arr.sv"),
        "c09singulararr",
        "Event expression must result in a singular type",
    );
}

#[test]
fn c9_4_2_event_singular_struct() {
    expect_elab_error(
        "9.4.2_singular_struct",
        include_str!("sv/c09_4_2_singular_us.sv"),
        "c09singularus",
        "Event expression must result in a singular type",
    );
}

// §9.4.2.1 / §15.5 (#1717): an event-control `iff` clause on a CLASS-MEMBER
// event and on a class-property value-change wait gates the trigger on the
// condition being true at the moment it fires (verified byte-for-byte against
// the reference simulator).
#[test]
fn c9_4_2_class_event_iff() {
    check(
        "c09_4_2_class_event_iff",
        include_str!("sv/c09_4_2_class_event_iff.sv"),
        "c09ev",
        Order::Exact,
        &[
            "T|9.4.2i|cev fired at 2 en=1",
            "T|9.4.2i|prop fired at 3 en=1",
            "T|9.4.2i|cev_cnt=1 prop_cnt=1",
        ],
        &[],
    );
}

// §9.4.1 (#1717): X/Z bits in a delay expression → zero delay, even when the
// module timescale forces the delay onto an integer-vs-real scale factor.
#[test]
fn c9_delay_xz() {
    check(
        "c09_delay_xz",
        include_str!("sv/c09_delay_xz.sv"),
        "c09dz",
        Order::Exact,
        &["T|9.4.1a|x=0", "T|9.4.1b|z=0", "T|9.4.1c|plain=1000"],
        &[],
    );
}

// §9.4.5 / §9.4.2.1 (#1717): intra-assignment event controls carrying a
// multi-term `or` edge list or an `iff` qualifier must WAIT like a plain
// `@(edge sig)` — not execute the assignment immediately at t=0 (the fixed
// bug). The pre-parse pass routes these complex controls through a dedicated
// marker whose args the simulator decodes into an `EventControl::EventExpr`
// list with per-term edges and a shared `iff`. The `or` assignment completes
// on the FIRST of the two posedges; the `iff` assignment is gated on `en`
// being true at the clock posedge. Validated byte-for-byte against the
// reference simulator.
#[test]
fn c9_4_5_intra_event_or_iff() {
    check(
        "c09_4_2_intra_event_or_iff",
        include_str!("sv/c09_4_2_intra_event_or_iff.sv"),
        "c09i17",
        Order::Exact,
        &[
            "T|t5|1 1 1",
            "T|t8|0 7",
            "T|t10|1",
            "T|t17|0",
            "T|t20|0",
        ],
        &[],
    );
}

/// §9.2.3 #1715: explicitly finishing in `final` survives event-queue exhaustion.
#[test]
fn explicit_finish_in_final_is_reported() {
    let src = r#"
module top;
    bit activity;
    initial #1 activity = 1;
    final begin
        $display("T|entered=%0d", activity);
        $finish;
        $display("T|after finish");
    end
    final $display("T|subsequent final");
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("final procedure simulation");
    let output: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert_eq!(output, ["T|entered=1"]);
    assert!(sim.finished);
}
