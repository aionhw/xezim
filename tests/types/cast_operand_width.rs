//! §6.24.1, §11.6.1: a cast to a type has that type's width as an operand, so
//! `(m_t'(a) + m_t'(b)) > c` adds at the width of the widest operand.

use std::process::Command;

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
        .filter(|l| {
            let tag = l.split(' ').next().unwrap_or("");
            tag == "comb" || (tag.len() <= 2 && l.len() > 2)
        })
        .map(str::to_string)
        .collect()
}

/// Verilator's values, for each kind of type and sign, in compiled processes
/// (`comb`, `ff`) and in one that runs once.
#[test]
fn a_comparison_sizes_its_casts_to_types() {
    let src = r#"
package pk; typedef logic [5:0] g_t; typedef logic signed [7:0] s8_t; endpackage
module top;
  typedef logic [5:0] m_t; typedef enum logic [5:0] {A = 44} e_t;
  typedef struct packed { logic [2:0] h, l; } p_t;
  typedef logic signed [7:0] sb_t; typedef real re_t; typedef shortint sh_t;
  int v = 300; logic [8:0] lim = 80; logic [15:0] u16 = 16'hffff; logic signed [15:0] m1 = -1;
  logic [5:0] a = 44; logic clk = 0; logic [9:0] cb, ff; logic [2:0] n3 = 1;
  always_comb begin
    cb[0] = (byte'(v) + byte'(100)) > 9'd140; cb[1] = (m_t'(v) + a) > lim; cb[2] = (pk::g_t'(v) + pk::g_t'(v)) == 9'd88;
    cb[3] = (sb_t'(v) - sb_t'(200)) > m1; cb[4] = (e_t'(a) + e_t'(a)) > lim; cb[5] = (p_t'(v) + p_t'(v)) > lim;
    cb[6] = (shortint'(40000) + shortint'(v)) == u16; cb[7] = (int'(a) + a) == 9'd88; cb[8] = (byte'(255) + byte'(0)) == u16;
    cb[9] = (byte'(255) + byte'(0)) == m1;
  end
  always @(posedge clk) begin
    ff[0] = (byte'(v) + byte'(100)) > 9'd140; ff[1] = (m_t'(v) + a) > lim; ff[2] = (pk::g_t'(v) + pk::g_t'(v)) == 9'd88;
    ff[3] = (sb_t'(v) - sb_t'(200)) > m1; ff[4] = (e_t'(a) + e_t'(a)) > lim; ff[5] = (p_t'(v) + p_t'(v)) > lim;
    ff[6] = (shortint'(40000) + shortint'(v)) == u16; ff[7] = (int'(a) + a) == 9'd88; ff[8] = (byte'(255) + byte'(0)) == u16;
    ff[9] = (byte'(255) + byte'(0)) == m1;
  end
  initial begin
    #1 clk = 1; #1;
    $display("comb %b ff %b", cb, ff);
    $display("i0 %b", (byte'(v) + byte'(100)) > 9'd140);
    $display("i1 %b", (m_t'(v) + a) > lim);
    $display("i2 %b", (pk::g_t'(v) + pk::g_t'(v)) == 9'd88);
    $display("i3 %b", (sb_t'(v) - sb_t'(200)) > m1);
    $display("i4 %b", (e_t'(a) + e_t'(a)) > lim);
    $display("i5 %b", (p_t'(v) + p_t'(v)) > lim);
    $display("i6 %b", (shortint'(40000) + shortint'(v)) == u16);
    $display("i7 %b", (int'(a) + a) == 9'd88);
    $display("i8 %b", (byte'(255) + byte'(0)) == u16);
    $display("i9 %b", (byte'(255) + byte'(0)) == m1);
    $display("s1 %b %b", re_t'(3) + 0.5 > 3, real'(7) / 2 == 3.5);
    $display("s2 %b", (6'(v) + a) inside {9'd88});
    $display("s3 %b", (m_t'(v) + a) inside {9'd88, 9'd3});
    case (m_t'(v) + a) 9'd88: $display("s4 1"); default: $display("s4 0"); endcase
    $display("s5 %b", m_t'(v) == -9'sd20);
    $display("s6 %b", -m_t'(1) == 9'h1ff);
    $display("s7 %b", (m_t'(v) << n3) == 9'd88);
    $display("s8 %b", {m_t'(v) + a} == 9'd24);
    $display("s9 %b", (n3[0] ? m_t'(v) + a : a) == 9'd88);
  end
endmodule
"#;
    assert_eq!(
        printed("cast_operand_width", src),
        [
            "comb 1010111111 ff 1010111111",
            "i0 1",
            "i1 1",
            "i2 1",
            "i3 1",
            "i4 1",
            "i5 1",
            "i6 0",
            "i7 1",
            "i8 0",
            "i9 1",
            "s1 1 1",
            "s2 1",
            "s3 1",
            "s4 1",
            "s5 0",
            "s6 1",
            "s7 1",
            "s8 1",
            "s9 1",
        ]
    );
}

/// Verilator's values, for typedefs and type parameters of a class.
#[test]
fn a_comparison_sizes_its_casts_to_class_types() {
    let src = r#"
class k #(int W = 6, type T = byte);
  typedef logic [W-1:0] o_t; typedef T t_t; typedef o_t a_t;
  static function int st(int v); return (o_t'(v) + o_t'(v)) > 12'd80; endfunction
  function void go(int v);
    typedef logic [W-1:0] l_t;
    $display("%0d a %b %b %b %b %b", W, (o_t'(v) + o_t'(v)) > 12'd80, (a_t'(v) + a_t'(v)) > 12'd80,
      (l_t'(v) + l_t'(v)) > 12'd80, (T'(v) + T'(100)) > 20'd140, (t_t'(v) + t_t'(100)) > 20'd140);
    $display("%0d b %b %b", W, (o_t'(v) + o_t'(v)) == 3'd0, (T'(v) + T'(v)) == 3'd0);
    $display("%0d c %b", W, (k#(4)::o_t'(v) + k#(4)::o_t'(v)) > 12'd20);
  endfunction
endclass
module top;
  k #(6) a; k #(8, logic [6:0]) b; int v = 300;
  initial begin
    a = new; b = new; a.go(300); b.go(300);
    $display("m %b %0d %0d", (k#(6)::o_t'(v) + k#(6)::o_t'(v)) > 12'd80, k#(6)::st(300), k#(8)::st(300));
  end
endmodule
"#;
    assert_eq!(
        printed("class_cast_operand_width", src),
        [
            "6 a 1 1 1 1 1",
            "6 b 0 0",
            "6 c 1",
            "8 a 1 1 1 1 1",
            "8 b 0 0",
            "8 c 1",
            "m 1 1 1",
        ]
    );
}

/// Verilator's values: a type parameter of a class sizes the cast's own
/// operand (§6.24.1, §8.25) and the comparison that the cast is in.
#[test]
fn a_cast_to_a_type_parameter_has_the_width_of_its_type() {
    let src = r#"
package pk; typedef logic [11:0] w_t; typedef struct packed { logic [5:0] h, l; } p_t; endpackage
class k #(type T = byte);
  typedef T t_t;
  function void go(logic [3:0] n, int v);
    T r; int i;
    r = T'(n + n); $display("o %0d", r);
    r = t_t'(n + n); $display("p %0d", r);
    i = T'(n * n); $display("q %0d", i);
    $display("e %b %b", (T'(v) + T'(v)) == 13'd6000, (t_t'(v) + t_t'(v)) == 13'd6000);
    $display("n %b", (T'(v) << 2) == 14'd12000);
  endfunction
endclass
module top; k #(logic [11:0]) a; k #(pk::w_t) b; k #(pk::p_t) c; k #(shortint) d; k #(int) e;
  initial begin a = new; b = new; c = new; d = new; e = new;
    a.go(15, 3000); b.go(15, 3000); c.go(15, 3000); d.go(15, 3000); e.go(15, 3000); end endmodule
"#;
    let each = ["o 30", "p 30", "q 225", "e 1 1", "n 1"];
    assert_eq!(printed("type_parameter_cast", src), each.repeat(5));
}
