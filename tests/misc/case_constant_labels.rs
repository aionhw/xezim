//! §12.5: the items of a `case` are compared in the order they are written, at
//! the width of the widest of them and the selector. A fill label takes that
//! width (§5.7.1), so `'1` does not match a narrower selector.
//! A `case` of constant labels reads a lookup table when every arm assigns a
//! constant to one variable, and otherwise jumps through a table. The lookup
//! kept the last of two items with one label and 64 bits of the selector, and
//! both read `'1` as 1. the reference run prints the same values.

use xezim::simulate;

fn printed(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulate");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn the_first_of_two_items_with_one_label_is_taken() {
    let src = r#"module top;
  logic [1:0] s = 1;
  logic [7:0] c, p, m;
  always_comb case (s) 2'd0: c = 1; 2'd0: c = 2; default: c = 3; endcase
  always_comb priority case (s) 2'd0: p = 1; 2'd0: p = 2; default: p = 3; endcase
  always_comb case (s) 2'd3, 2'd0: m = 4; 2'd0, 2'd1: m = 5; default: m = 6; endcase
  initial begin
    for (int i = 0; i < 4; i++) begin
      s = i[1:0];
      #1 $display("%0d: %0d %0d %0d", i, c, p, m);
    end
    $finish;
  end
endmodule
"#;
    assert_eq!(printed(src), ["0: 1 1 4", "1: 3 3 5", "2: 3 3 6", "3: 3 3 4"]);
}

#[test]
fn a_fill_label_takes_the_width_of_the_widest_item() {
    let src = r#"module top;
  localparam P = '1;
  logic [1:0] s = 1;
  logic [7:0] v, j, p, z, w, q, f, e, g;
  always_comb case (s) '1: v = 1; 2'b01: v = 2; default: v = 3; endcase
  always_comb case (s) 2'd0: j = s + 1; 2'd1: j = s + 2; 2'd2: j = s + 3; '1: j = s + 4; endcase
  always_comb case (s) P: p = 1; 2'd1: p = 2; default: p = 3; endcase
  always_comb case (s) 2'd1: z = 1; '0: z = 2; default: z = 3; endcase
  always_comb case (s) 0: w = 1; '1: w = 2; default: w = 3; endcase
  always_comb casez (s) 4'd0: q = 1; '1: q = 2; default: q = 3; endcase
  always_comb case ('1) s[0]: f = 1; s: f = 2; default: f = 3; endcase
  initial begin
    for (int i = 0; i < 4; i++) begin
      s = i[1:0];
      #1;
      case (s) 0: e = 1; '1: e = 2; default: e = 3; endcase
      case ('1) s[0]: g = 1; s: g = 2; default: g = 3; endcase
      $display("%0d: %0d %0d %0d %0d %0d %0d %0d %0d %0d", i, v, j, p, z, w, q, f, e, g);
    end
    $finish;
  end
endmodule
"#;
    assert_eq!(
        printed(src),
        [
            "0: 3 1 3 2 1 1 3 1 3",
            "1: 2 3 1 1 3 3 3 3 3",
            "2: 3 5 3 3 3 3 3 3 3",
            "3: 1 7 3 3 3 3 2 3 2"
        ]
    );
}

#[test]
fn every_bit_of_a_wide_selector_is_compared() {
    let src = r#"module top;
  logic [64:0] s = 0;
  logic [7:0] v;
  always_comb case (s) 1: v = 1; 65'd0: v = 2; default: v = 3; endcase
  initial begin
    #1 $display("%0d", v);
    s = 65'd1;
    #1 $display("%0d", v);
    s = {1'b1, 64'd1};
    #1 $display("%0d", v);
    s = {1'b1, 64'd0};
    #1 $display("%0d", v);
    $finish;
  end
endmodule
"#;
    assert_eq!(printed(src), ["2", "1", "3", "3"]);
}

#[test]
fn a_fill_label_beside_a_member_of_an_indexed_structure() {
    let src = r#"module top;
  typedef struct packed {logic [3:0] f; logic [3:0] g;} t;
  t a [0:1];
  t [1:0] p;
  logic i = 1;
  logic [7:0] b = 1, y, z, w;
  always_comb case (a[i].f) '1: y = b; default: y = 9; endcase
  always_comb casez (p[i].f) '1: z = b; 2'd1: z = 5; default: z = 9; endcase
  always_comb case (a[i].f) 0: w = b; '1: w = 5; default: w = 9; endcase
  initial begin
    for (int n = 0; n < 16; n += 3) begin
      a[1] = {n[3:0], 4'd0};
      p = {n[3:0], 12'd0};
      #1 $display("%0d: %0d %0d %0d", n, y, z, w);
    end
    a[1] = 8'h10;
    p = 16'h1000;
    #1 $display("1: %0d %0d %0d", y, z, w);
    $finish;
  end
endmodule
"#;
    assert_eq!(
        printed(src),
        [
            "0: 9 9 1", "3: 9 9 9", "6: 9 9 9", "9: 9 9 9", "12: 9 9 9", "15: 1 1 9", "1: 9 5 9"
        ]
    );
}
