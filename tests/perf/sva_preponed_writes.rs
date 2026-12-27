//! §16.5.1: the Preponed sample of a cell a concurrent assertion reads is
//! taken again only when the cell was written since the last time slot. A
//! sampled cell is watched by the parked-waiter index (`WATCH_SVA`): it is
//! made observable, so every write path notes a write to it, and the note
//! queues it for the next slot. Every write path a sampled cell can take is
//! checked here against a reference written by a plain blocking assignment
//! in the same process, in every mode: a blocking write at time 0 and later,
//! a nonblocking and a blocking write in an edge block, bit- and
//! part-selects of a wide vector, array elements behind a constant and a
//! variable select, `force` and `release` of a variable and of a net, a
//! one-bit gate, a VPI deposit (§38.34), a DPI output argument (§35.5.1),
//! `$readmemh` (§21.4), a member of a packed struct, a hierarchical write, a
//! `ref` argument, a whole-array assignment and a write in the edge's own
//! slot; and after a checkpoint restore. A cell that a variable select
//! names and then leaves keeps its sample, which `$sampled` and a
//! procedural assertion registered later still read. A cell of the packed
//! memory arena, which no write note reaches, is taken at every slot, and
//! a run without the waiter index (`XEZIM_WAITER_INDEX=0`) compares every
//! cell at every slot, as before.
//! `[PROF] sva_preponed cells=… full=… taken=…` (`XEZIM_PROFILE_TIMING=1`)
//! counts the slots that compared every cell and the cells the other slots
//! took again.
//!
//! Every assertion passes by construction (its reference holds the value
//! its cell holds at the edge); xezim gave the same counts before the
//! samples were watched.
use std::path::{Path, PathBuf};
use std::process::Command;

const WRITES: &str = r#"
// Every write path a sampled cell can take, each followed by a clock edge
// whose assertion compares the cell with a reference written by a plain
// blocking assignment in the same process. An assertion fails only if the
// cell's Preponed sample at the edge (§16.5.1) misses a write. `quiet`
// toggles every picosecond, so every picosecond is a time slot; the clock
// rises at 5, 15, ..., 195.
`timescale 1ps/1ps
module poke;
  initial begin
    #132 top.v = 8'h3c;
    top.rv = 8'h3c;
  end
endmodule

module top;
  logic clk = 0, quiet = 0;
  initial forever #5 clk = ~clk;
  initial forever #1 quiet = ~quiet;
  int passes = 0, fails = 0;

  logic [7:0] v = 8'h01, rv = 8'h01;      // blocking writes, also at time 0
  logic [7:0] n = 0, rn = 0;              // nonblocking writes on the clock
  logic [7:0] bq = 0, rbq = 0;            // blocking writes in an edge block
  logic [127:0] w = 0, rw = 0;            // bit- and part-selects of a wide vector
  logic [7:0] mem [0:7];                  // array elements: a constant and a variable select
  logic [7:0] rmem3 = 0, rmemj = 0;
  int j = 0, k = 0;
  logic [7:0] f = 0, rf = 0;              // force and release of a variable
  logic [7:0] src = 0, rfn = 0;
  wire [7:0] fn = src;                    // force and release of a net
  logic a = 0, b = 0, rg = 0;
  wire g = a ^ b;                         // a one-bit gate
  logic [7:0] dv = 0, rdv = 0;            // a VPI deposit
  byte unsigned dp = 0, rdp = 0;          // a DPI output argument
  logic [7:0] rm [0:3];                   // $readmemh
  logic [7:0] rrm = 0;
  typedef struct packed { logic [3:0] hi; logic [3:0] lo; } pair_t;
  pair_t s = 0;                           // a member of a packed struct
  logic [3:0] rs = 0;

  import "DPI-C" function void vpi_set(input int value);
  import "DPI-C" function void dpi_get(output byte unsigned value);
  task automatic setref(ref logic [7:0] x, input logic [7:0] val);
    x = val;
  endtask

  poke p ();

  a_v:  assert property (@(posedge clk) v == rv) passes++; else fails++;
  a_n:  assert property (@(posedge clk) n == rn) passes++; else fails++;
  a_bq: assert property (@(posedge clk) bq == rbq) passes++; else fails++;
  a_w:  assert property (@(posedge clk) w == rw) passes++; else fails++;
  a_m3: assert property (@(posedge clk) mem[3] == rmem3) passes++; else fails++;
  a_mj: assert property (@(posedge clk) mem[j] == rmemj) passes++; else fails++;
  a_f:  assert property (@(posedge clk) f == rf) passes++; else fails++;
  a_fn: assert property (@(posedge clk) fn == rfn) passes++; else fails++;
  a_g:  assert property (@(posedge clk) g == rg) passes++; else fails++;
  a_dv: assert property (@(posedge clk) dv == rdv) passes++; else fails++;
  a_dp: assert property (@(posedge clk) dp == rdp) passes++; else fails++;
  a_rm: assert property (@(posedge clk) rm[2] == rrm) passes++; else fails++;
  a_s:  assert property (@(posedge clk) s.lo == rs) passes++; else fails++;
  // A procedural concurrent assertion registers when its block first runs.
  always @(posedge clk) a_p: assert property (v == rv) passes++; else fails++;

  // The sample of a cell written in the edge's own slot is its old value:
  // the references follow at the falling edge.
  always @(posedge clk) begin
    n <= n + 1;
    bq = bq + 2;
  end
  always @(negedge clk) begin
    rn = n;
    rbq = bq;
  end

  initial begin
    logic [127:0] t;
    for (int i = 0; i < 8; i++) mem[i] = 0;
    for (int i = 0; i < 4; i++) rm[i] = 0;
    v = 8'h02;                                    // time 0
    rv = 8'h02;
    #7 v = 8'h03;
    rv = 8'h03;
    #5 w[100:93] = 8'ha5;                         // 12
    t = rw; t[100:93] = 8'ha5; rw = t;
    #5 w[127] = 1'b1;                             // 17
    w[5] = 1'b1;
    t = rw; t[127] = 1'b1; t[5] = 1'b1; rw = t;
    #5 mem[3] = 8'h5a;                            // 22
    rmem3 = 8'h5a;
    #5 j = 5;                                     // 27
    mem[5] = 8'h66;
    rmemj = 8'h66;
    #5 k = 5;                                     // 32
    mem[k] = 8'h77;
    rmemj = 8'h77;
    #10 force f = 8'h11;                          // 42
    rf = 8'h11;
    #5 f = 8'h99;                                 // 47: held by the force
    #5 release f;                                 // 52: keeps 8'h11
    #5 f = 8'h33;                                 // 57
    rf = 8'h33;
    #5 src = 8'h44;                               // 62
    rfn = 8'h44;
    #5 force fn = 8'h22;                          // 67
    rfn = 8'h22;
    #5 src = 8'h55;                               // 72: held by the force
    #5 release fn;                                // 77: back to its driver
    rfn = 8'h55;
    #5 a = 1'b1;                                  // 82
    rg = 1'b1;
    #5 b = 1'b1;                                  // 87
    rg = 1'b0;
    #5 vpi_set(8'h6c);                            // 92
    rdv = 8'h6c;
    #10 dpi_get(dp);                              // 102
    rdp = 8'h5e;
    #10 $readmemh("rm.hex", rm);                  // 112
    rrm = 8'h2a;
    #10 s.lo = 4'h9;                              // 122
    rs = 4'h9;
    #15 setref(v, 8'h4d);                         // 137
    rv = 8'h4d;
    #5 mem = '{default: 8'h0f};                   // 142
    rmem3 = 8'h0f;
    rmemj = 8'h0f;
    #13 v = 8'h7e;                                // 155, the edge's own slot
    rv = 8'h7e;
    #10 w = '1;                                   // 165
    rw = '1;
    #35 $display("T passes %0d fails %0d", passes, fails);
    $finish;
  end
endmodule
"#;

const LIB_C: &str = r#"
#include <stdio.h>
#include "vpi_user.h"

void vpi_set(int value) {
    vpiHandle h = vpi_handle_by_name((PLI_BYTE8 *)"top.dv", NULL);
    if (!h) {
        vpi_printf("VPI FAIL: missing top.dv\n");
        return;
    }
    s_vpi_value v = { .format = vpiIntVal, .value.integer = value };
    vpi_put_value(h, &v, NULL, vpiNoDelay);
    vpi_free_object(h);
}

void dpi_get(unsigned char *value) { *value = 0x5e; }
"#;

const ARENA: &str = r#"
// A sampled cell of a memory big enough for the packed arena, which no
// write note reaches: it is taken again at every slot.
`timescale 1ps/1ps
module top;
  logic clk = 0, quiet = 0;
  initial forever #5 clk = ~clk;
  initial forever #1 quiet = ~quiet;
  int passes = 0, fails = 0;
  logic [7:0] big [0:131071];
  logic [7:0] r = 0;
  a_big: assert property (@(posedge clk) big[70000] == r) passes++; else fails++;
  initial begin
    big[70000] = 0;
    #7 big[70000] = 8'h12;
    r = 8'h12;
    #20 big[70000] = 8'h34;
    r = 8'h34;
    #173 $display("T passes %0d fails %0d", passes, fails);
    $finish;
  end
endmodule
"#;

const VARSEL: &str = r#"
// Cells that a variable select names and then leaves. Their samples are
// still read: by `$sampled` in a procedure, and by a procedural assertion
// that registers later. Each cell is written after the index left it,
// in a slot of a clock edge, so `$sampled` there must give the value the
// cell had when the slot began. `big` is large enough for the packed
// memory arena.
`timescale 1ps/1ps
module top;
  logic clk = 0;
  initial forever #5 clk = ~clk;
  int j = 0, passes = 0, fails = 0;
  bit late = 0;
  logic [7:0] mem [0:7];
  logic [7:0] big [0:131071];
  a_sel: assert property (@(posedge clk) mem[j] === mem[j] && big[70000 + j] === big[70000 + j]);
  always @(posedge clk) begin
    $display("T %0t m2=%0d m3=%0d m4=%0d b2=%0d b3=%0d", $time, $sampled(mem[2]),
             $sampled(mem[3]), $sampled(mem[4]), $sampled(big[70002]), $sampled(big[70003]));
    if (late)
      a_late: assert property (mem[4] == 8'd44 && big[70003] == 8'd133)
        passes++;
      else fails++;
  end
  initial begin
    for (int i = 0; i < 8; i++) begin
      mem[i] = 8'(i);
      big[70000 + i] = 8'(i + 100);
    end
    #12 j = 1;
    #10 j = 2;
    #10 j = 3;
    #10 j = 4;
    #10 j = 5;
    // The index has left 2, 3 and 4. Blocking writes at the edge at 55,
    // nonblocking ones at the edge at 65, and one between edges.
    #3 mem[2] = 8'd22;
    big[70002] = 8'd122;
    #10 mem[3] <= 8'd33;
    big[70003] <= 8'd133;
    #12 mem[4] = 8'd44;
    // `a_late` registers at the edge at 95.
    #10 late = 1;
    #41 $display("T late passes %0d fails %0d", passes, fails);
    $finish;
  end
endmodule
"#;

/// The `T` lines of `VARSEL`, as before the samples were watched; without
/// `a_late`, which it does not accept, the reference simulator prints the same.
const VARSEL_EXPECTED: [&str; 14] = [
    "T 5 m2=2 m3=3 m4=4 b2=102 b3=103",
    "T 15 m2=2 m3=3 m4=4 b2=102 b3=103",
    "T 25 m2=2 m3=3 m4=4 b2=102 b3=103",
    "T 35 m2=2 m3=3 m4=4 b2=102 b3=103",
    "T 45 m2=2 m3=3 m4=4 b2=102 b3=103",
    "T 55 m2=2 m3=3 m4=4 b2=102 b3=103",
    "T 65 m2=22 m3=3 m4=4 b2=122 b3=103",
    "T 75 m2=22 m3=33 m4=4 b2=122 b3=133",
    "T 85 m2=22 m3=33 m4=44 b2=122 b3=133",
    "T 95 m2=22 m3=33 m4=44 b2=122 b3=133",
    "T 105 m2=22 m3=33 m4=44 b2=122 b3=133",
    "T 115 m2=22 m3=33 m4=44 b2=122 b3=133",
    "T 125 m2=22 m3=33 m4=44 b2=122 b3=133",
    "T late passes 4 fails 0",
];

/// The modes every expected value holds in.
const MODES: [&[(&str, &str)]; 5] = [
    &[("XEZIM_PROFILE_TIMING", "1")],
    &[("XEZIM_COMPILE_METHODS", "0")],
    &[("XEZIM_TWO_STATE", "0")],
    &[("XEZIM_JIT", "1")],
    &[("XEZIM_JIT", "1"), ("XEZIM_TWO_STATE", "0")],
];

/// 14 assertions at 20 clock edges.
const WRITES_EXPECTED: &str = "T passes 280 fails 0";

/// The cells taken again at the slots that do not compare every cell: one
/// per write of a sampled cell in a slot, 121 here. Comparing every cell
/// would be 28 cells at each of those 198 slots.
const TAKEN_MAX: u64 = 200;

/// A fresh directory holding `WRITES`, its C library and its memory file.
fn writes_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_sva_preponed_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), WRITES).expect("write design");
    std::fs::write(dir.join("lib.c"), LIB_C).expect("write C");
    std::fs::write(dir.join("rm.hex"), "00\n11\n2a\n33\n").expect("write memory file");
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC"]);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let built = cc
        .arg("-I")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("include"))
        .args(["lib.c", "-o", "lib.so"])
        .current_dir(&dir)
        .output()
        .expect("launch the C compiler");
    assert!(built.status.success(), "{built:?}");
    dir
}

/// Simulate `design.sv` in `dir` with `env` set and `args` added; its stdout
/// and stderr.
fn run_in(dir: &Path, env: &[(&str, &str)], args: &[&str]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.current_dir(dir)
        .args([
            "--simulate",
            "-s",
            "top",
            "design.sv",
            "--no-cache",
            "--relax-use-before-decl",
        ])
        .args(args)
        .env("XEZIM_PROFILE_TIMING", "1");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// The `T` lines of `text`.
fn t_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T ")).collect()
}

/// The counter `key` of the `[PROF] sva_preponed` line.
fn counter(text: &str, key: &str) -> u64 {
    let l = text
        .lines()
        .find(|l| l.starts_with("[PROF] sva_preponed "))
        .unwrap_or_else(|| panic!("missing [PROF] sva_preponed:\n{text}"));
    l.split_whitespace()
        .find_map(|w| w.strip_prefix(key))
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("missing {key} in {l}"))
}

/// A fresh directory holding `VARSEL`.
fn varsel_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_sva_preponed_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), VARSEL).expect("write design");
    dir
}

/// Every write path reaches the samples. Two slots compare every cell: the
/// first past time 0, and the one after the procedural assertion registers;
/// the other 198 take again only the cells written since the last slot.
/// Before, each of the 200 slots compared every cell.
#[test]
fn every_write_path_reaches_the_preponed_samples() {
    let dir = writes_dir("paths");
    for env in MODES {
        let text = run_in(&dir, env, &["--dpi-lib", "./lib.so"]);
        assert!(!text.contains("VPI FAIL:"), "{env:?}:\n{text}");
        assert_eq!(t_lines(&text), [WRITES_EXPECTED], "{env:?}:\n{text}");
        assert_eq!(counter(&text, "full="), 2, "{env:?}:\n{text}");
        let cells = counter(&text, "cells=");
        let taken = counter(&text, "taken=");
        assert!(cells >= 20, "{env:?}: {cells} cells:\n{text}");
        assert!(taken <= TAKEN_MAX, "{env:?}: {taken} cells taken:\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A restored run compares every cell again at its first slot (the watch
/// flags are not saved), then watches them; the later writes still reach
/// the samples.
#[test]
fn a_restored_run_compares_every_cell_again() {
    let dir = writes_dir("ckpt");
    let lib = ["--dpi-lib", "./lib.so"];
    let saved = run_in(
        &dir,
        MODES[0],
        &[&lib[..], &["--save-at", "117ps,writes.ckpt"]].concat(),
    );
    assert_eq!(t_lines(&saved), [WRITES_EXPECTED], "{saved}");
    let restored = run_in(
        &dir,
        MODES[0],
        &[&lib[..], &["--restore", "writes.ckpt"]].concat(),
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(restored.contains("restored"), "{restored}");
    assert_eq!(t_lines(&restored), [WRITES_EXPECTED], "{restored}");
    assert!(counter(&restored, "full=") >= 1, "{restored}");
}

/// Without the waiter index no write is noted, so every slot compares every
/// cell, as before.
#[test]
fn without_the_waiter_index_every_slot_compares_every_cell() {
    let dir = writes_dir("noindex");
    let text = run_in(
        &dir,
        &[("XEZIM_WAITER_INDEX", "0")],
        &["--dpi-lib", "./lib.so"],
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(t_lines(&text), [WRITES_EXPECTED], "{text}");
    assert_eq!(counter(&text, "full="), 200, "{text}");
}

/// A sampled cell of the packed memory arena is taken again at every slot.
#[test]
fn an_arena_cell_is_taken_at_every_slot() {
    let dir = std::env::temp_dir().join(format!("xezim_sva_preponed_arena_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), ARENA).expect("write design");
    for env in MODES {
        let text = run_in(&dir, env, &[]);
        assert_eq!(t_lines(&text), ["T passes 20 fails 0"], "{env:?}:\n{text}");
        assert_eq!(counter(&text, "full="), 1, "{env:?}:\n{text}");
        assert!(counter(&text, "taken=") >= 198, "{env:?}:\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A cell that a variable select named and then left keeps its sample:
/// `$sampled` of it after a blocking and a nonblocking write, at the edge
/// of the write and at the later ones, and a procedural assertion that
/// registers after the write read the value the cell had when the slot
/// began, for a signal-table cell and an arena cell alike. Two slots
/// compare every cell: the first past time 0, and the one after `a_late`
/// registers.
#[test]
fn a_cell_a_select_left_keeps_its_sample() {
    let dir = varsel_dir("varsel");
    for env in MODES {
        let text = run_in(&dir, env, &[]);
        assert_eq!(t_lines(&text), VARSEL_EXPECTED, "{env:?}:\n{text}");
        assert_eq!(counter(&text, "full="), 2, "{env:?}:\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// So does a run restored before the index moves: it leaves the cells
/// after the restore, once the samples are watched again.
#[test]
fn a_restored_run_keeps_the_samples_of_cells_a_select_left() {
    let dir = varsel_dir("varsel_ckpt");
    let saved = run_in(&dir, MODES[0], &["--save-at", "7ps,varsel.ckpt"]);
    assert_eq!(t_lines(&saved), VARSEL_EXPECTED, "{saved}");
    let restored = run_in(&dir, MODES[0], &["--restore", "varsel.ckpt"]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(restored.contains("restored"), "{restored}");
    assert_eq!(t_lines(&restored), VARSEL_EXPECTED[1..], "{restored}");
}
