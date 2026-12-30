//! §7.4.2, §7.4.6, §10.4.1: a process loop whose blocking assignments store
//! to an element of a two-dimensional unpacked array compiles. The store
//! uses the row-major flat index of the read and the nonblocking store; an
//! index out of range or with an x or z bit in either dimension writes
//! nothing; a 2-state element takes the 2-state value; an element wider than
//! 64 bits, a real element, and ranges that descend or start away from 0,
//! store like any other; a store that leaves the value unchanged wakes no
//! reader. A loop whose index calls an impure function or increments a
//! variable stays on the interpreter, which evaluates each call once, in its
//! own order. A store to an array of strings (`string`, or a typedef of it)
//! through an index that isn't constant keeps the loop or the clocked block
//! on the interpreter too: a string element holds a value of its own length
//! (§6.16). A narrow signed index
//! that goes negative selects no element (§7.4.6), in either dimension.
//!
//! Every expected line holds in every mode. Verilator 5.046 differs where its
//! 2-state values, its writes past the bounds and its order of the calls in
//! one statement (which the standard leaves open) differ.
use std::path::PathBuf;
use std::process::Command;

const STORES: &str = r#"
`timescale 1ns/1ps
// Blocking stores to elements of 2-D unpacked arrays from process loops,
// in a module instantiated twice (once under a generate block).
module m2 #(parameter int ID = 0);
  logic [7:0] a4 [3:0][2:5];
  bit [7:0] b2 [0:2][7:4];
  logic [99:0] w [1:2][0:1];
  logic [7:0] big [0:3][0:29999];
  logic [7:0] d [0:3][0:3];
  int calls = 0, last = 0, wakes = 0, wakesb = 0;
  int i4 = 4, im1 = -1, j1 = 1, j6 = 6, j3 = 3, j8 = 8, i1 = 1;
  logic [3:0] ix = 'x, iz = 'z;
  function automatic int f(int v);
    calls = calls + 1;
    last = last * 10 + v;
    return v;
  endfunction
  function automatic int pick(int v);
    return 3 - v;
  endfunction
  always @(a4[1][3]) wakes++;
  always @(b2[0][5]) wakesb++;
  initial begin
    // Descending first range, second range from 2; 2-state elements with
    // x bits in the value; elements wider than 64 bits.
    for (int i = 0; i <= 3; i++)
      for (int j = 2; j <= 5; j++)
        a4[i][j] = 8'(i * 16 + j + ID);
    for (int i = 0; i <= 2; i++)
      for (int j = 4; j <= 7; j++)
        b2[i][j] = (i == 1) ? 8'bx1x1_x0x0 : 8'(i * 16 + j);
    for (int i = 1; i <= 2; i++)
      for (int j = 0; j <= 1; j++)
        w[i][j] = {4{25'(i * 7 + j + ID)}} ^ (100'h1 << (i * 40 + j * 9));
    // Out of range on either side of either dimension, x and z indices:
    // nothing is written (7.4.6).
    for (int k = 0; k < 2; k++) begin
      a4[i4][3] = 8'hee;
      a4[im1][3] = 8'hee;
      a4[0][j6] = 8'hee;
      a4[0][j1] = 8'hee;
      a4[ix][3] = 8'hee;
      a4[1][iz] = 8'hee;
      b2[3][4] = 8'hee;
      b2[0][j8] = 8'hee;
      b2[0][j3] = 8'hee;
      w[0][1] = '1;
      w[2][ix] = '1;
    end
    // A large array; the last row's last column, and rows past the end.
    for (int j = 29990; j < 30002; j++) big[3][j] = 8'(j + ID);
    for (int i = 2; i < 6; i++) big[i][7] = 8'(i * 3);
    // Pure calls in both indices.
    for (int k = 0; k < 4; k++) d[pick(k)][pick(k) - k + 2 * k % 4] = 8'(200 + k + ID);
    // Impure calls in the indices and the value: stays on the interpreter.
    for (int k = 0; k < 1; k++) a4[f(2)][f(4)] = 8'(f(3) + 100);
    #1;
    // Stores of the value an element holds wake no reader.
    for (int k = 0; k < 3; k++) a4[i1][3] = a4[i1][3];
    for (int k = 0; k < 3; k++) b2[0][5] = b2[0][5];
    #1;
    for (int k = 0; k < 3; k++) a4[i1][3] = 8'(a4[i1][3] + k);
    for (int k = 0; k < 2; k++) b2[0][5] = 8'(b2[0][5] + 1);
    #1;
    begin
      int unsigned sum = 0;
      for (int i = 0; i <= 3; i++) for (int j = 2; j <= 5; j++) sum = sum * 31 + a4[i][j];
      for (int i = 0; i <= 2; i++) for (int j = 4; j <= 7; j++) sum = sum * 31 + b2[i][j];
      $display("T %m sum=%0d a4[2][4]=%0d b2[1][5]=%b wakes=%0d,%0d calls=%0d last=%0d", sum, a4[2][4], b2[1][5], wakes, wakesb, calls, last);
      $display("T %m w11=%h w20=%h w21=%h", w[1][1], w[2][0], w[2][1]);
      $display("T %m big=%0d,%0d,%0d,%0d,%0d,%h", big[3][29990], big[3][29999], big[2][7], big[3][7], big[0][7], big[1][7]);
      $display("T %m d=%0d,%0d,%0d,%0d,%h", d[3][3], d[2][3], d[1][3], d[0][3], d[0][0]);
    end
  end
endmodule

module top;
  m2 #(0) u1 ();
  for (genvar g = 1; g < 2; g++) begin : gen
    m2 #(g) u2 ();
  end
endmodule
"#;

const STORES_EXPECTED: [&str; 8] = [
    "T top.u1 sum=698309486 a4[2][4]=103 b2[1][5]=01010000 wakes=2,2 calls=3 last=243",
    "T top.u1 w11=0000040000022000010000008 w20=000017000003800001c00000e w21=002007800003c00001e00000f",
    "T top.u1 big=38,47,6,9,x,xx",
    "T top.u1 d=200,201,x,x,xx",
    "T top.gen[1].u2 sum=3303086671 a4[2][4]=103 b2[1][5]=01010000 wakes=2,2 calls=3 last=243",
    "T top.gen[1].u2 w11=0000048000026000012000009 w20=000017800003c00001e00000f w21=0020080000040000020000010",
    "T top.gen[1].u2 big=39,48,6,9,x,xx",
    "T top.gen[1].u2 d=201,202,x,x,xx",
];

/// Loops that increment a variable in an index or in the value: the
/// interpreter evaluates the first index, the value and the second index in
/// that order.
const INCREMENTS: &str = r#"
module top;
  logic [7:0] a [0:3][0:3];
  logic [7:0] m [0:15];
  int k = 0, k2 = 0, k3 = 0;
  initial begin
    for (int r = 0; r < 3; r++) a[k++][1] = 8'(k * 10 + r);
    for (int r = 0; r < 3; r++) m[k2++] = 8'(k2 * 10 + r);
    for (int r = 0; r < 3; r++) a[1][k3] = 8'(k3++ * 10 + r);
    $display("T a=%0d,%0d,%0d m=%0d,%0d,%0d k=%0d", a[0][1], a[1][1], a[2][1], m[0], m[1], m[2], k);
    $display("T a1=%0d,%0d,%0d k3=%0d", a[1][0], a[1][1], a[1][2], k3);
  end
endmodule
"#;

const INCREMENTS_EXPECTED: [&str; 2] = ["T a=10,0,32 m=10,21,32 k=3", "T a1=x,0,11 k3=3"];

/// Blocking stores to elements of 2-D arrays of strings, of a string typedef
/// and of reals from process loops, beside a loop over an integral array, and
/// to strings from a clocked block.
const STRINGS: &str = r#"
`timescale 1ns/1ps
module top;
  typedef string str_t;
  string s2 [0:1][0:2];
  str_t ts [0:1][0:1];
  real r2 [0:1][0:1];
  logic [7:0] n2 [0:1][0:2];
  string src [0:2];
  string w, l;
  string e2 [0:1][0:1];
  logic clk = 0;
  initial begin
    src[0] = "x"; src[1] = ""; src[2] = "hello world";
    for (int i = 0; i < 2; i++) for (int j = 0; j < 3; j++) s2[i][j] = src[j];
    $display("T copy [%s][%s][%s] %0d %0d %0d", s2[0][0], s2[0][1], s2[1][2],
             s2[0][0].len(), s2[0][1].len(), s2[1][2].len());
    for (int j = 0; j < 3; j++) s2[1][j] = "ab";
    l = $sformatf("<%s>", s2[1][2]);
    $display("T lit [%s] [%5s] [%0s] %0d %b %s %0d", s2[1][2], s2[1][2], s2[1][2],
             s2[1][2].len(), s2[1][2] == "ab", l, l.len());
    for (int j = 0; j < 3; j++) s2[0][j] = (j == 1) ? "abc" : "";
    $display("T empty [%s][%s] %0d %0d %b", s2[0][1], s2[0][0], s2[0][1].len(),
             s2[0][0].len(), s2[0][0] == "");
    w = "pq";
    for (int j = 0; j < 3; j++) s2[1][j] = {w, "yz"};
    $display("T cat [%s] %0d", s2[1][1], s2[1][1].len());
    for (int j = 0; j < 3; j++) s2[0][j] = w;
    $display("T var [%s] %0d", s2[0][2], s2[0][2].len());
    for (int i = 0; i < 2; i++) for (int j = 0; j < 2; j++) ts[i][j] = "cd";
    l = {ts[1][1], "-", ts[0][0]};
    $display("T typedef [%s] [%5s] %s %0d", ts[1][1], ts[1][1], l, l.len());
    for (int i = 0; i < 2; i++) for (int j = 0; j < 2; j++) r2[i][j] = i * 1.5 + j;
    $display("T real %0.2f %0.2f", r2[1][1], r2[0][1]);
    for (int i = 0; i < 2; i++) for (int j = 0; j < 3; j++) n2[i][j] = 8'(i * 3 + j);
    $display("T int %0d %0d", n2[1][2], n2[0][1]);
    #1 clk = 1;
    #1 $display("T edge [%s] %0d", e2[1][1], e2[1][1].len());
  end
  always @(posedge clk)
    for (int i = 0; i < 2; i++) for (int j = 0; j < 2; j++) e2[i][j] = "ef";
endmodule
"#;

const STRINGS_EXPECTED: [&str; 9] = [
    "T copy [x][][hello world] 1 0 11",
    "T lit [ab] [   ab] [ab] 2 1 <ab> 4",
    "T empty [abc][] 3 0 1",
    "T cat [pqyz] 4",
    "T var [pq] 2",
    "T typedef [cd] [   cd] cd-cd 5",
    "T real 2.50 1.00",
    "T int 5 1",
    "T edge [ef] 2",
];

/// Stores through a 2-bit signed index that runs from -2 to 1, in the second
/// and in the first dimension: the stores at -2 and -1 select no element.
const SIGNED_INDEX: &str = r#"
module top;
  logic [7:0] m2 [0:1][0:3];
  logic [7:0] r2 [0:3][0:1];
  logic signed [1:0] k;
  initial begin
    for (int i = 0; i < 2; i++) for (int j = 0; j < 4; j++) m2[i][j] = i * 16 + j;
    for (int i = -2; i < 2; i++) begin k = i; m2[0][k] = 8'h60 + i; end
    $display("T %h %h %h %h", m2[0][0], m2[0][1], m2[0][2], m2[0][3]);
    for (int i = 0; i < 4; i++) for (int j = 0; j < 2; j++) r2[i][j] = i * 16 + j;
    for (int i = -2; i < 2; i++) begin k = i; r2[k][1] = 8'h70 + i; end
    $display("T %h %h %h %h", r2[0][1], r2[1][1], r2[2][1], r2[3][1]);
  end
endmodule
"#;

const SIGNED_INDEX_EXPECTED: [&str; 2] = ["T 60 61 02 03", "T 70 71 21 31"];

/// The modes every expected line holds in.
const MODES: [&[(&str, &str)]; 5] = [
    &[],
    &[("XEZIM_COMPILE_METHODS", "0")],
    &[("XEZIM_TWO_STATE", "0")],
    &[("XEZIM_JIT", "1")],
    &[("XEZIM_JIT", "1"), ("XEZIM_TWO_STATE", "0")],
];

/// Simulate `design` with `env` set; its stdout and stderr.
fn run(design: &str, tag: &str, env: &[(&str, &str)]) -> String {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("xezim_loop_2d_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temporary directory");
    std::fs::write(dir.join("design.sv"), design).expect("write design");
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&dir)
        .args(["--simulate", "-s", "top", "design.sv", "--no-cache"])
        .env("XEZIM_PROC_LOOP_STATS", "1")
        .envs(env.iter().copied())
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "simulation failed:\n{text}");
    text
}

/// The `T` lines of `text`.
fn t_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("T ")).collect()
}

/// The `[PROC-LOOP]` lines of `text` that contain `what`.
fn loops(text: &str, what: &str) -> usize {
    text.lines()
        .filter(|l| l.starts_with("[PROC-LOOP]") && l.contains(what))
        .count()
}

/// All eleven loops of each instance with 2-D element stores compile; the
/// one whose indices call an impure function does not.
#[test]
fn loops_storing_two_dimensional_elements_compile() {
    for env in MODES {
        let text = run(STORES, "stores", env);
        assert_eq!(t_lines(&text), STORES_EXPECTED, "{env:?}:\n{text}");
        assert_eq!(loops(&text, "compiled=true"), 22, "{env:?}:\n{text}");
        assert_eq!(
            loops(&text, "reason=Expr_Call_impure"),
            2,
            "{env:?}:\n{text}"
        );
        assert_eq!(
            loops(&text, "reason=blocking_target"),
            0,
            "{env:?}:\n{text}"
        );
    }
}

/// An increment in an index or in the value keeps each loop on the
/// interpreter.
#[test]
fn an_increment_in_a_store_keeps_the_loop_interpreted() {
    for env in MODES {
        let text = run(INCREMENTS, "incr", env);
        assert_eq!(t_lines(&text), INCREMENTS_EXPECTED, "{env:?}:\n{text}");
        assert_eq!(loops(&text, "compiled=true"), 0, "{env:?}:\n{text}");
        assert_eq!(
            loops(&text, "reason=Expr_IncrExprIndex"),
            3,
            "{env:?}:\n{text}"
        );
    }
}

/// The loops storing to arrays of strings, and the clocked block, stay on the
/// interpreter and keep each string's own length; the loops over the real and
/// the integral array compile. Compiled, a string element was stored as a
/// 1,024-bit vector: `%s` printed 126 or more spaces before `ab`, and the
/// `$sformatf` copy was 130 characters long.
#[test]
fn loops_storing_strings_keep_the_interpreted_store() {
    for env in MODES {
        let text = run(STRINGS, "strings", env);
        assert_eq!(t_lines(&text), STRINGS_EXPECTED, "{env:?}:\n{text}");
        assert_eq!(loops(&text, "compiled=true"), 2, "{env:?}:\n{text}");
        assert_eq!(
            loops(&text, "reason=blocking_target"),
            6,
            "{env:?}:\n{text}"
        );
    }
}

/// The loops through a negative signed index compile and store nothing at
/// -2 and -1, where Verilator 5.046 stores to elements 2 and 3
/// (`T 60 61 5e 5f`).
#[test]
fn a_negative_signed_index_selects_no_element() {
    for env in MODES {
        let text = run(SIGNED_INDEX, "signed", env);
        assert_eq!(t_lines(&text), SIGNED_INDEX_EXPECTED, "{env:?}:\n{text}");
        assert_eq!(loops(&text, "compiled=true"), 4, "{env:?}:\n{text}");
        assert_eq!(loops(&text, "compiled=false"), 0, "{env:?}:\n{text}");
    }
}
