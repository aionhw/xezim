//! Change masks of writes to signals wider than 64 bits (§4.5, §9.2.2.2).
//!
//! A settle wakes a dependent only when the bits a write changed overlap
//! the bits the dependent reads. Writers of wide signals report the chunks
//! that actually moved: value and x/z bits, the unused top bits left out.
//! A mask that is too narrow would leave a reader stale, so every design
//! here must give the same output with the masks on, with them off
//! (`XEZIM_BIT_SENS=0`, every dependent wakes), and under
//! `XEZIM_SENS_CHECK`, which runs every skipped reader again and fails on a
//! changed output.
//!
//! The stimulus comes from clocked blocks, so the logic settles outside any
//! process, where the two-state executors and the masks apply.
//!
//! The shapes: widths over 64 and over 512 bits and not multiples of 64;
//! whole-signal stores, part-select and struct-member stores, fills with
//! 1, x and z (x and z changes with equal value bits), a 100-bit window
//! store, direct copies, four-state arithmetic, several writers to one
//! signal in one settle, forces and releases, and nonblocking writes; and
//! wide signals written other than by a compiled store: by VPI, by a DPI
//! output argument, as elements of arrays, and by a checkpoint restore;
//! and readers that list no written signal, which the check compares on
//! the signals they were seen to write.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A fresh scratch directory holding `tb.sv`.
fn scratch(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("xezim_wide_chg_{}_{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tb.sv"), src).unwrap();
    dir
}

/// Runs `tb.sv` in `dir` with `env` and the extra `args`; stdout and stderr.
fn run_in(dir: &Path, name: &str, env: &[(&str, &str)], args: &[&str]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "--sv", "-s", "tb", "tb.sv", "--no-cache"])
        .args(args)
        .current_dir(dir);
    cmd.env_remove("XEZIM_SENS_CHECK")
        .env_remove("XEZIM_BIT_SENS");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run xezim");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(
        out.status.success(),
        "{name} {env:?} {args:?} failed:\n{text}"
    );
    text
}

/// The design's own output lines.
fn results(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| l.starts_with("R ") || l.starts_with("MISMATCH"))
        .map(str::to_string)
        .collect()
}

/// How many skipped readers the check ran again, from its summary line;
/// panics on a stale value.
fn reruns(name: &str, checked: &str) -> u64 {
    let summary = checked
        .lines()
        .find(|l| l.starts_with("[SENS-CHECK]") && l.contains("run again"))
        .unwrap_or_else(|| panic!("{name}: no check summary:\n{checked}"));
    assert!(
        summary.ends_with(", 0 stale"),
        "{name}: stale reader:\n{checked}"
    );
    summary
        .split_whitespace()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("{name}: bad summary: {summary}"))
}

const MODES: [&[(&str, &str)]; 3] = [
    &[],
    &[("XEZIM_BIT_SENS", "0")],
    &[("XEZIM_SENS_CHECK", "1")],
];

/// Runs `tb.sv` in `dir` three ways (masks on, masks off, check on) and
/// returns how many skipped readers the check ran again. Panics on any
/// difference or stale value.
fn check_design_in(dir: &Path, name: &str, lines: usize, args: &[&str]) -> u64 {
    let [masked, unmasked, checked] = MODES.map(|env| run_in(dir, name, env, args));
    assert_eq!(results(&masked).len(), lines, "{name}:\n{masked}");
    assert!(
        !masked.contains("MISMATCH"),
        "{name}: stale reader:\n{masked}"
    );
    assert_eq!(
        results(&masked),
        results(&unmasked),
        "{name}: masks change the output"
    );
    assert_eq!(
        results(&masked),
        results(&checked),
        "{name}: the check changes the output"
    );
    reruns(name, &checked)
}

fn check_design(name: &str, src: &str, lines: usize) -> u64 {
    let dir = scratch(name, src);
    let n = check_design_in(&dir, name, lines, &[]);
    let _ = std::fs::remove_dir_all(&dir);
    n
}

const MIXED: &str = r#"typedef struct packed {
  logic [9:0]  f0;
  logic [69:0] f1;
  logic [19:0] f2;
} rec_t;

module tb;
  logic clk = 0;
  logic [7:0] a = 0, b = 0, c = 0;
  logic [3:0] sel = 0;
  integer i = 0;
  always @(posedge clk) begin
    i <= i + 1;
    case (i % 3)
      0: a <= a + 8'd29;
      1: b <= b + 8'd51;
      2: c <= c + 8'd77;
    endcase
    // Every pattern of the fills, then x and z in a reader's field with
    // the value bits unchanged, one bit at a time.
    sel <= i < 16 ? 4'(i) : (i % 2 ? 4'b0010 : (i % 4 == 2 ? 4'b1000 : 4'b0000));
  end
  logic [99:0]  w100;
  wire  [99:0]  w100c;
  rec_t s;
  logic [599:0] w600;
  wire  [599:0] p600;
  logic [299:0] fx;
  logic [99:0]  v100;
  logic [199:0] win;
  logic [199:0] q = 0;
  wire  [199:0] qc;

  // Whole-signal store, its direct copy, struct members from three
  // writers, four-state arithmetic over 512 bits, five part-select
  // writers of one net, fills, a 100-bit window and nonblocking writes.
  always_comb w100 = {a, 76'd0, b, c};
  assign w100c = w100;
  assign s.f0 = {a[1:0], b};
  always_comb s.f1 = {b, 54'd0, c};
  assign s.f2 = {c, a, sel};
  always_comb w600 = {a, 592'd0} + {592'd0, b} + {300'd0, c, 292'd0};
  assign p600[7:0] = a;
  assign p600[291:8] = '0;
  assign p600[299:292] = b;
  assign p600[519:300] = '0;
  assign p600[599:520] = {10{c}};
  always_comb begin
    fx = '0;
    fx[299:295] = 5'b11111;
    if (sel[0]) fx[150:20] = '1;
    if (sel[1]) fx[250:180] = 'x;
    if (sel[2]) fx[290:260] = 'z;
    if (sel[3]) fx[299:295] = 5'bzzzzz;
  end
  assign v100 = {a, b, c, 76'd0};
  always_comb begin
    win = '0;
    win[170:71] = v100;
  end
  always @(posedge clk) begin
    q[7:0] <= a;
    q[100:93] <= c;
    q[199:192] <= b;
  end
  assign qc = q;

  // One reader per field.
  wire [7:0]  r0 = w100[99:92];
  wire [7:0]  r1 = w100[15:8];
  wire [7:0]  r2 = w100[7:0];
  wire [3:0]  r3 = w100[50:47];
  wire [7:0]  r4 = w100c[99:92];
  wire [7:0]  r5 = w100c[47:40];
  wire [7:0]  r6 = w100c[7:0];
  wire [9:0]  r7 = s.f0;
  wire [7:0]  r8 = s.f1[69:62];
  wire [7:0]  r9 = s.f1[7:0];
  wire [3:0]  r10 = s.f2[3:0];
  wire [7:0]  r11 = s.f2[19:12];
  wire [7:0]  r12 = w600[599:592];
  wire [7:0]  r13 = w600[299:292];
  wire [7:0]  r14 = w600[7:0];
  wire [7:0]  r15 = p600[7:0];
  wire [7:0]  r16 = p600[299:292];
  wire [7:0]  r17 = p600[599:592];
  wire [3:0]  r18 = fx[23:20];
  wire [3:0]  r19 = fx[183:180];
  wire [3:0]  r20 = fx[263:260];
  wire [4:0]  r21 = fx[299:295];
  wire [3:0]  r22 = fx[3:0];
  wire [7:0]  r23 = win[170:163];
  wire [7:0]  r24 = win[78:71];
  wire [7:0]  r25 = win[199:192];
  wire [7:0]  r26 = qc[7:0];
  wire [7:0]  r27 = qc[100:93];
  wire [7:0]  r28 = qc[199:192];

  always @(negedge clk) begin
    if (r0 !== a || r2 !== c || r12 !== a || r14 !== b || r16 !== b
        || r23 !== a || r25 !== 8'd0)
      $display("MISMATCH %0t", $time);
    $display("R %0t %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h %h",
             $time, r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12, r13, r14,
             r15, r16, r17, r18, r19, r20, r21, r22, r23, r24, r25, r26, r27, r28);
  end

  task cycles(input int n);
    repeat (n) begin
      #5 clk = 1;
      #5 clk = 0;
    end
  endtask

  initial begin
    cycles(24);
    // Forces and releases while the clocked writers keep going: the whole
    // copy, a part of it, the struct.
    force w100c = {100{1'b1}};
    cycles(2);
    release w100c;
    cycles(2);
    force w100c[47:40] = 8'ha5;
    cycles(3);
    release w100c[47:40];
    cycles(2);
    force s = '0;
    cycles(3);
    release s;
    cycles(2);
    #1 $finish;
  end
endmodule
"#;

#[test]
fn wide_writers_match_unmasked_and_checked_runs() {
    check_design("mixed", MIXED, 38);
}

/// One writer each, whose every store covers the fields of both readers
/// (`ra` reads `a`'s field, `rb` reads `b`'s): a change of `a` alone moves
/// only `a`'s field, so the reader of `b`'s field is skipped only if the
/// writer reports the chunks that moved rather than the chunks it stored.
/// `ea` and `eb` are what `ra` and `rb` must read.
fn single_writer(writer: &str, decls: &str, ra: &str, rb: &str, ea: &str, eb: &str) -> String {
    format!(
        r#"module tb;
  logic clk = 0;
  logic [7:0] a = 0, b = 0;
  integer i = 0;
  always @(posedge clk) begin
    i <= i + 1;
    if (i % 4 == 3) b <= b + 8'd3; else a <= a + 8'd5;
  end
  {decls}
  {writer}
  wire [7:0] ra = {ra};
  wire [7:0] rb = {rb};
  always @(negedge clk) begin
    if (ra !== ({ea}) || rb !== ({eb}))
      $display("MISMATCH %0t", $time);
    $display("R %0t %h %h", $time, ra, rb);
  end
  initial begin
    repeat (12) begin
      #5 clk = 1;
      #5 clk = 0;
    end
    #1 $finish;
  end
endmodule
"#
    )
}

#[test]
fn wide_writers_report_only_the_chunks_that_moved() {
    let cases = [
        // A whole-signal store of a 100-bit value.
        (
            "whole_store",
            single_writer(
                "always_comb w = {a, 84'd0, b};",
                "logic [99:0] w;",
                "w[99:92]",
                "w[7:0]",
                "a",
                "b",
            ),
        ),
        // A 100-bit window (two words) of a 200-bit net.
        (
            "window_store",
            single_writer(
                "assign w[170:71] = {a, 84'd0, b}; assign w[70:0] = '0; assign w[199:171] = '0;",
                "wire [199:0] w;",
                "w[170:163]",
                "w[78:71]",
                "a",
                "b",
            ),
        ),
        // A 180-bit window (three words) of a 300-bit net.
        (
            "wide_window_store",
            single_writer(
                "assign w[250:71] = {a, 164'd0, b}; assign w[70:0] = '0; assign w[299:251] = '0;",
                "wire [299:0] w;",
                "w[250:243]",
                "w[78:71]",
                "a",
                "b",
            ),
        ),
        // A fill of ones over both fields, or a store that leaves `b`'s
        // field as the fill left it.
        (
            "fill",
            single_writer(
                "always_comb if (a[0]) w[150:0] = '1; else w[150:0] = {131'd0, 20'hfffff};",
                "logic [299:0] w;",
                "w[27:20]",
                "w[7:0]",
                "a[0] ? 8'hff : 8'h00",
                "8'hff",
            ),
        ),
        // The same with x: `a`'s field goes between 0 and x, value bits
        // unchanged; `b`'s field stays x.
        (
            "fill_x",
            single_writer(
                "always_comb if (a[0]) w[150:0] = 'x; else w[150:0] = {123'bx, 8'h00, 20'bx};",
                "logic [299:0] w;",
                "w[27:20]",
                "w[7:0]",
                "a[0] ? 8'hxx : 8'h00",
                "8'hxx",
            ),
        ),
        // A copy of a whole 100-bit signal.
        (
            "direct_copy",
            single_writer(
                "assign s = {a, 84'd0, b}; assign w = s;",
                "logic [99:0] s; wire [99:0] w;",
                "w[99:92]",
                "w[7:0]",
                "a",
                "b",
            ),
        ),
        // A four-state store over 512 bits, not a multiple of 64.
        (
            "four_state_over_512",
            single_writer(
                "always_comb w = {a, 584'bz, b};",
                "logic [599:0] w;",
                "w[599:592]",
                "w[7:0]",
                "a",
                "b",
            ),
        ),
    ];
    for (name, src) in &cases {
        let reruns = check_design(name, src, 12);
        assert!(
            reruns > 0,
            "{name}: no reader was skipped, so the writer claimed every chunk"
        );
    }
}

/// `$wput(name, a, b)` puts `{a, 84'd0, b}` into a 100-bit signal through
/// `vpi_put_value`, `$wforce` forces it to that value, `$wrelease` releases
/// it (§38.34).
const VPI_C: &str = r#"#include "vpi_user.h"
#include <string.h>

static void put(int flag) {
    vpiHandle args = vpi_iterate(vpiArgument, vpi_handle(vpiSysTfCall, NULL));
    s_vpi_value name = { .format = vpiStringVal };
    s_vpi_value arg = { .format = vpiIntVal };
    char path[64] = "";
    unsigned a = 0, b = 0;
    vpi_get_value(vpi_scan(args), &name);
    strncpy(path, name.value.str, sizeof path - 1);
    if (flag != vpiReleaseFlag) {
        vpi_get_value(vpi_scan(args), &arg);
        a = (unsigned)arg.value.integer & 0xff;
        vpi_get_value(vpi_scan(args), &arg);
        b = (unsigned)arg.value.integer & 0xff;
    }
    vpi_free_object(args);
    s_vpi_vecval vec[4];
    memset(vec, 0, sizeof vec);
    vec[0].aval = b;
    vec[2].aval = (a & 0xf) << 28;
    vec[3].aval = a >> 4;
    s_vpi_value value = { .format = vpiVectorVal };
    value.value.vector = vec;
    vpiHandle signal = vpi_handle_by_name(path, NULL);
    vpi_put_value(signal, &value, NULL, flag);
    vpi_free_object(signal);
}

static PLI_INT32 wput(PLI_BYTE8 *d) { (void)d; put(vpiNoDelay); return 0; }
static PLI_INT32 wforce(PLI_BYTE8 *d) { (void)d; put(vpiForceFlag); return 0; }
static PLI_INT32 wrelease(PLI_BYTE8 *d) { (void)d; put(vpiReleaseFlag); return 0; }

static void register_tasks(void) {
    s_vpi_systf_data task = { .type = vpiSysTask, .tfname = "$wput", .calltf = wput };
    vpi_register_systf(&task);
    task.tfname = "$wforce";
    task.calltf = wforce;
    vpi_register_systf(&task);
    task.tfname = "$wrelease";
    task.calltf = wrelease;
    vpi_register_systf(&task);
}

void (*vlog_startup_routines[])(void) = { register_tasks, 0 };
"#;

/// `dpi_fill(v, x, y)` sets the output `v` to `{x, 84'd0, y}` (§35.5.6).
const DPI_C: &str = r#"#include "svdpi.h"

void dpi_fill(svBitVecVal *v, unsigned char x, unsigned char y) {
    v[0] = y;
    v[1] = 0;
    v[2] = ((svBitVecVal)x & 0xf) << 28;
    v[3] = (svBitVecVal)x >> 4;
}
"#;

/// Wide signals written other than by a compiled store: by VPI (a put, a
/// force and a release), by a DPI output argument, by forces and releases
/// of parts of a net, and as elements of arrays of 100-bit words (clocked
/// and combinational). Each reader is compared with a direct read of its
/// field on the opposite clock edge.
const OTHER: &str = r#"module tb;
  logic clk = 0;
  logic [7:0] a = 0, b = 0;
  integer i = 0;
  import "DPI-C" function void dpi_fill(output bit [99:0] v, input byte unsigned x,
                                        input byte unsigned y);
  always @(posedge clk) begin
    i <= i + 1;
    if (i % 4 == 3) b <= b + 8'd3; else a <= a + 8'd5;
  end
  logic [99:0] wv = '0;
  bit [99:0] wd = '0;
  wire [99:0] wf = {b, 84'd0, a};
  wire [99:0] wn = {a, 84'd0, b};
  logic [99:0] mem [0:3];
  logic [99:0] cm [0:1];
  initial for (int k = 0; k < 4; k++) mem[k] = '0;
  always @(posedge clk) begin
    #1;
    $wput("tb.wv", a, b);
    dpi_fill(wd, a, b);
  end
  always @(posedge clk) mem[i % 4] <= {a, 84'd0, b};
  always_comb begin
    cm[0] = {a, 84'd0, b};
    cm[1] = {b, 84'd0, a};
  end
  wire [7:0] r0 = wv[99:92], r1 = wv[7:0], r2 = wd[99:92], r3 = wd[7:0];
  wire [7:0] r4 = wf[99:92], r5 = wf[7:0], r6 = wn[99:92], r7 = wn[47:40], r8 = wn[7:0];
  wire [7:0] r9 = mem[1][99:92], r10 = mem[1][7:0], r11 = cm[0][99:92], r12 = cm[1][7:0];
  always @(negedge clk) begin
    if (r0 !== wv[99:92] || r1 !== wv[7:0] || r2 !== wd[99:92] || r3 !== wd[7:0]
        || r4 !== wf[99:92] || r5 !== wf[7:0] || r6 !== wn[99:92] || r7 !== wn[47:40]
        || r8 !== wn[7:0] || r9 !== mem[1][99:92] || r10 !== mem[1][7:0]
        || r11 !== cm[0][99:92] || r12 !== cm[1][7:0])
      $display("MISMATCH %0t", $time);
    $display("R %0t %h %h %h %h %h %h %h %h %h %h %h %h %h", $time,
             r0, r1, r2, r3, r4, r5, r6, r7, r8, r9, r10, r11, r12);
  end
  task cycles(input int n);
    repeat (n) begin
      #5 clk = 1;
      #5 clk = 0;
    end
  endtask
  initial begin
    cycles(8);
    $wforce("tb.wf", a, b);
    cycles(3);
    $wrelease("tb.wf");
    cycles(2);
    force wn[47:40] = 8'ha5;
    cycles(2);
    force wn[99:92] = 8'h3c;
    cycles(3);
    release wn[99:92];
    cycles(2);
    release wn[47:40];
    cycles(2);
    #1 $finish;
  end
endmodule
"#;

/// Builds `src` in `dir` as the shared library `out`.
fn cc(dir: &Path, name: &str, src: &str, out: &str) {
    std::fs::write(dir.join(name), src).unwrap();
    let mut cc = Command::new(std::env::var_os("CC").unwrap_or_else(|| "clang".into()));
    cc.args(["-shared", "-fPIC"]);
    if cfg!(target_os = "macos") {
        cc.arg("-Wl,-undefined,dynamic_lookup");
    }
    let built = cc
        .arg("-I")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("include"))
        .args([name, "-o", out])
        .current_dir(dir)
        .output()
        .expect("run the C compiler");
    assert!(built.status.success(), "{built:?}");
}

#[test]
fn wide_signals_written_by_vpi_dpi_forces_and_array_elements() {
    let dir = scratch("other", OTHER);
    cc(&dir, "w.c", VPI_C, "w.so");
    cc(&dir, "d.c", DPI_C, "d.so");
    check_design_in(
        &dir,
        "other",
        22,
        &["--vpi-lib", "./w.so", "--dpi-lib", "./d.so"],
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A run restored from a checkpoint saved while a force holds part of a
/// wide net prints what the uninterrupted run prints after the save
/// (Annex D), with the masks on, off and checked.
#[test]
fn wide_signals_after_a_checkpoint_restore() {
    let dir = scratch("ckpt", &format!("`timescale 1ns/1ns\n{MIXED}"));
    for env in MODES {
        let full = results(&run_in(&dir, "ckpt", env, &[]));
        let saved = run_in(&dir, "ckpt", env, &["--save-at", "295ns,c.ckpt"]);
        assert!(saved.contains("saved"), "{saved}");
        assert_eq!(results(&saved), full, "saving changed the run");
        let restored = run_in(&dir, "ckpt", env, &["--restore", "c.ckpt"]);
        assert!(restored.contains("restored"), "{restored}");
        let tail: Vec<String> = full
            .iter()
            .filter(|l| l.split(' ').nth(1).and_then(|t| t.parse::<u64>().ok()) > Some(295))
            .cloned()
            .collect();
        assert!(!tail.is_empty());
        assert_eq!(results(&restored), tail, "{env:?}:\n{restored}");
        if env.iter().any(|(k, _)| *k == "XEZIM_SENS_CHECK") {
            reruns("ckpt", &restored);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Blocks that each write one member of a packed array inside a wide
/// packed struct, from one bit of another wide struct. Such a block lists
/// no written signal, so the check compares the signals it was seen to
/// write when it runs again.
const UNLISTED: &str = r#"typedef struct packed { logic en; logic [7:0] x; } fld_t;
typedef struct packed { fld_t data; } slot_t;
typedef struct packed { slot_t [3:0] slot; logic other; logic [99:0] pad; } in_t;
typedef struct packed { logic done; logic [99:0] big; logic [27:0] rest; } out_t;
module tb;
  logic clk = 0;
  integer i = 0;
  out_t outs = '0;
  in_t ins;
  out_t w;
  always @(posedge clk) begin
    i <= i + 1;
    if (i % 3 == 2) outs.done <= ~outs.done;
    else outs.big <= outs.big + 100'd7;
  end
  always_comb w = {outs.done, outs.big ^ 100'd1, outs.rest};
  always_comb ins.slot[0].data.en = w.done;
  always_comb ins.slot[1].data.en = w.done;
  always_comb ins.slot[2].data.en = ~w.done;
  always_comb ins.other = w.big[3];
  wire r0 = ins.slot[0].data.en, r1 = ins.slot[1].data.en, r2 = ins.slot[2].data.en;
  wire r3 = ins.other;
  always @(negedge clk) begin
    if (r0 !== outs.done || r1 !== outs.done || r2 !== ~outs.done || r3 !== outs.big[3])
      $display("MISMATCH %0t", $time);
    $display("R %0t %b %b %b %b", $time, r0, r1, r2, r3);
  end
  initial begin
    repeat (12) begin
      #5 clk = 1;
      #5 clk = 0;
    end
    #1 $finish;
  end
endmodule
"#;

#[test]
fn readers_that_list_no_outputs_are_compared_on_what_they_write() {
    let dir = scratch("unlisted", UNLISTED);
    let reruns = check_design_in(&dir, "unlisted", 12, &[]);
    let checked = run_in(&dir, "unlisted", &[("XEZIM_SENS_CHECK", "1")], &[]);
    let summary = checked
        .lines()
        .find(|l| l.starts_with("[SENS-CHECK]") && l.contains("run again"))
        .unwrap();
    let seen: u64 = summary
        .split('(')
        .nth(1)
        .and_then(|t| t.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("bad summary: {summary}"));
    assert!(seen > 0 && reruns >= seen, "{summary}");
    assert!(
        summary.contains(" seen to write, 0 with nothing to compare)"),
        "{summary}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sig_diff_mask_marks_exactly_the_changed_chunks() {
    use xezim::compiler::bytecode::{sig_diff_mask, sig_span_mask};
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for &width in &[1u32, 7, 63, 64, 65, 100, 128, 600, 1000, 4096, 5000, 70000] {
        for k in 0..3000 {
            let lo = (next() % (width as u64 + 64)) as u32;
            let d = match k % 3 {
                0 => next(),
                1 => next() & next() & next(),
                _ => 1u64 << (next() % 64),
            };
            // Reference: the one-bit span of every changed bit.
            let mut want = 0u64;
            for i in 0..64 {
                if (d >> i) & 1 != 0 {
                    want |= sig_span_mask(width, lo + i, 1);
                }
            }
            assert_eq!(
                sig_diff_mask(width, lo, d),
                want,
                "width {width} lo {lo} d {d:#x}"
            );
        }
        assert_eq!(sig_diff_mask(width, 5, 0), 0);
    }
}
