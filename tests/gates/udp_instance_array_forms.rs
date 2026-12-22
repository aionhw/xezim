//! §29.3.3 UDP instance arrays (clause 29 audit PR 5 item 5). The UDP
//! array-expansion path must route sized `[N]`, parameter `[N]` and descending
//! range `[hi:lo]` instance arrays through uniform dimension enumeration
//! (`declared_unpacked_dims`, the same pass `ai_expand_instances` uses for
//! module arrays) and bit-select every terminal per element. A stale fallback
//! in the UDP elaborator only expanded the first scalar `Range`, silently
//! leaving sized / expression-dimensional arrays as a single instance. These
//! expectations were captured from the reference simulator (byte-for-byte).

use xezim::simulate;

/// Sized `[N]` and parameter `[N]` UDP instance arrays expand element-wise and
/// bit-select each terminal, exactly like a range array. Two 4-element arrays
/// drive two halves of one 8-bit net.
#[test]
fn sized_and_parameter_instance_arrays_expand() {
    let src = r#"
primitive inv1 (q, a);
  output q;
  input a;
  table
    0 : 1;
    1 : 0;
  endtable
endprimitive

module top;
  parameter N = 4;
  reg [7:0] a;
  wire [7:0] q;
  // sized [4] -> elements [3:0]
  inv1 usz [4] (q[3:0], a[3:0]);
  // parameter-dim [N] -> elements [7:4]
  inv1 up [N] (q[7:4], a[7:4]);
  initial begin
    a = 8'b0000_0000;
    #1 $display("A0=%b Q0=%b", a, q);   // both invert: Q=1111_1111
    a = 8'b1111_1111;
    #1 $display("A1=%b Q1=%b", a, q);   // Q=0000_0000
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("array UDP expansion must not error");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with('A') && m.contains("Q0"))
        .collect();
    assert_eq!(got, vec!["A0=00000000 Q0=11111111"], "sized/param array inversion");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with('A') && m.contains("Q1"))
        .collect();
    assert_eq!(got, vec!["A1=11111111 Q1=00000000"], "sized/param array inversion (2)");
}

/// A descending `[hi:lo]` instance array routes element `[i]` to bit `i` of
/// the terminal vectors.
#[test]
fn descending_range_instance_array_expands() {
    let src = r#"
primitive inv1 (q, a);
  output q;
  input a;
  table
    0 : 1;
    1 : 0;
  endtable
endprimitive

module top;
  reg [3:0] a;
  wire [3:0] q;
  inv1 ud [3:0] (q, a);
  initial begin
    a = 4'b1010;
    #1 $display("D A=%b Q=%b", a, q);   // Q = 0101
  end
endmodule
"#;
    let sim = simulate(src, 100).expect("descending array UDP expansion must not error");
    let got: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.starts_with("D "))
        .collect();
    assert_eq!(got, vec!["D A=1010 Q=0101"], "descending array per-element inversion");
}