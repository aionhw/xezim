//! §6.18, §6.24.1, §8.25: a cast to a typedef of the enclosing class
//! (`o_t'(v)`) is as wide as the class's parameters and constants make it, in
//! methods, property initializers, constraints and static calls from a module.

use std::process::Command;

/// The lines `src` prints that start with one letter and a space.
fn printed(name: &str, src: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("xezim_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tb.sv");
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "-s", "top", path.to_str().unwrap(), "--no-cache"])
        .output()
        .expect("run xezim");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.as_bytes().get(1) == Some(&b' '))
        .map(str::to_string)
        .collect()
}

/// Verilator's values, except where it runs no solver (`g`'s second value),
/// rejects a pattern in a cast (`f`'s structure) or keeps x in a cast to a
/// 2-state type (`d`'s second value): those follow from the LRM.
#[test]
fn a_cast_to_a_class_typedef_takes_the_class_parameters() {
    let src = r#"package pk; localparam int P = 8; typedef logic [2:0] hid_t; endpackage
import pk::*;
class kb #(int W = 6); typedef logic signed [W-1:0] sb_t; endclass
class k #(int W = 6, type T = byte) extends kb #(W);
  localparam int L = W + 4;
  typedef logic [W-1:0] o_t; typedef logic [W-1:0] hid_t; typedef logic [L-1:0] l_t;
  typedef o_t o2_t; typedef logic [1:0][W-1:0] m_t; typedef logic [W+pk::P-1:0] p_t;
  typedef struct packed { logic [W-1:0] a; o_t b; } s_t;
  typedef enum logic [W-1:0] { E0, E1 } e_t;
  typedef bit [W-1:0] two_t; typedef T t_t;
  rand logic [15:0] r; logic [15:0] init = o_t'(300);
  constraint c { r == o_t'(16'd300) + 16'd1; }
  function automatic void go(int v);
    o_t x = v; s_t s = s_t'(v); logic signed [W-1:0] n = v;
    $display("a %0d %0d %0d %0d", int'(o_t'(v)), int'(l_t'(v)), int'(o2_t'(v)), int'(m_t'(v)));
    $display("b %h %h %0d %0d", s, s_t'(v), int'(sb_t'(v)), int'(sb_t'(n)));
    $display("c %0d %0d %0d %0d %0d", $bits(o_t'(v)), $bits(s_t'(v)), $bits(e_t'(v)), $bits(m_t'(v)), $bits(p_t'(v)));
    $display("d %h %h %h", {4'h1, o_t'(v)}, two_t'({W{1'bx}}), o_t'(x + x));
    $display("e %0d %0d %0d %0d", int'(p_t'(70000)), int'(t_t'(v)), int'(o_t'(3.7)), int'(hid_t'(v)));
    for (int i = 0; i < 2; i++) x = o_t'(x + 1) ^ o_t'(i);
    s = s_t'('{a: v, b: 1});
    $display("f %0d %h %b", x, s, (o_t'(v) + o_t'(v)) > 9'd80);
    $display("g %0d %0d", init, randomize() ? r : 0);
  endfunction
  static function automatic int st(int v); return int'(o_t'(v)); endfunction
endclass
class plain;
  localparam int N = 5; typedef logic [N-1:0] n_t;
  function int f(int v); return int'(n_t'(v)) + int'(hid_t'(v)); endfunction
endclass
module top;
  k #(8) a; k #(12, shortint) b; k d; plain p;
  logic [11:0] v = 300; int w, y, z; logic clk = 0;
  assign w = k#(8)::st(v);
  always_comb y = k#(10)::st(v + 1000);
  always @(posedge clk) z <= k#(9)::st(v + 512);
  initial begin
    a = new; b = new; d = new; p = new;
    a.go(300); b.go(5000); d.go(300);
    clk = 1;
    #1 $display("m %0d %0d %0d %0d %0d", p.f(300), w, y, z, int'(hid_t'(300)));
  end
endmodule
"#;
    assert_eq!(
        printed("class_typedef_cast", src),
        [
            "a 44 300 44 300",
            "b 012c 012c 44 44",
            "c 8 16 8 16 16",
            "d 12c 00 58",
            "e 4464 44 4 44",
            "f 47 2c01 1",
            "g 44 45",
            "a 904 5000 904 5000",
            "b 001388 001388 904 904",
            "c 12 24 12 24 20",
            "d 1388 000 710",
            "e 70000 5000 4 904",
            "f 907 388001 1",
            "g 300 301",
            "a 44 300 44 300",
            "b 12c 12c -20 -20",
            "c 6 12 6 12 14",
            "d 06c 00 18",
            "e 4464 44 4 44",
            "f 47 b01 1",
            "g 44 45",
            "m 16 44 276 300 4",
        ]
    );
}

/// §6.18: a typedef of the method hides the class's there and nowhere else,
/// and takes the class's parameters too. Verilator's values.
#[test]
fn a_typedef_of_the_method_hides_the_class_typedef() {
    let src = r#"class k #(int W = 8);
  typedef logic [W-1:0] o_t;
  function void go(int v);
    typedef logic [3:0] o_t;
    typedef logic [W+1:0] l_t;
    typedef struct packed { logic [W-1:0] a; logic b; } s_t;
    $display("l %0d %0d %0d %0d", int'(o_t'(v)), int'(l_t'(v)), $bits(l_t'(v)), $bits(s_t'(v)));
    after(v);
    $display("c %0d", int'(o_t'(v)));
  endfunction
  function void after(int v); $display("a %0d", int'(o_t'(v))); endfunction
  task tk(int v); typedef logic [4:0] o_t; #2 $display("t %0d", int'(o_t'(v))); endtask
endclass
module top;
  k #(8) b; k #(10) c;
  initial begin
    b = new; c = new;
    b.go(300); b.after(300); c.go(1500); c.after(1500);
    fork b.tk(300); begin #1 b.after(300); end join
  end
endmodule
"#;
    assert_eq!(
        printed("method_typedef_cast", src),
        [
            "l 12 300 10 9",
            "a 44",
            "c 12",
            "a 44",
            "l 12 1500 12 11",
            "a 476",
            "c 12",
            "a 476",
            "a 44",
            "t 12",
        ]
    );
}
