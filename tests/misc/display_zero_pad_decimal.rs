//! IEEE 1800-2017 §21.2.1.3: a field width with a leading 0 zero-fills a
//! decimal (`%05d` of 42 is `00042`, of -42 is `-0042`), as it already did
//! for `%h`/`%b`. `%0d` stays the minimum-width form, `%5d` still
//! space-pads, and an x/z decimal keeps its space-padded rendering.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 100).expect("simulation failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

/// `$display` (AST formatter) zero-fills a `%0Nd` field.
#[test]
fn display_zero_pad_decimal() {
    let out = lines(
        r#"
module top;
  int unsigned umax = 32'hFFFF_FFFF;
  initial begin
    $display("[%05d]", 42);
    $display("[%05d]", -42);
    $display("[%05d]", 0);
    $display("[%05d]", umax);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["[00042]", "[-0042]", "[00000]", "[4294967295]"]);
}

/// `$sformatf` with a literal template (the native bytecode formatter's
/// territory) must agree with `$display`.
#[test]
fn sformatf_zero_pad_decimal() {
    let out = lines(
        r#"
module top;
  int a = 42, b = -42, c = 0;
  int unsigned umax = 32'hFFFF_FFFF;
  string s;
  initial begin
    s = $sformatf("[%05d][%05d][%05d][%05d]", a, b, c, umax);
    $display("%s", s);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(out, ["[00042][-0042][00000][4294967295]"]);
}

/// Guards: the other width forms and radixes are unchanged.
#[test]
fn display_zero_pad_decimal_guards() {
    let out = lines(
        r#"
module top;
  logic [7:0] xv = 8'bx;
  logic [7:0] zv = 8'bz;
  int a = 42;
  string s;
  initial begin
    $display("[%5d]", 42);
    $display("[%0d]", 42);
    $display("[%0d]", -42);
    $display("[%05h]", 16'h2a);
    $display("[%08b]", 8'd5);
    $display("[%05d][%05d]", xv, zv);
    s = $sformatf("[%5d][%0d]", a, a);
    $display("%s", s);
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "[   42]",
            "[42]",
            "[-42]",
            "[0002a]",
            "[00000101]",
            "[    x][    z]",
            "[   42][42]",
        ]
    );
}
