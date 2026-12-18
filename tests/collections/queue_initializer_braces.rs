//! §10.10.3: in a queue or dynamic-array declaration initializer, of a
//! module variable or a class property, braces nested in the unpacked array
//! concatenation are read as they are in an assignment of the same
//! concatenation: a braced vector concatenation is one element.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    simulate(src, 100)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

#[test]
fn nested_braces_match_the_assignment() {
    let out = lines(
        r#"
module tb;
  bit [7:0] a = 8'h12, b = 8'h34;
  bit [15:0] wd[$] = {16'h1, {a, b}};
  bit [15:0] wa[$];
  initial begin
    wa = {16'h1, {a, b}};
    $display("T|w %0d %h %0d %h", wd.size(), wd[1], wa.size(), wa[1]);
  end
endmodule
"#,
    );
    assert_eq!(out, ["T|w 2 1234 2 1234"]);
}

#[test]
fn class_property_braces_match_the_assignment() {
    let out = lines(
        r#"
module tb;
  class C;
    bit [7:0] x = 8'h12, y = 8'h34;
    bit [15:0] w[$] = {16'h1, {x, y}};
    static bit [15:0] sw[$] = {{8'h12, 8'h34}, 16'h6};
  endclass
  initial begin
    C c = new;
    $display("T|%0d %h %0d %h", c.w.size(), c.w[1], C::sw.size(), C::sw[0]);
  end
endmodule
"#,
    );
    assert_eq!(out, ["T|2 1234 2 1234"]);
}
