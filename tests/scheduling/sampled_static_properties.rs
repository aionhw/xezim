//! IEEE 1800-2023 §16.5.1, §16.9.3: a static class property is sampled in the
//! Preponed region like any variable.

fn lines(src: &str) -> Vec<String> {
    let sim = xezim::simulate(src, 100_000).expect("simulate");
    sim.output
        .iter()
        .filter_map(|line| line.message.strip_prefix("T|"))
        .map(str::to_string)
        .collect()
}

/// `$sampled` in always and initial blocks and in a method, for scalars,
/// structs, elements and a specialization.
#[test]
fn procedural_sampled() {
    let got = lines(
        r#"
class G #(int N = 1); static int sm = 6; endclass
module top;
  class C; static int sm = 6; static int a[2] = '{1, 2};
    static function int f(); return $sampled(sm); endfunction endclass
  logic clk = 0; always #5 clk = !clk;
  initial begin #5 C::sm = 12; C::a[1] = 9; G#(4)::sm = 7; $display("T|%0d %0d %0d %0d", $sampled(C::sm), $sampled(C::a[1]), $sampled(G#(4)::sm), C::f()); end
  always @(posedge clk) if ($time > 10) begin C::sm++; $display("T|%0d %0d", $sampled(C::sm), C::sm); $finish; end
endmodule
"#,
    );
    assert_eq!(got, ["6 2 6 6", "12 13",]);
}

/// An assertion reads the value from before the clock edge.
#[test]
fn concurrent_assertions() {
    let got = lines(
        r#"
module top;
  class C; static int sm = 6; static bit b = 0; endclass
  logic clk = 0; int f = 0, h = 0, r = 0; always #5 clk = !clk;
  always @(posedge clk) begin C::sm = 12; C::b = !C::b; end
  a: assert property (@(posedge clk) $time < 10 |-> C::sm == 6) else f++;
  b: cover property (@(posedge clk) C::sm == 12) h++;
  c: cover property (@(posedge clk) $rose(C::b)) r++;
  initial begin #37 $display("T|%0d %0d %0d", f, h, r); $finish; end
endmodule
"#,
    );
    assert_eq!(got, ["0 3 2"]);
}
