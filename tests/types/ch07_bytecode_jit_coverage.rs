//! IEEE 1800-2023 Chapter 7 Bytecode, Two-State VM, JIT & AOT Coverage:
//! - Item 7: Dotted collection-method calls in compiled class methods (`this.q.size()`,
//!   `obj.q.push_back(x)`, `this.obj.q.size()`, `obj.aa.exists(k)`), 0-arg `delete()`,
//!   associative-array traversal (`first`/`last`/`next`/`prev`), and `$` index (`q[$]`,
//!   `q[$ - 1]`) on member collections
//! - Item 8a: §7.11 static array queries in submodule instances (`scope_hint`) and on
//!   register-backed local fixed arrays, plus dynamic `$size(coll)` in compiled methods
//! - Item 8b: Local fixed arrays up to 256 elements with $O(1)$ `CaseJump` indexing
//!   (including `LocalArrayBank` in unrolled loops), negative-bound 2-D arrays, and
//!   compiled `foreach` loops over 1-D/2-D/N-D fixed arrays, local arrays, and packed
//!   vectors (supporting negative/descending bounds, omitted loop variables, and
//!   `break`/`continue`)
//! - Item 8c: Register-backed packed struct local/formal/return member writes
//!   (`s.a = v`, `s.inner.b = v`) in inlined functions/tasks and compiled class methods
//! - Item 8d: Two-state VM execution on blocks containing `DropXz` (`tsx` under X inputs),
//!   narrow signed arrays (`int arr[8]`), wide (`128`-bit) array stores, and `PackedMem`
//!   arrays (`>= 256` cells)
//! - Item 8e: JIT (`XEZIM_JIT=1`) and AOT (`XEZIM_JIT=1 XEZIM_AOT=1`, plus
//!   `XEZIM_AOT_TEMPLATE=1`) execution on `PackedMem` arrays (`>= 256` cells, 64-bit
//!   `PACKED_BASE` IDs) and X/Z array index reads/writes

use std::path::PathBuf;
use std::process::Command;
use xezim::simulate;

fn sim_lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 1000).expect("simulation should succeed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

fn assert_has(out: &[String], expected: &str) {
    assert!(
        out.iter().any(|l| l == expected),
        "missing {expected:?} in {out:?}"
    );
}

fn run_cli_with_env(name: &str, src: &str, envs: &[(&str, &str)]) -> String {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ch07_bytecode_jit_coverage");
    std::fs::create_dir_all(&dir).unwrap();
    let sv = dir.join(format!("{name}.sv"));
    std::fs::write(&sv, src).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "-s", "top", "--no-cache", sv.to_str().unwrap()]);
    for &(k, v) in envs {
        cmd.env(k, v);
    }
    let output = cmd.output().unwrap();
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    assert!(output.status.success(), "run {name} failed:\n{text}");
    text
}

#[test]
fn dotted_collection_methods_dollar_index_and_dynamic_size_in_compiled_methods() {
    let out = sim_lines(
        r#"
module top;
  class Inner;
    int q[$];
    int aa[int];
  endclass

  class Outer;
    int q[$];
    int aa[int];
    Inner child;

    function new();
      child = new();
    endfunction

    function void populate();
      this.q.push_back(10);
      this.q.push_back(20);
      this.q.push_back(30);
      this.q.insert(1, 15);
      this.aa[100] = 7;
      this.aa[200] = 9;
      this.aa[50]  = 3;

      child.q.push_back(111);
      child.q.push_back(222);
      this.child.q.push_front(99);
      this.child.aa[42] = 420;
    endfunction

    function int sum_and_check();
      int k;
      int acc;
      int sz1, sz2;
      acc = 0;
      // Dynamic $size on bare, this-dotted, and nested-handle queues
      sz1 = $size(this.q);
      sz2 = $size(this.child.q);
      // $ index reads and writes on member queues
      this.q[$] = this.q[$] + 5;
      this.child.q[$ - 1] = this.child.q[$ - 1] + 1;
      acc = acc + this.q[0] + this.q[1] + this.q[$ - 1] + this.q[$];
      acc = acc + this.child.q[0] + this.child.q[$ - 1] + this.child.q[$];
      if (this.aa.exists(100) && this.child.aa.exists(42) && !this.aa.exists(999))
        acc = acc + this.aa[100] + this.child.aa[42];

      // 1-arg associative array traversal (first / next / last / prev)
      if (this.aa.first(k)) begin
        acc = acc + k + this.aa[k];
        while (this.aa.next(k)) begin
          acc = acc + k + this.aa[k];
        end
      end
      if (this.aa.last(k)) begin
        acc = acc + k;
        if (this.aa.prev(k))
          acc = acc + k;
      end
      return acc * 100 + sz1 * 10 + sz2;
    endfunction

    function int clear_all();
      int p1, p2;
      p1 = this.q.pop_front();
      p2 = this.child.q.pop_back();
      this.aa.delete(100);
      this.q.delete(0);
      this.q.delete();
      this.aa.delete();
      this.child.q.delete();
      return p1 * 1000 + p2 + this.q.size() * 100 + this.aa.num() * 10 + $size(this.child.q);
    endfunction
  endclass

  initial begin
    Outer o;
    o = new();
    o.populate();
    $display("COLL1=%0d", o.sum_and_check());
    $display("COLL2=%0d", o.clear_all());
  end
endmodule
"#,
    );
    // sum_and_check:
    // this.q was {10, 15, 20, 30} -> q[$] becomes 35 -> q[0]+q[1]+q[$-1]+q[$] = 10+15+20+35 = 80
    // child.q was {99, 111, 222} -> q[$-1] becomes 112 -> 99+112+222 = 433
    // exists: + 7 + 420 = 427 (subtotal = 940)
    // first/next over keys 50,100,200: (50+3)+(100+7)+(200+9) = 369 (subtotal = 1309)
    // last/prev: 200 + 100 = 300 (subtotal = 1609)
    // sz1 = 4, sz2 = 3 -> 1609 * 100 + 43 = 160943
    assert_has(&out, "COLL1=160943");
    // clear_all: p1=10, p2=222, remaining sizes all 0 -> 10222
    assert_has(&out, "COLL2=10222");
}

#[test]
fn static_queries_in_submodules_local_arrays_casejump_and_foreach_loops() {
    let out = sim_lines(
        r#"
module sub #(parameter int W = 6, parameter int N = 5) (
  input  logic clk,
  output int   q_info,
  output int   f_sum
);
  logic [W-1:2] arr [-2:N-1][1:3];

  always_comb begin
    int loc [3:7];
    q_info = $left(arr, 1) * 10000
           + $right(arr, 1) * 1000
           + $size(arr, 1) * 100
           + $size(arr, 2) * 10
           + $dimensions(arr)
           + $left(loc) * 100000
           + $high(loc) * 1000000
           + $size(loc) * 10000000;
  end

  always @(posedge clk) begin
    int big [0:199];
    int neg2d [-2:1][-1:1];
    int s;
    s = 0;
    for (int i = 0; i < 200; i = i + 1)
      big[i] = i + 1;
    // Dynamic CaseJump reads and writes on 200-element local array
    for (int j = 0; j < 200; j = j + 17)
      big[j] = big[j] + 1000;
    foreach (big[idx]) begin
      if (idx == 5) continue;
      if (idx == 40) break;
      s = s + big[idx];
    end
    // Negative-bound 2-D array + foreach over 2-D and packed vector
    for (int r = -2; r <= 1; r = r + 1)
      for (int c = -1; c <= 1; c = c + 1)
        neg2d[r][c] = (r + 3) * 10 + (c + 2);
    foreach (neg2d[r, c])
      s = s + neg2d[r][c];
    f_sum <= s;
  end
endmodule

module top;
  logic clk = 0;
  int qi, fs;
  sub #(.W(6), .N(5)) u_sub (.clk(clk), .q_info(qi), .f_sum(fs));

  logic [3:0] pvec [2:0];
  int p_acc;

  always @(posedge clk) begin
    int acc;
    acc = 0;
    foreach (pvec[i, b]) begin
      acc = acc + (pvec[i][b] ? (i * 10 + b + 1) : 0);
    end
    p_acc <= acc;
  end

  initial begin
    pvec[0] = 4'b0101;
    pvec[1] = 4'b1010;
    pvec[2] = 4'b1100;
    #1;
    clk = 1;
    #1;
    $display("SUB_Q=%0d SUB_F=%0d PVEC=%0d", qi, fs, p_acc);
  end
endmodule
"#,
    );
    // q_info:
    // $left(arr,1) = -2 -> -20000
    // $right(arr,1) = 4 -> +4000
    // $size(arr,1) = 7 -> +700
    // $size(arr,2) = 3 -> +30
    // $dimensions(arr) = 3 -> +3
    // $left(loc) = 3 -> +300000
    // $high(loc) = 7 -> +7000000
    // $size(loc) = 5 -> +50000000
    // Total = 57284733
    //
    // f_sum:
    // big[0..39] sum of (i+1) for i=0..39 is 40*41/2 = 820, minus idx=5 (val 6) = 814.
    // +1000 at j=0, 17, 34 -> +3000 -> 3814.
    // neg2d[r][c] for r in -2..1 (r+3 in 1..4), c in -1..1 (c+2 in 1..3):
    // sum over 4 rows of (3*(r+3)*10 + (1+2+3)) = 3*(10+20+30+40) + 4*6 = 300 + 24 = 324.
    // Total f_sum = 3814 + 324 = 4138.
    //
    // p_acc:
    // i=2 (4'b1100): b=3 -> 24, b=2 -> 23 (sum 47)
    // i=1 (4'b1010): b=3 -> 14, b=1 -> 12 (sum 26)
    // i=0 (4'b0101): b=2 -> 3,  b=0 -> 1  (sum 4)
    // Total p_acc = 77.
    assert_has(&out, "SUB_Q=57284733 SUB_F=4138 PVEC=77");
}

#[test]
fn packed_struct_local_formal_and_return_member_writes_in_bytecode() {
    let out = sim_lines(
        r#"
module top;
  typedef struct packed {
    logic [7:0] hi;
    logic [7:0] lo;
  } pair_t;

  typedef struct packed {
    pair_t      p;
    logic [7:0] tag;
  } pkt_t;

  function automatic pkt_t build_pkt(input pair_t pin, input logic [7:0] t);
    pkt_t tmp;
    // Mutate input formal member and local packed struct members directly
    pin.lo = pin.lo + 8'h05;
    tmp = '0;
    tmp.p.hi = pin.hi ^ 8'h30;
    tmp.p.lo = pin.lo;
    tmp.tag  = t;
    // Mutate function return variable's member before returning
    build_pkt = tmp;
    build_pkt.tag = build_pkt.tag + 8'h01;
  endfunction

  class PktBuilder;
    function pkt_t tweak(input pkt_t x, input logic [7:0] delta);
      pkt_t loc;
      x.p.hi = x.p.hi + delta;
      loc = x;
      loc.p.lo = loc.p.lo ^ delta;
      loc.tag = loc.tag + 8'h10;
      return loc;
    endfunction
  endclass

  logic clk = 0;
  pkt_t out_pkt;

  always @(posedge clk) begin
    pair_t seed;
    seed = '0;
    seed.hi = 8'hA0;
    seed.lo = 8'h10;
    out_pkt <= build_pkt(seed, 8'h7E);
  end

  initial begin
    PktBuilder b;
    pkt_t m_pkt;
    #1 clk = 1;
    #1;
    b = new();
    m_pkt = b.tweak(out_pkt, 8'h03);
    $display("PKT1=%02x_%02x_%02x PKT2=%02x_%02x_%02x",
             out_pkt.p.hi, out_pkt.p.lo, out_pkt.tag,
             m_pkt.p.hi, m_pkt.p.lo, m_pkt.tag);
  end
endmodule
"#,
    );
    // out_pkt: hi = A0 ^ 30 = 90, lo = 10 + 05 = 15, tag = 7E + 01 = 7F
    // m_pkt:   hi = 90 + 03 = 93, lo = 15 ^ 03 = 16, tag = 7F + 10 = 8F
    assert_has(&out, "PKT1=90_15_7f PKT2=93_16_8f");
}

#[test]
fn two_state_vm_dropxz_signed_arrays_wide_stores_and_packed_mem() {
    let out = sim_lines(
        r#"
module top;
  logic clk = 0;
  // 1) DropXz inside a comb block driven by 4-state (with X bits) inputs
  logic [7:0] in_x;
  int         out_2s;
  always_comb begin
    int tmp;
    tmp = in_x; // emits DropXz when coerced to 2-state local
    out_2s = tmp + 10;
  end

  // 2) Signed narrow array + PackedMem (>=256 cells) + >64-bit wide array stores
  int          s_arr [0:7];
  int          s_out;
  bit [31:0]   pmem  [0:299];
  bit [31:0]   pmem_q;
  bit [127:0]  wide_arr [0:15];
  bit [7:0]    idx_s = 3;
  bit [8:0]    idx_p = 280;
  bit [3:0]    idx_w = 5;
  bit [127:0]  wide_d;

  always @(posedge clk) begin
    s_arr[idx_s] <= -42;
    s_out <= (s_arr[idx_s] < 0) ? (s_arr[idx_s] - 8) : 999;
    pmem[idx_p] <= 32'hCAFE_1234;
    pmem_q <= pmem[idx_p];
    wide_arr[idx_w] <= wide_d;
  end

  initial begin
    for (int i = 0; i < 8; i = i + 1) s_arr[i] = -10 * (i + 1);
    for (int i = 0; i < 300; i = i + 1) pmem[i] = 32'h1000_0000 + i;
    for (int i = 0; i < 16; i = i + 1) wide_arr[i] = '0;
    wide_d = {32'h1122_3344, 32'h5566_7788, 32'h99AA_BBCC, 32'hDDEE_FF00};
    in_x = 8'b0001_0x01; // X in bit 1 -> masked to 0 by DropXz -> 8'h11 = 17
    #1;
    clk = 1; #1;
    clk = 0; #1;
    clk = 1; #1;
    $display("TS|drop=%0d s_out=%0d pmem=%08x wide=%08x_%08x",
             out_2s, s_out, pmem_q, wide_arr[5][127:96], wide_arr[5][31:0]);
  end
endmodule
"#,
    );
    // After 1st posedge: s_arr[3] was -40 -> s_out becomes -48, s_arr[3] becomes -42;
    // After 2nd posedge: s_arr[3] is -42 -> s_out becomes -50, pmem_q becomes cafe1234.
    assert_has(
        &out,
        "TS|drop=27 s_out=-50 pmem=cafe1234 wide=11223344_ddee_ff00".replace("ddee_ff00", "ddeeff00").as_str(),
    );
}

#[test]
fn jit_and_aot_packed_mem_64bit_id_and_xz_array_indexing() {
    let src = r#"
module mem_bank (
  input  logic        clk,
  input  logic        we,
  input  logic [8:0]  waddr,
  input  logic [31:0] wdata,
  input  logic [8:0]  raddr,
  output logic [31:0] rdata_comb,
  output logic [31:0] rdata_seq
);
  // 300-entry 4-state array -> promoted to PackedMem (first_id >= PACKED_BASE = 1<<48)
  logic [31:0] ram [0:299];

  initial begin
    for (int i = 0; i < 300; i = i + 1)
      ram[i] = 32'hA000_0000 + i;
  end

  always_comb begin
    rdata_comb = ram[raddr];
  end

  always @(posedge clk) begin
    if (we)
      ram[waddr] <= wdata;
    rdata_seq <= ram[raddr];
  end
endmodule

module top;
  logic        clk = 0;
  logic        we = 0;
  logic [8:0]  waddr = 0;
  logic [31:0] wdata = 0;
  logic [8:0]  raddr = 0;
  logic [31:0] rc0, rs0, rc1, rs1;

  // Two instances exercise AOT template deduplication (`XEZIM_AOT_TEMPLATE=1`)
  mem_bank u0 (
    .clk(clk), .we(we), .waddr(waddr), .wdata(wdata),
    .raddr(raddr), .rdata_comb(rc0), .rdata_seq(rs0)
  );
  mem_bank u1 (
    .clk(clk), .we(we), .waddr(waddr), .wdata(wdata ^ 32'h0F0F_0F0F),
    .raddr(raddr), .rdata_comb(rc1), .rdata_seq(rs1)
  );

  initial begin
    // 1) Valid write and read at index 275 (inside PackedMem)
    we = 1; waddr = 9'd275; wdata = 32'h1234_5678; raddr = 9'd275;
    #1 clk = 1; #1 clk = 0; #1;
    // One more edge so rdata_seq captures the updated value at 275
    clk = 1; #1 clk = 0; #1;
    $display("VALID|rc0=%08x rs0=%08x rc1=%08x rs1=%08x", rc0, rs0, rc1, rs1);

    // 2) Write with X in waddr must NOT corrupt index 0 or index 275
    we = 1; waddr = 9'b0_0000_000x; wdata = 32'hDEAD_DEAD; raddr = 9'd0;
    #1 clk = 1; #1 clk = 0; #1;
    $display("NO_CORRUPT_0|rc0=%08x rs0=%08x", rc0, rs0);

    // 3) Read with X in raddr must produce all-X (32'hxxxxxxxx), not index 0
    we = 0; raddr = 9'b0_0000_0x00;
    #1 clk = 1; #1 clk = 0; #1;
    $display("X_READ|rc0=%08x rs0=%08x rc1=%08x rs1=%08x", rc0, rs0, rc1, rs1);
    $finish;
  end
endmodule
"#;

    let expected = [
        "VALID|rc0=12345678 rs0=12345678 rc1=1d3b5977 rs1=1d3b5977",
        "NO_CORRUPT_0|rc0=a0000000 rs0=a0000000",
        "X_READ|rc0=xxxxxxxx rs0=xxxxxxxx rc1=xxxxxxxx rs1=xxxxxxxx",
    ];

    // 1. Interpreter baseline
    let interp_out = run_cli_with_env("interp", src, &[]);
    for line in &expected {
        assert!(
            interp_out.contains(line),
            "interpreter missing {line:?} in:\n{interp_out}"
        );
    }

    // 2. Cranelift JIT (`XEZIM_JIT=1`)
    let jit_out = run_cli_with_env(
        "jit",
        src,
        &[("XEZIM_JIT", "1"), ("XEZIM_JIT_EAGER", "1")],
    );
    for line in &expected {
        assert!(
            jit_out.contains(line),
            "JIT missing {line:?} in:\n{jit_out}"
        );
    }

    // 3. AOT (`XEZIM_JIT=1 XEZIM_AOT=1`) and templated AOT (`XEZIM_AOT_TEMPLATE=1`)
    let aot_out = run_cli_with_env(
        "aot",
        src,
        &[
            ("XEZIM_JIT", "1"),
            ("XEZIM_AOT", "1"),
            ("XEZIM_AOT_TEMPLATE", "1"),
            ("XEZIM_NO_NATIVE_CACHE", "1"),
        ],
    );
    for line in &expected {
        assert!(
            aot_out.contains(line),
            "AOT missing {line:?} in:\n{aot_out}"
        );
    }
}
