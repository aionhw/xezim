//! §5.9: a string literal assigned to an unpacked array of 8-bit
//! elements puts one character in each element in declared index
//! order, zero-filling past the end of the string.

use xezim::simulate;

#[test]
fn string_literal_initializes_and_assigns_byte_arrays() {
    let src = r#"
module top;
  byte a[0:4] = "hi";
  byte b[0:4];
  bit [7:0] c[4:0] = "hi";
  byte d[0:2] = "\t\n";
  initial begin
    b = "yo";
    $display("A|%0d|%0d|%0d", a[0], a[1], a[2]);
    $display("B|%0d|%0d|%0d", b[0], b[1], b[2]);
    $display("C|%0d|%0d|%0d", c[4], c[3], c[2]);
    $display("D|%0d|%0d|%0d", d[0], d[1], d[2]);
    $finish;
  end
endmodule
"#;
    let sim = simulate(src, 100).unwrap();
    let out: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(
        out,
        vec![
            "A|104|105|0",
            "B|121|111|0",
            "C|104|105|0",
            "D|9|10|0",
        ]
    );
}
