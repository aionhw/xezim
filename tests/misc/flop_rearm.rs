//! §4.9.4, §9.2.2.4, §10.4.2: an edge-triggered block that the edge gate
//! skips while none of its inputs changed must run again once something
//! else changes what it writes: a store from another process, a store of
//! some of its bits, a release of part of a forced output. Its own stores
//! and NBAs leave it asleep, so an idle bank of flops stays skipped.
use xezim::simulate;

fn t_lines(sim: &xezim::compiler::Simulator) -> Vec<String> {
    sim.output
        .iter()
        .map(|o| o.message.trim_end().to_string())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000_000).expect("sim");
    assert_eq!(t_lines(&sim), expected);
}

/// A temporary directory holding `files`, removed by the caller.
fn temp_dir_with(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_flop_rearm_{tag}_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    for (name, text) in files {
        std::fs::write(dir.join(name), text).expect("write temporary file");
    }
    dir
}

/// A bit store at a run-time index, a store from a task, a part-select
/// store, a store into a wide vector and a member store into the outputs of
/// flops whose input stays 0: the next edge puts 0 back. Expected values from
/// Icarus and Verilator, which agree.
#[test]
fn stores_from_another_process_wake_skipped_flops() {
    const SRC: &str = r#"
module top;
  logic clk = 0; logic [3:0] d = 4'h0, a4, a7, b4; logic [99:0] w = 0, wq; int i = 1;
  typedef struct packed { logic [1:0] x, y; } p_t;
  p_t s;
  always @(posedge clk) a4 <= d;
  always @(posedge clk) a7 <= d;
  always @(posedge clk) b4 = d;
  always @(posedge clk) wq <= w;
  always @(posedge clk) s <= d;
  task tick(); #1 clk = 1; #1 clk = 0; endtask
  task poke(); a7 = 4'h5; endtask
  initial begin
    repeat (5) tick();
    a4[i] = 1; poke(); b4[3:2] = 2'b11; wq[i + 90] = 1'b1; s.x = 2'b10;
    $display("T|poked a4=%h a7=%h b4=%h wq=%h s=%b", a4, a7, b4, wq, s);
    #1 tick();
    $display("T|tick1 a4=%h a7=%h b4=%h wq=%h s=%b", a4, a7, b4, wq, s);
    tick();
    $display("T|tick2 a4=%h a7=%h b4=%h wq=%h s=%b", a4, a7, b4, wq, s);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|poked a4=2 a7=5 b4=c wq=0080000000000000000000000 s=1000",
            "T|tick1 a4=0 a7=0 b4=0 wq=0000000000000000000000000 s=0000",
            "T|tick2 a4=0 a7=0 b4=0 wq=0000000000000000000000000 s=0000",
        ],
    );
}

/// A bit store and a whole store into two idle flops' outputs. Icarus and
/// Verilator agree.
#[test]
fn bit_and_whole_stores_wake_skipped_flops() {
    const SRC: &str = r#"
`timescale 1ns/1ns
module top;
  logic clk = 0; logic [3:0] d = 4'h0, a4, a7; int i = 1;
  always @(posedge clk) a4 <= d;
  always @(posedge clk) a7 <= d;
  task tick(); #1 clk = 1; #1 clk = 0; endtask
  initial begin
    repeat (5) tick();
    a4[i] = 1; a7 = 4'h5; #1 tick(); tick();
    $display("T|a4=%h a7=%h", a4, a7); $finish;
  end
endmodule
"#;
    check(SRC, &["T|a4=0 a7=0"]);
}

/// The release of part of a forced flop output (#2383): the next edge
/// stores the input into the released bits. Icarus and Verilator agree.
#[test]
fn part_release_wakes_its_flop() {
    const SRC: &str = r#"
typedef struct packed { logic [1:0] x, y; } p_t;
module top;
  logic clk = 0; logic [3:0] d = 0, v; p_t tm;
  always @(posedge clk) tm <= d;
  always @(posedge clk) v <= d;
  task tick; #1 clk = 1; #1 clk = 0; endtask
  initial begin
    d = 4'ha; tick;
    force tm.x = 2'b11; force tm.y = 2'b00; force v[3:2] = 2'b01; force v[0] = 1'b1;
    tick; $display("T|forced tm=%b v=%b", tm, v);
    release tm.x; release v[3:2]; #0 $display("T|released tm=%b v=%b", tm, v);
    tick; $display("T|tick tm=%b v=%b", tm, v);
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|forced tm=1100 v=0111",
            "T|released tm=1100 v=0111",
            "T|tick tm=1000 v=1011",
        ],
    );
}

/// A flop's own NBA, blocking store and delayed NBA leave it asleep; a poke
/// in the same time step before or after its NBA lands, a poke between a
/// delayed NBA and its landing, a store into bits two blocks write, a store
/// into a register a task writes, and a whole or part force and release
/// wake it. Expected values from Icarus (Verilator agrees but for a race in
/// the `pk` line).
#[test]
fn own_writes_leave_a_flop_asleep_and_other_stores_wake_it() {
    const SRC: &str = r#"
module top;
  logic clk = 0; logic [3:0] d = 4'h5;
  logic [3:0] q1 = 0, q2 = 0, q3 = 0, q5 = 0, q6 = 0; logic [7:0] r4 = 0;
  always @(posedge clk) q1 <= d;
  always @(posedge clk) q2 <= #2 d;
  always @(posedge clk) r4[3:0] <= d;
  always @(posedge clk) r4[7:4] <= ~d;
  task setq3; q3 <= d; endtask
  always @(posedge clk) setq3();
  always @(posedge clk) q5 <= d;
  always @(posedge clk) q6 = d;
  task tick; #5 clk = 1; #5 clk = 0; endtask
  task show(string s); $display("T|%-5s t=%0t q1=%h q2=%h r4=%h q3=%h q5=%h q6=%h", s, $time, q1, q2, r4, q3, q5, q6); endtask
  initial begin
    tick; tick; show("init");
    // a poke in the same time step before and after the block's own NBA lands
    d = 4'h6; #5 clk = 1; #0 q1 = 4'h0; @(q1) q1 = 4'h9; show("pk"); #5 clk = 0; show("pk0");
    tick; show("pk1"); tick; show("pk2");
    // a delayed own NBA with a poke in between, then one after it lands
    #5 clk = 1; #1 q2 = 4'h0; show("dl1"); #2 show("dl3"); q2 = 4'hf; #2 clk = 0; show("dl5");
    tick; show("dl6"); #2 show("dl8"); tick; show("dl9");
    // two blocks writing different bits of one register; a block writing through a task
    r4 = 8'h00; q3 = 4'h0; q6 = 4'h0; show("pr"); tick; show("pr1"); r4[3:0] = 4'h0; tick; show("pr2"); tick; show("pr3");
    // force and release of the register, whole and in part
    force q5 = 4'h0; show("f"); tick; show("f1"); release q5; show("r"); tick; show("r1");
    force q5[1:0] = 2'b01; show("fp"); tick; show("fp1"); release q5[1:0]; show("rp"); tick; show("rp1");
    force q6 = 4'h0; tick; release q6; show("r6"); tick; show("r6a");
    $finish;
  end
endmodule
"#;
    check(
        SRC,
        &[
            "T|init  t=20 q1=5 q2=5 r4=a5 q3=5 q5=5 q6=5",
            "T|pk    t=25 q1=9 q2=5 r4=96 q3=6 q5=6 q6=6",
            "T|pk0   t=30 q1=9 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|pk1   t=40 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|pk2   t=50 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|dl1   t=56 q1=6 q2=0 r4=96 q3=6 q5=6 q6=6",
            "T|dl3   t=58 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|dl5   t=60 q1=6 q2=f r4=96 q3=6 q5=6 q6=6",
            "T|dl6   t=70 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|dl8   t=72 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|dl9   t=82 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|pr    t=82 q1=6 q2=6 r4=00 q3=0 q5=6 q6=0",
            "T|pr1   t=92 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|pr2   t=102 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|pr3   t=112 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|f     t=112 q1=6 q2=6 r4=96 q3=6 q5=0 q6=6",
            "T|f1    t=122 q1=6 q2=6 r4=96 q3=6 q5=0 q6=6",
            "T|r     t=122 q1=6 q2=6 r4=96 q3=6 q5=0 q6=6",
            "T|r1    t=132 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|fp    t=132 q1=6 q2=6 r4=96 q3=6 q5=5 q6=6",
            "T|fp1   t=142 q1=6 q2=6 r4=96 q3=6 q5=5 q6=6",
            "T|rp    t=142 q1=6 q2=6 r4=96 q3=6 q5=5 q6=6",
            "T|rp1   t=152 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
            "T|r6    t=162 q1=6 q2=6 r4=96 q3=6 q5=6 q6=0",
            "T|r6a   t=172 q1=6 q2=6 r4=96 q3=6 q5=6 q6=6",
        ],
    );
}

/// Element stores and `$readmemh` into memories that edge blocks write, in
/// the signal table and in the packed memory, in the top module and an
/// instance: the next edge stores the input again. Expected values from
/// Icarus (Verilator does not load the file into these arrays).
#[test]
fn memory_stores_wake_their_writers() {
    const SRC: &str = r#"
module sm(input logic clk, input logic [16:0] a, input logic [7:0] d);
  logic [7:0] m [0:15];
  logic [7:0] mb [0:131071];
  always @(posedge clk) m[a[3:0]] <= d;
  always @(posedge clk) mb[a] <= d;
endmodule
module top;
  logic clk = 0; logic [16:0] a = 1; logic [7:0] d = 8'h11;
  logic [7:0] ms [0:15];
  logic [7:0] mb [0:131071];
  sm u(clk, a, d);
  always @(posedge clk) ms[a[3:0]] <= d;
  always @(posedge clk) mb[a] <= d;
  task tick; #1 clk = 1; #1 clk = 0; endtask
  task show(string s);
    $display("T|%s ms=%h mb=%h um=%h umb=%h", s, ms[1], mb[1], u.m[1], u.mb[1]);
  endtask
  initial begin
    repeat (5) tick;
    show("run");
    ms[1] = 8'hee; mb[1] = 8'hee; u.m[1] = 8'hee; u.mb[1] = 8'hee; #0 show("poke");
    tick; show("tick1");
    $readmemh("@HEX@", ms); $readmemh("@HEX@", mb); $readmemh("@HEX@", u.m);
    $readmemh("@HEX@", u.mb); #0 show("readmem");
    tick; show("tick2");
    $finish;
  end
endmodule
"#;
    let dir = temp_dir_with("mem", &[("arm_mem.hex", "55\n66\n")]);
    let hex = dir.join("arm_mem.hex");
    let src = SRC.replace("@HEX@", hex.to_str().unwrap());
    check(
        &src,
        &[
            "T|run ms=11 mb=11 um=11 umb=11",
            "T|poke ms=ee mb=ee um=ee umb=ee",
            "T|tick1 ms=11 mb=11 um=11 umb=11",
            "T|readmem ms=66 mb=66 um=66 umb=66",
            "T|tick2 ms=11 mb=11 um=11 umb=11",
        ],
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A bank of 16 flops whose input changes every tenth edge: each flop's own
/// NBA does not wake it again, so the gate skips 1798 of the bank's fires,
/// as it did before stores woke flops (1598 when the own NBA woke it). A
/// floor: skipping more is fine.
#[test]
fn own_writes_keep_an_idle_bank_skipped() {
    const SRC: &str = r#"
module rcell(input logic clk, input logic [7:0] d, output logic [7:0] q);
  always_ff @(posedge clk) q <= d;
endmodule
module top;
  logic clk = 0; logic [7:0] d = 0; logic [7:0] x = 0; int cyc = 0;
  logic [7:0] q [16];
  for (genvar g = 0; g < 16; g++) begin : rf
    rcell c(clk, d ^ 8'(g), q[g]);
  end
  always @(posedge clk) begin cyc <= cyc + 1; if (cyc % 10 == 0) d <= d + 1; end
  initial begin
    repeat (1000) begin #1 clk = 1; #1 clk = 0; end
    for (int k = 0; k < 16; k++) x = x ^ q[k];
    $display("T|x=%h d=%h", x, d);
    $finish;
  end
endmodule
"#;
    let dir = temp_dir_with("bank", &[("bank.sv", SRC)]);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args([
            dir.join("bank.sv").to_str().unwrap(),
            "--profile",
            "--no-cache",
        ])
        .output()
        .expect("run the bank");
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "bank failed:\n{text}");
    assert!(text.contains("T|x=00 d=64"), "wrong answer:\n{text}");
    let skips = text
        .split("armed-fast-skips=")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("no skip count:\n{text}"));
    assert!(
        skips >= 1798,
        "the gate skipped {skips} fires, want at least 1798"
    );
}

/// The edge gate in each of its modes: armed (the default), comparing
/// input values only (`XEZIM_ARMED_EDGE=0`) and armed with the value
/// check (`XEZIM_ARMED_EDGE_SHADOW=1`). In the two value modes a flop whose
/// output another process stored into skipped its next edges, as its
/// inputs had not changed. Expected values from Icarus.
#[test]
fn stores_wake_skipped_flops_in_every_gate_mode() {
    const SRC: &str = r#"
// idle flops, each written once by another process after many idle edges
module fl(input logic clk, input logic [7:0] d, output logic [7:0] q);
  always @(posedge clk) q <= d;
endmodule
module fe(input logic clk, en, input logic [7:0] d, output logic [7:0] q);
  always_ff @(posedge clk) if (en) q <= d;
endmodule
module fr(input logic clk, rst_n, input logic [7:0] d, output logic [7:0] q, r);
  always @(posedge clk or negedge rst_n)
    if (!rst_n) begin q <= 0; r <= 1; end else begin q <= d; r <= q; end
endmodule
module top;
  logic clk = 0, rst_n = 0, en = 1; logic [7:0] d = 8'h5a, q; wire [7:0] q0, q1, q2, r2;
  fl a(clk, d, q0); fe b(clk, en, d, q1); fr c(clk, rst_n, d, q2, r2);
  always @(posedge clk) q <= d;
  task tick; #5 clk = 1; #5 clk = 0; endtask
  initial begin
    #2 rst_n = 1; repeat (20) tick;
    q = 8'h11; a.q = 8'h12; b.q = 8'h13; c.q = 8'h14; #1 $display("T|1 %h %h %h %h %h", q, q0, q1, q2, r2);
    tick; $display("T|2 %h %h %h %h %h", q, q0, q1, q2, r2); tick; $display("T|3 %h %h", q2, r2);
    repeat (20) tick; q[3] = 0; a.q[7:4] = 0; b.q[0] = 1; c.r = 0;
    tick; $display("T|4 %h %h %h %h %h", q, q0, q1, q2, r2);
    en = 0; repeat (9) tick; b.q = 8'h77; tick; $display("T|5 %h", q1); en = 1; tick; $display("T|6 %h", q1);
    repeat (9) tick; force q = 8'hee; tick; release q; $display("T|7 %h", q); tick; $display("T|8 %h", q);
    $finish;
  end
endmodule
"#;
    const WANT: &[&str] = &[
        "T|1 11 12 13 14 5a",
        "T|2 5a 5a 5a 5a 14",
        "T|3 5a 5a",
        "T|4 5a 5a 5a 5a 5a",
        "T|5 77",
        "T|6 5a",
        "T|7 ee",
        "T|8 5a",
    ];
    let dir = temp_dir_with("modes", &[("modes.sv", SRC)]);
    for mode in [
        None,
        Some(("XEZIM_ARMED_EDGE", "0")),
        Some(("XEZIM_ARMED_EDGE_SHADOW", "1")),
    ] {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"));
        cmd.args([dir.join("modes.sv").to_str().unwrap(), "--no-cache"])
            .env_remove("XEZIM_ARMED_EDGE")
            .env_remove("XEZIM_ARMED_EDGE_SHADOW");
        if let Some((k, v)) = mode {
            cmd.env(k, v);
        }
        let out = cmd.output().expect("run the flops");
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(out.status.success(), "{mode:?} failed:\n{text}");
        let got: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
        assert_eq!(got, WANT, "{mode:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
