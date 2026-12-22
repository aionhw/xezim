//! §11.5.1: a blocking store to one bit of an element of an unpacked array,
//! `a[i][j] = v`, where the bit index `j` is known only at run time, runs as
//! bytecode, not once per bit on the interpreter. An `always_comb` that pads
//! each element of an unpacked array bit by bit (`tmp[i][j] = j < B ?
//! din[i][j] : 1'b0`, as a bus aligner widens its lanes) used to leave the
//! compiled loop for every bit it wrote. An x/z, negative or too large bit
//! index still writes nothing, also a 40-bit or 128-bit one whose low bits
//! are in range. The element index is evaluated before the bit index, and
//! also when the bit index then selects nothing, so a function call in it
//! runs once per store. An x or z stored into a bit or part of an element
//! of a 2-state array (`byte`, `int`, `bit [7:0]`) is stored as 0, by a
//! constant or a run-time index (§6.11.2). Elements with an ascending or
//! offset range
//! (`logic [0:7]`, `logic [8:1]`) still map each index to its bit. The
//! values are the ones Icarus 13 prints for this design, except `q2` after
//! the first edge: Icarus 13 writes bit 3 for the 128-bit index 2**64 + 3,
//! which §11.5.1 puts out of range (Verilator wraps out-of-range indices and
//! reads x as 0, so it is no reference here either); the
//! `[PROF] fallback_reason` lines (`--profile`) count the statements that
//! left compiled code.
use std::process::Command;

const DESIGN: &str = r#"
module top;
  localparam int N = 2, W = 40, B = 24;
  logic [B-1:0] din [N-1:0];
  logic [W-1:0] tmp [N-1:0];
  always_comb begin
    for (int i = 0; i < N; i++)
      for (int j = 0; j < W; j++)
        if (j < B) tmp[i][j] = din[i][j];
        else tmp[i][j] = 1'b0;
  end

  // Bit indices that select nothing (§11.5.1), then ones that do.
  logic clk = 0;
  logic [7:0] m [0:2];
  integer xi;
  int neg;
  logic [39:0] wide;
  logic [3:0] u;
  always @(posedge clk) begin
    m[1][xi] = 1'b0;
    m[2][neg] = 1'b1;
    m[0][wide] = 1'b1;
    m[0][u] = 1'b1;
  end

  // The element index is evaluated, before the bit index, also when the
  // bit index then selects nothing.
  logic [7:0] q [0:2];
  int calls = 0, order = 0, j20;
  logic [127:0] w128;
  function automatic int f(input int k);
    calls++;
    return k;
  endfunction
  function automatic int g(input int k);
    order = order * 10 + 1;
    return k;
  endfunction
  function automatic int h(input int k);
    order = order * 10 + 2;
    return k;
  endfunction
  always @(posedge clk) begin
    q[f(1)][j20] = 1'b1;
    q[g(0)][h(j20)] = 1'b1;
    q[2][w128] = 1'b1;
  end

  // x and z into an element of a 2-state array become 0 (§6.11.2).
  byte sb [0:1];
  int si [0:1];
  bit [7:0] sv [0:1];
  logic xv = 1'bx, zv = 1'bz;
  int jj = 2;
  always @(posedge clk) begin
    sb[1][jj] = xv;
    sb[1][5] = zv;
    si[1][jj + 8] = zv;
    si[1][4] = xv;
    si[1][jj +: 2] = {xv, 1'b1};
    sv[1][jj] = zv;
    sv[1][6] = xv;
  end

  // Ascending and offset element ranges map each index to its bit (§7.4.1).
  logic [7:0] src8 = 8'b1011_0010;
  logic [0:7] asc [0:1];
  logic [8:1] off [0:1];
  always_comb begin
    for (int j = 0; j < 8; j++) asc[1][j] = src8[j];
    for (int j = 1; j <= 8; j++) off[0][j] = src8[j - 1];
  end

  initial begin
    din[0] = 24'habcdef;
    din[1] = 24'h123456;
    m[0] = 8'h00;
    m[1] = 8'hff;
    m[2] = 8'h0f;
    for (int i = 0; i < 3; i++) q[i] = 8'h00;
    for (int i = 0; i < 2; i++) begin
      sb[i] = 8'hff;
      si[i] = -1;
      sv[i] = 8'hff;
    end
    for (int k = 0; k < 2; k++) begin
      sb[0][k] = xv;
      si[0][k + 4] = zv;
      sv[0][k] = zv;
    end
    sb[0][7] = zv;
    si[0][31] = xv;
    sv[0][7] = xv;
    xi = 'x;
    neg = -1;
    wide = 40'h1_0000_0003;
    u = 4'd9;
    j20 = 20;
    w128 = 128'h1_0000_0000_0000_0003;
    #1 $display("T| tmp0=%h tmp1=%h", tmp[0], tmp[1]);
    $display("T| asc1=%h off0=%h", asc[1], off[0]);
    din[1] = 24'h0f0f0f;
    #1 $display("T| tmp0=%h tmp1=%h", tmp[0], tmp[1]);
    clk = 1;
    #1 $display("T| m0=%h m1=%h m2=%h", m[0], m[1], m[2]);
    $display("T| q0=%h q1=%h q2=%h calls=%0d order=%0d", q[0], q[1], q[2], calls, order);
    $display("T| sb=%h %h si=%h %h sv=%h %h", sb[0], sb[1], si[0], si[1], sv[0], sv[1]);
    clk = 0;
    xi = 3;
    neg = 7;
    wide = 2;
    u = 5;
    j20 = 2;
    w128 = 3;
    #1 clk = 1;
    #1 $display("T| m0=%h m1=%h m2=%h", m[0], m[1], m[2]);
    $display("T| q0=%h q1=%h q2=%h calls=%0d order=%0d", q[0], q[1], q[2], calls, order);
    $finish;
  end
endmodule
"#;

#[test]
fn unpacked_element_bit_store_with_runtime_index_stays_compiled() {
    let dir = std::env::temp_dir().join(format!("xezim_elem_dyn_bit_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, DESIGN).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "--profile", "-s", "top"])
        .arg(&path)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "simulation failed:\n{text}");
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T| ")).collect();
    assert_eq!(
        lines,
        [
            "T| tmp0=0000abcdef tmp1=0000123456",
            "T| asc1=4d off0=b2",
            "T| tmp0=0000abcdef tmp1=00000f0f0f",
            "T| m0=00 m1=ff m2=0f",
            "T| q0=00 q1=00 q2=00 calls=1 order=12",
            "T| sb=7c db si=7fffffcf fffffbe7 sv=7c bb",
            "T| m0=24 m1=f7 m2=8f",
            "T| q0=04 q1=04 q2=08 calls=2 order=1212",
        ],
        "{text}"
    );
    let interpreted: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("[PROF] fallback_reason") && l.contains("blocking_target"))
        .collect();
    assert!(
        interpreted.is_empty(),
        "bit stores left compiled code:\n{}",
        interpreted.join("\n")
    );
}

/// §10.6.2: a forced element keeps its forced value under a store to one of
/// its bits, by a run-time or a constant bit index with a run-time element
/// index, until it is released; the store wakes no process waiting on the
/// element or its bit. Covered: an element of a small array, of a
/// 10,000-element array (one signal per element), of a 100,000-element
/// array (the packed memory), a 100-bit element and an array in a
/// submodule. After the release the element keeps the forced value until
/// the next store. The values are the ones Verilator 5.046 prints for the
/// same design with 2-element arrays in place of the large ones (it forces
/// no array of 1,000 elements or more, and Icarus 13 forces no array word).
#[test]
fn forced_element_keeps_its_value_under_a_runtime_bit_store() {
    let dir =
        std::env::temp_dir().join(format!("xezim_elem_dyn_bit_forced_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, FORCED_DESIGN).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--no-cache", "-s", "top"])
        .arg(&path)
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "simulation failed:\n{text}");
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("T|")).collect();
    assert_eq!(
        lines,
        [
            "T|forced a=80 c=80 bl=80 big=80 wd=0000000000000000000000080 u=80 g=80 w=0 2 2",
            "T|tick a=80 c=80 bl=80 big=80 wd=0000000000000000000000080 u=80 g=80 w=0 2 2",
            "T|released a=80 c=80 bl=80 big=80 wd=0000000000000000000000080 u=80 g=80 w=0 2 2",
            "T|tick2 a=84 c=84 bl=84 big=84 wd=0100000000000000000000080 u=84 g=84 w=1 3 3",
        ],
        "{text}"
    );
}

const FORCED_DESIGN: &str = r#"
module ch(input logic clk, input int i, j);
  logic [7:0] m [0:1];
  initial begin m[0] = 0; m[1] = 0; end
  always @(posedge clk) m[i][j] = 1'b1;
endmodule
module top;
  logic clk = 0; int i = 1, j = 2, w = 0, w0 = 0, wc = 0;
  logic [7:0] a [0:1], c [0:1], g;
  logic [7:0] bl [0:9999];
  logic [7:0] big [0:99999];
  logic [99:0] wd [0:1];
  ch u(clk, i, j);
  always @(posedge clk) begin
    a[i][j] = 1'b1; c[i][2] = 1'b1;
    bl[i * 5000][j] = 1'b1; big[i * 50000][j] = 1'b1; wd[i][j + 90] = 1'b1;
  end
  always @(posedge a[1][2]) w++;
  always @(a[1]) w0++;
  always @(c[1]) wc++;
  always @* g = a[1] | c[1];
  task sh(string s);
    $display("T|%s a=%h c=%h bl=%h big=%h wd=%h u=%h g=%h w=%0d %0d %0d",
             s, a[1], c[1], bl[5000], big[50000], wd[1], u.m[1], g, w, w0, wc);
  endtask
  task tick; #1 clk = 1; #1 clk = 0; endtask
  initial begin
    foreach (a[k]) begin a[k] = 0; c[k] = 0; wd[k] = 0; end
    bl[5000] = 0; big[50000] = 0;
    #1;
    force a[1] = 8'h80; force c[1] = 8'h80; force bl[5000] = 8'h80; force big[50000] = 8'h80;
    force wd[1] = 100'h80; force u.m[1] = 8'h80;
    #1 sh("forced");
    tick; sh("tick");
    release a[1]; release c[1]; release bl[5000]; release big[50000]; release wd[1]; release u.m[1];
    #1 sh("released");
    tick; sh("tick2");
    $finish;
  end
endmodule
"#;
