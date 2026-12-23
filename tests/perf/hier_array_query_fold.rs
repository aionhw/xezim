//! §20.7, §20.6.2, §23.6: an array query (`$size`, `$left`, `$right`,
//! `$low`, `$high`, `$increment`, `$dimensions`, `$unpacked_dimensions`)
//! or `$bits` of a fixed variable named through the hierarchy folds to what
//! its declaration gives, in its own instance's parameters, as one of a
//! local name does. A process loop whose condition asks one compiles; it
//! ran in the interpreter, which was slow for a loop that clears a large
//! memory. Through an instance, a generate block or an instance array, an
//! interface instance, and an absolute path from one of several tops. A
//! dynamic array, queue, associative array or string, a dimension given by
//! a variable, and a path from a variable (a virtual interface, a class
//! handle, a struct) are asked at every pass. The reference simulator
//! supplies the expected `T|` lines unless a test gives a standard-derived result.
use std::process::Command;

/// Run `src` with process-loop statistics; the `T|` lines and the
/// `(compiled, declined)` loop counts.
fn run(src: &str, tops: &[&str]) -> (Vec<String>, usize, usize, String) {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xezim_hier_query_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, src).expect("write design");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.arg("--no-cache");
    for t in tops {
        cmd.args(["-s", t]);
    }
    let out = cmd
        .arg(&path)
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .env_remove("XEZIM_COMPILE_METHODS")
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    let t = text
        .lines()
        .filter(|l| l.starts_with("T|"))
        .map(str::to_string)
        .collect();
    let loops = |c: &str| {
        text.lines()
            .filter(|l| l.starts_with("[PROC-LOOP]") && l.contains(c))
            .count()
    };
    let (compiled, declined) = (loops("compiled=true"), loops("compiled=false"));
    (t, compiled, declined, text)
}

/// Fixed arrays: ascending, descending and offset ranges, two dimensions
/// and a second dimension argument (a literal or a parameter), the packed
/// dimensions of an unpacked array, generate blocks indexed by a literal
/// or a parameter, an instance array, an interface instance, `$bits` of
/// packed variables, the dimension counts, a top-prefixed path, and two
/// instances of one module with different parameters. Every loop compiles.
const FIXED: &str = r#"
typedef struct packed { logic [2:0] a; logic [4:0] b; } ps_t;
interface ifc #(parameter int W = 3);
  logic [7:0] arr [W];
endinterface
module sub #(parameter int N = 4, parameter int LO = 0) ();
  logic [7:0] mem [LO:LO+N-1];
  logic [3:0] dmem [N-1:0];
  int m2 [2:5][N];
  bit [3:0][7:0] pk [N];
  logic [N*3-1:0] pv;
  ps_t ps;
  ifc #(.W(N)) ii();
endmodule
module top;
  localparam int P = 1;
  localparam int D = 2;
  sub #(.N(5), .LO(3)) u1();
  sub #(.N(7)) u2();
  for (genvar g = 0; g < 3; g++) begin : gb
    sub #(.N(2 + g), .LO(g)) u();
  end
  sub #(.N(3)) ua [1:0] ();
  int s;
  initial begin
    for (int i = 0; i < $size(u1.mem); i++) u1.mem[$low(u1.mem) + i] = i + 1;
    s = 0;
    for (int i = $low(u1.mem); i <= $high(u1.mem); i++) s = s * 10 + u1.mem[i];
    $display("T|1 %0d %0d %0d %0d %0d", s, $left(u1.mem), $right(u1.mem), $increment(u1.mem), $size(u1.mem, 1));
    s = 0;
    for (int i = $left(u2.dmem); i != $right(u2.dmem) - $increment(u2.dmem); i -= $increment(u2.dmem)) begin
      u2.dmem[i] = i;
      s = s * 10 + i;
    end
    $display("T|2 %0d %0d %0d %0d", s, $size(u2.dmem), $increment(u2.dmem), $high(u2.dmem));
    s = 0;
    for (int i = $low(u1.m2, 1); i <= $high(u1.m2, 1); i++)
      for (int j = $right(u1.m2, D); j >= $left(u1.m2, 2); j--) s += i * j;
    $display("T|3 %0d %0d %0d %0d", s, $size(u1.m2), $size(u1.m2, 2), $left(u1.m2, 1));
    s = 0;
    for (int i = 0; i < $size(u1.pk); i++)
      for (int j = $low(u1.pk, 2); j <= $high(u1.pk, 2); j++)
        for (int k = 0; k < $size(u1.pk, 3); k += 4) s++;
    $display("T|4 %0d %0d %0d", s, $size(u1.pk, 2), $left(u1.pk, 3));
    s = 0;
    for (int i = 0; i < $size(gb[0].u.mem); i++) s += 1;
    for (int i = 0; i < $size(gb[P].u.mem); i++) s += 10;
    for (int i = $low(gb[P + 1].u.mem); i <= $high(gb[P + 1].u.mem); i++) s += 100;
    for (int i = 0; i < $size(ua[0].mem); i++) s += 1000;
    for (int i = $right(ua[1].m2, 2); i >= $left(ua[1].m2, 2); i--) s += 10000;
    for (int i = 0; i < $size(u2.ii.arr); i++) s += 100000;
    $display("T|5 %0d %0d", s, $low(gb[2].u.mem));
    s = 0;
    for (int i = 0; i < $bits(u1.pv); i++) s += 1;
    for (int i = 0; i < $bits(gb[2].u.pv); i++) s += 100;
    for (int i = 0; i < $bits(top.u1.ps); i++) s += 10000;
    for (int unsigned i = 0; i < $size(top.u2.mem); i++) top.u2.mem[i] = 8'h5a + i;
    $display("T|6 %0d %0d %0d", s, u2.mem[0], u2.mem[6]);
    s = 0;
    for (int i = 0; i < $dimensions(u1.m2); i++) s += 1;
    for (int i = 0; i < $unpacked_dimensions(gb[1].u.pk); i++) s += 10;
    for (int i = 0; i < $dimensions(ua[0].pk) + $unpacked_dimensions(u2.ii.arr); i++) s += 100;
    $display("T|7 %0d %0d %0d", s, $dimensions(u1.pv), $unpacked_dimensions(u1.m2));
  end
endmodule
"#;

#[test]
fn array_queries_of_fixed_variables_through_the_hierarchy_fold() {
    let (t, compiled, declined, text) = run(FIXED, &["top"]);
    assert_eq!(
        t,
        [
            "T|1 12345 3 7 -1 5",
            "T|2 6543210 7 1 6",
            "T|3 140 4 5 2",
            "T|4 40 4 7",
            "T|5 733432 2",
            "T|6 81215 90 96",
            "T|7 413 1 2",
        ],
        "{text}"
    );
    assert_eq!(
        (compiled, declined),
        (18, 0),
        "every loop compiles:\n{text}"
    );
}

/// What only run time knows; a fold would keep each first answer. T|5 and
/// T|6 are xezim's: the reference simulator gives `$size` of a string as its bit
/// count (48) and of an associative array as 0.
const ASKED: &str = r#"
interface ifc #(parameter int W = 3);
  logic [7:0] arr [W];
endinterface
class C;
  int arr [4];
  int dq [$];
endclass
typedef struct { int a [3]; } st_t;
module sub #(parameter int N = 4) ();
  int dyn [];
  int q [$];
  int aa [int];
  string str;
  int m2 [N][N+1];
  logic [7:0] mem [N];
endmodule
module top;
  sub #(.N(2)) u1();
  for (genvar g = 0; g < 2; g++) begin : gb
    sub #(.N(3 + g)) u();
  end
  ifc #(.W(6)) i6();
  virtual ifc #(.W(6)) vif;
  C c;
  st_t st;
  int s, d;
  initial begin : nb
    int barr [7];
    u1.dyn = new[3];
    s = 0;
    for (int i = 0; i < $size(u1.dyn); i++) begin if (i == 1) u1.dyn = new[6]; s++; end
    $display("T|1 %0d %0d %0d", s, $size(u1.dyn), $high(u1.dyn));
    gb[1].u.dyn = new[2];
    s = 0;
    for (int i = 0; i <= $high(gb[1].u.dyn); i++) begin if (i == 0) gb[1].u.dyn = new[5]; s++; end
    $display("T|2 %0d", s);
    u1.q = {1, 2};
    s = 0;
    for (int i = 0; i < $size(u1.q); i++) begin if (u1.q.size() < 5) u1.q.push_back(i); s++; end
    $display("T|3 %0d %0d", s, $size(u1.q));
    d = 1;
    s = 0;
    for (int i = 0; i < $size(u1.m2, d); i++) begin d = 2; s++; end
    $display("T|4 %0d %0d %0d", s, $size(u1.m2, 1), $size(u1.m2, 2));
    u1.str = "ab";
    s = 0;
    for (int i = 0; i < $size(u1.str); i++) begin if (i == 0) u1.str = "abcdef"; s++; end
    $display("T|5 %0d", s);
    u1.aa[5] = 1;
    s = 0;
    for (int i = 0; i < $size(u1.aa); i++) begin if (i < 3) u1.aa[i + 10] = i; s++; end
    $display("T|6 %0d %0d", s, u1.aa.num());
    vif = i6;
    c = new;
    c.dq = {1, 2, 3};
    s = 0;
    for (int i = 0; i < $size(vif.arr); i++) s += 1;
    for (int i = 0; i < $size(c.arr); i++) s += 10;
    for (int i = 0; i < $size(c.dq); i++) begin if (i == 0) c.dq.push_back(9); s += 100; end
    for (int i = 0; i < $size(st.a); i++) s += 1000;
    for (int i = 0; i < $bits(u1.mem); i += 8) s += 10000;
    for (int i = 0; i < $bits(gb[0].u.m2); i += 32) s += 100000;
    $display("T|7 %0d", s);
  end
  initial begin
    #1;
    s = 0;
    for (int i = 0; i < $size(nb.barr); i++) s++;
    $display("T|8 %0d", s);
  end
endmodule
"#;

#[test]
fn array_queries_that_only_run_time_answers_are_asked_at_every_pass() {
    let (t, _, _, text) = run(ASKED, &["top"]);
    assert_eq!(
        t,
        [
            "T|1 6 6 5",
            "T|2 5",
            "T|3 5 5",
            "T|4 3 2 3",
            "T|5 6",
            "T|6 4 4",
            "T|7 1223446",
            "T|8 7",
        ],
        "{text}"
    );
}

/// §3.12.1, §23.3.1: with several tops, a path from one of them names it
/// absolutely, as the memory clear of a testbench names its memory.
const SEVERAL_TOPS: &str = r#"
module ram #(parameter int Width = 64, parameter int Depth = 16) ();
  logic [Width-1:0] mem [Depth];
endmodule
module wrap #(parameter int AW = 4) ();
  ram #(.Width(40), .Depth(2 ** AW)) u_ram ();
endmodule
module tb;
  wrap #(.AW(5)) u_wrap ();
  int s;
  initial begin
    s = 0;
    for (int unsigned i = 0; i < $size(tb.u_wrap.u_ram.mem); i++)
      tb.u_wrap.u_ram.mem[i] = 40'h10 + i;
    for (int i = $high(tb.u_wrap.u_ram.mem); i >= $low(u_wrap.u_ram.mem); i -= 4) s++;
    for (int i = 0; i < $bits(tb.s); i++) s += 100;
    $display("T|1 %0d", s);
  end
endmodule
module probe;
  int n;
  initial begin
    #5;
    n = 0;
    for (int i = 0; i < $size(tb.u_wrap.u_ram.mem); i += 2) n += 1;
    $display("T|2 %0d %h %h", n, tb.u_wrap.u_ram.mem[0], tb.u_wrap.u_ram.mem[31]);
  end
endmodule
"#;

#[test]
fn array_queries_through_an_absolute_path_fold_in_a_design_of_several_tops() {
    let (t, compiled, declined, text) = run(SEVERAL_TOPS, &["tb", "probe"]);
    assert_eq!(t, ["T|1 3208", "T|2 16 0000000010 000000002f"], "{text}");
    assert_eq!((compiled, declined), (4, 0), "every loop compiles:\n{text}");
}

/// §3.12.1: the same queries with a second top, which names the first's
/// variables by absolute paths. Every loop compiles.
const OTHER_TOP: &str = r#"
module other;
  int m;
  initial begin
    #2;
    m = 0;
    for (int i = 0; i < $size(top.u1.mem); i++) m += 1;
    for (int i = $low(top.gb[2].u.mem); i <= $high(top.gb[2].u.mem); i++) m += 10;
    for (int i = 0; i < $size(top.ua[1].m2, 2); i++) m += 100;
    $display("T|o %0d", m);
  end
endmodule
"#;

#[test]
fn array_queries_fold_the_same_in_a_design_of_several_tops() {
    let src = format!("{FIXED}{OTHER_TOP}");
    let (t, compiled, declined, text) = run(&src, &["top", "other"]);
    assert_eq!(
        t,
        [
            "T|1 12345 3 7 -1 5",
            "T|2 6543210 7 1 6",
            "T|3 140 4 5 2",
            "T|4 40 4 7",
            "T|5 733432 2",
            "T|6 81215 90 96",
            "T|7 413 1 2",
            "T|o 345",
        ],
        "{text}"
    );
    assert_eq!(
        (compiled, declined),
        (21, 0),
        "every loop compiles:\n{text}"
    );
}

/// §23.9: a local of the same name as an instance hides it, in a named
/// block, an automatic task and a function: `u1.mem` is the local's member
/// and only `top.u1.mem` names the instance's array.
const SHADOWED: &str = r#"
module sub #(parameter int N = 4) ();
  logic [7:0] mem [N];
endmodule
typedef struct { logic [7:0] mem [2]; } s2_t;
typedef struct { logic [7:0] mem [3]; } s3_t;
module top;
  sub #(.N(5)) u1();
  sub #(.N(6)) u2();
  int n;
  task automatic t();
    s3_t u1;
    int k = 0;
    for (int i = 0; i < $size(u1.mem); i++) k++;
    $display("T|2 %0d", k);
  endtask
  function automatic int f();
    s2_t u2;
    int k = 0;
    for (int i = 0; i < $size(u2.mem); i++) k++;
    return k;
  endfunction
  initial begin : blk
    s2_t u1;
    n = 0;
    for (int i = 0; i < $size(u1.mem); i++) n++;
    for (int i = 0; i < $size(top.u1.mem); i++) n += 10;
    $display("T|1 %0d", n);
    t();
    $display("T|3 %0d", f());
  end
  initial begin
    #1;
    n = 0;
    begin : inner
      static s3_t u2;
      for (int i = 0; i < $size(u2.mem); i++) n++;
      for (int i = 0; i < $high(u1.mem); i++) n += 10;
    end
    $display("T|4 %0d", n);
  end
endmodule
"#;

#[test]
fn a_local_named_like_an_instance_is_not_folded_as_the_instance() {
    let (t, _, _, text) = run(SHADOWED, &["top"]);
    assert_eq!(t, ["T|1 52", "T|2 3", "T|3 2", "T|4 43"], "{text}");
}

/// §20.7, §9.2.2.2: the same queries in a clocked block and an
/// `always_comb`, from a second top as well, compile to native code under
/// `XEZIM_JIT=1` with the same answers. Without the fix the second top's
/// block runs in the interpreter, which answers `$high(top.gb[1].u.mem)` as
/// 31 (T|2 301).
const BLOCKS: &str = r#"
module sub #(parameter int N = 4, parameter int LO = 0) ();
  logic [7:0] mem [LO:LO+N-1];
  logic [11:0] w;
  logic [3:0][2:0] pk;
  initial for (int i = LO; i <= LO + N - 1; i++) mem[i] = 8'(i * 3 + N);
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  sub #(.N(5)) u1();
  sub #(.N(3), .LO(2)) u2();
  for (genvar g = 0; g < 2; g++) begin : gb
    sub #(.N(2 + g)) u();
  end
  int acc = 0, acc2 = 0, cnt = 0;
  int comb_n;
  always @(posedge clk) begin
    for (int i = $low(u1.mem); i <= $high(u1.mem); i++) acc <= acc + u1.mem[i] + $size(u2.mem);
    for (int i = 0; i < $size(gb[1].u.mem); i++) acc2 = acc2 + $bits(u1.w) + $left(top.u2.mem);
    cnt <= cnt + $size(u1.pk) + $bits(u2.pk) + $right(u2.mem);
  end
  always_comb begin
    comb_n = 0;
    for (int i = 0; i < $size(u1.mem); i++) comb_n = comb_n + $increment(u2.mem) + $size(gb[0].u.mem);
  end
  initial begin
    #57;
    $display("T|1 %0d %0d %0d %0d", acc, acc2, cnt, comb_n);
    $finish;
  end
endmodule
module other;
  logic ck = 0;
  always #3 ck = ~ck;
  int s = 0;
  always @(posedge ck)
    for (int i = 0; i < $size(top.u1.mem); i++) s <= s + $high(top.gb[1].u.mem) + $bits(top.u2.w);
  initial #40 $display("T|2 %0d", s);
endmodule
"#;

#[test]
fn array_queries_in_clocked_and_combinational_blocks_fold() {
    let (t, _, _, text) = run(BLOCKS, &["top", "other"]);
    assert_eq!(t, ["T|2 98", "T|1 120 252 120 5"], "{text}");
}

/// §20.6.2, §6.16: `$bits` of a string named through an instance or an
/// interface follows its contents in a continuous assignment, a port
/// connection and a compound operand, as it does in an `always_comb`. A
/// fixed variable beside it, one of 1024 bits included, keeps its width.
/// The expected values are 8 bits a character (the reference simulator gives 64 for
/// any string).
const STRINGS_IN_ASSIGNS: &str = r#"
typedef string str_t;
interface ifc;
  string is = "if";
endinterface
module sub (input int pi, output int po);
  string str = "ab";
  str_t ts = "t";
  struct { string s; int k; } r;
  logic [1023:0] wide;
  logic [6:0] v;
  assign po = pi;
endmodule
module top;
  ifc ii ();
  int po, a, b, c, d, e, f, g;
  bit big;
  sub u ($bits(u.str), po);
  assign a = $bits(u.str);
  assign b = $bits(top.u.ts);
  assign c = $bits(u.r.s);
  assign d = $bits(ii.is);
  assign e = $bits(u.str) + $bits(u.v);
  assign f = $bits(u.wide);
  assign big = $bits(u.str) > 20;
  always_comb g = $bits(u.str);
  task show();
    #1 $display("T|%0d %0d %0d %0d %0d %0d %0d %b %0d", po, a, b, c, d, e, f, big, g);
  endtask
  initial begin
    show();
    u.str = "abcdef";
    u.ts = "xyz";
    u.r.s = "q";
    ii.is = "iface";
    show();
    u.str = "";
    u.ts = "";
    show();
  end
endmodule
"#;

#[test]
fn bits_of_a_string_through_the_hierarchy_follows_its_contents_in_an_assign() {
    let (t, _, _, text) = run(STRINGS_IN_ASSIGNS, &["top"]);
    assert_eq!(
        t,
        [
            "T|16 16 8 0 16 23 1024 0 16",
            "T|48 48 24 8 40 55 1024 1 48",
            "T|0 0 0 8 40 7 1024 0 0",
        ],
        "{text}"
    );
}

/// §27.5, §23.10: a packed range declared in a generate block names the
/// parameters of the block and of every scope around it, up to its instance.
/// The top and a module between declare the same names with other values, and
/// so do the file scope and a package, whose own constants stay theirs.
const SCOPED: &str = r#"
parameter int UW = 9;
package pk; parameter int PW = 11; endpackage
module gl #(parameter int D = 6, W = 8) (input int z);
  import pk::*;
  typedef logic [W-1:0][1:0] t;
  localparam int L = W + 1;
  if (1) begin : g
    logic [W-1:0] mem [D];
    t tm [D];
    logic [L-1:0] v;
    logic [UW-1:0] a;
    logic [PW-1:0] b;
    int i1, i2, i3;
    assign i1 = $size(mem, 2) * 100 + $size(v) + z;
    assign i2 = $size(tm, 2) + z;
    assign i3 = $size(a) * 100 + $size(b) + z;
  end
  for (genvar k = 0; k < 2; k++) begin : gk
    localparam int W = 20 + k;
    logic [W-1:0] m [D];
    if (1) begin : in
      logic [W:0] x;
      logic [D-1:0] y;
      int k1;
      assign k1 = $size(x) * 100 + $size(y) + z;
    end
  end
endmodule
module wrap #(parameter int W = 77, D = 66, L = 55, UW = 44, PW = 33) (input int z);
  gl #(.D(4), .W(6)) u (z);
  if (1) begin : b gl #(.W(7)) u (z); end
  int w1, w2, w3;
  assign w1 = $size(u.g.mem, 2) * 100 + $size(b.u.g.v) + z;
  assign w2 = $size(u.gk[1].in.x) * 100 + $size(b.u.gk[0].in.y) + z;
  assign w3 = $size(u.g.a) * 100 + $size(b.u.g.b) + z;
endmodule
module top;
  parameter int W = 32, D = 40, L = 50, UW = 60, PW = 70;
  int z = 0, s;
  gl #(.D(3), .W(5)) q (z);
  wrap c (z);
  int s1, s2, s3, s4, s5, s6;
  assign s1 = $size(q.g.mem, 2) * 100 + $size(q.g.tm, 2) + z;
  assign s2 = $size(q.g.v) + z;
  assign s3 = $size(q.g.a) * 100 + $size(q.g.b) + z;
  assign s4 = $size(q.gk[1].m, 2) * 100 + $size(q.gk[0].in.x) + z;
  assign s5 = $size(q.gk[1].in.y) + z;
  assign s6 = $high(c.u.g.mem, 2) * 100 + $size(c.b.u.g.tm, 2) + z;
  initial begin
    #5;
    s = 0;
    for (int i = 0; i < $size(q.g.mem, 2); i++) s += 1;
    for (int i = 0; i < $size(c.b.u.g.v); i++) s += 100;
    $display("T|1 %0d %0d %0d %0d %0d %0d", s1, s2, s3, s4, s5, s6);
    $display("T|2 %0d %0d %0d %0d %0d", q.g.i1, q.g.i2, q.g.i3, q.gk[0].in.k1, q.gk[1].in.k1);
    $display("T|3 %0d %0d %0d", c.b.u.g.i1, c.b.u.g.i3, c.b.u.gk[1].in.k1);
    $display("T|4 %0d %0d %0d", c.w1, c.w2, c.w3);
    $display("T|5 %0d", s);
    $finish;
  end
endmodule
module other;
  initial #1;
endmodule
"#;

const SCOPED_LINES: [&str; 5] = [
    "T|1 505 6 911 2121 3 507",
    "T|2 506 5 911 2103 2203",
    "T|3 708 911 2206",
    "T|4 608 2206 911",
    "T|5 805",
];

/// The top's parameters, which no declaration under test names.
const TOP_PARAMETERS: &str = "  parameter int W = 32, D = 40, L = 50, UW = 60, PW = 70;\n";

/// With and without parameters of the same names in the top. Without the fix
/// the range takes the top's `W`, `D` or `L`, and 0 when the top has none or
/// is one of several.
#[test]
fn array_queries_of_generate_block_variables_use_the_enclosing_scopes_parameters() {
    let bare_top = SCOPED.replace(TOP_PARAMETERS, "");
    assert_ne!(bare_top, SCOPED);
    for (top, src) in [("same names", SCOPED), ("no parameters", bare_top.as_str())] {
        for tops in [&["top"][..], &["top", "other"][..]] {
            let (t, _, declined, text) = run(src, tops);
            assert_eq!(t, SCOPED_LINES, "top with {top}, tops {tops:?}\n{text}");
            assert_eq!(declined, 0, "top with {top}, tops {tops:?}\n{text}");
        }
    }
}

/// §3.12.1, §26.3: a range that names a file-scope or package constant, in a
/// module of its own, through a typedef or an import, keeps that constant's
/// value where the module around the instance has parameters of the same
/// names. Every loop compiles.
const OUTER_CONSTANTS: &str = r#"
parameter int W = 5, H = 2;
typedef logic [W-1:0] ut;
typedef struct packed { ut a; logic [H:0] b; } us;
package pk; parameter int P = 6; typedef logic [P:0] pt; endpackage
interface ifc; ut v; endinterface
module direct;
  logic [W-1:0] v;
  if (1) begin : g logic [W:0] v; end
  leaf c ();
endmodule
module leaf; logic [H-1:0] v; endmodule
module by_type; ut v; us s; ut [H-1:0] m; endmodule
module by_import; import pk::*; logic [P-1:0] v; pt t; endmodule
module by_name; logic [pk::P+1:0] v; logic [$unit::W+1:0] w; endmodule
module holder #(parameter int W = 9, H = 3, P = 11);
  direct d ();
  by_type t ();
  by_import i ();
  by_name n ();
  ifc f ();
  int c [12];
  initial begin
    for (int k = 0; k < $size(d.v); k++) c[0] += 1;
    for (int k = 0; k < $size(d.g.v); k++) c[1] += 1;
    for (int k = 0; k < $size(d.c.v); k++) c[2] += 1;
    for (int k = 0; k < $size(t.v); k++) c[3] += 1;
    for (int k = 0; k < $size(t.s); k++) c[4] += 1;
    for (int k = 0; k < $size(t.m); k++) c[5] += 1;
    for (int k = 0; k <= $high(t.m, 2); k++) c[6] += 1;
    for (int k = 0; k < $size(i.v); k++) c[7] += 1;
    for (int k = 0; k < $size(i.t); k++) c[8] += 1;
    for (int k = 0; k < $size(n.v); k++) c[9] += 1;
    for (int k = 0; k < $size(n.w); k++) c[10] += 1;
    for (int k = 0; k < $size(f.v); k++) c[11] += 1;
    $display("T|%0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d %0d", c[0], c[1], c[2], c[3],
             c[4], c[5], c[6], c[7], c[8], c[9], c[10], c[11]);
  end
endmodule
module top;
  holder h1 ();
  holder #(.W(3), .H(4), .P(2)) h2 ();
endmodule
"#;

#[test]
fn loops_over_ranges_that_name_outer_constants_ignore_the_parents_parameters() {
    let (t, compiled, declined, text) = run(OUTER_CONSTANTS, &["top"]);
    assert_eq!(t, ["T|5 6 2 5 8 2 5 6 7 8 7 5"; 2], "{text}");
    assert_eq!((compiled, declined), (24, 0), "{text}");
}
