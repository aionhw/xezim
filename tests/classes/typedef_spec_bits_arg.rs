//! IEEE 1800-2017 §8.25, §20.6.2: `$bits` of a type is a constant, so a
//! specialization argument written with it (`typedef mem #($bits(addr_t))
//! mem_bits;`) is the number it names. The argument was kept as text: an
//! object of the typedef got the right parameter but its own types were
//! sized wrong (`$bits(base)` read 2), and a class extending the typedef took
//! the parameter's default (32), truncating the stored values. Written
//! straight in an `extends` clause (`extends mem #($bits(addr_t))`, the
//! tvip-axi memory's shape, with the typedef in a package) the class's own
//! types were sized 2 bits.

#[test]
fn typedef_specialization_folds_a_bits_argument() {
    let src = r#"
package p;
typedef logic [63:0] addr_t;
class mem #(int AW = 32);
  typedef bit [AW-1:0] a_t;
  a_t last;
  function void put(a_t base);
    last = base;
    $display("T|AW=%0d bits=%0d base=%h", AW, $bits(base), base);
  endfunction
endclass
typedef mem #($bits(addr_t)) mem_bits;
class sub_bits extends mem_bits; endclass
class sub_direct extends mem #($bits(addr_t)); endclass
endpackage
module top;
  import p::*;
  initial begin
    mem_bits m;
    sub_bits s;
    sub_direct d;
    m = new();
    s = new();
    d = new();
    m.put(64'h0000_6258_b128_696a);
    s.put(64'h0000_6258_b128_696a);
    d.put(64'h0000_6258_b128_696a);
    $display("T|last=%0d", $bits(s.last));
  end
endmodule
"#;
    let sim = xezim::simulate(src, 100).expect("simulate $bits specialization argument");
    let got: Vec<_> = sim
        .output
        .iter()
        .map(|line| line.message.as_str())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(
        got,
        [
            "T|AW=64 bits=64 base=00006258b128696a",
            "T|AW=64 bits=64 base=00006258b128696a",
            "T|AW=64 bits=64 base=00006258b128696a",
            "T|last=64",
        ]
    );
}
