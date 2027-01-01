//! Wave 3 WP-7 — method-local/formal scope, 2-state scrubbing & packed-array
//! formals (#3217, #3202, #3201, #3172).
//!
//! 1. #3217: bit/part-selects on untyped package constants used inside class
//!    methods (`p::N[31:24]`, `p::N[k*8 +: 8]`) evaluate their slices.
//! 2. #3172: packed-array formal elements (`logic [3:0][7:0] bytes; bytes[i]`)
//!    preserve their element width on read/write in both interpreted and
//!    compiled modes.
//! 3. #3202: a 4-state method-local variable that shares a bare name with a
//!    module 2-state variable is NOT 2-state-scrubbed (keeps its x/z).
//! 4. #3201: 2-state static class properties and 2-state struct members inside
//!    class properties DO scrub x/z on store.
//! All expected values were verified byte-for-byte against reference simulators.

use xezim::simulate;

fn run(src: &str) -> Vec<String> {
    simulate(src, 100_000)
        .unwrap_or_else(|e| panic!("simulate failed: {e}"))
        .output
        .iter()
        .map(|o| o.message.clone())
        .collect()
}

fn has(messages: &[String], needle: &str) -> bool {
    messages.iter().any(|m| m.contains(needle))
}

#[test]
fn unttyped_package_constant_selects_in_class_methods_3217() {
    let out = run(
        r#"
package p;
  localparam N = 32'h12345679;
endpackage
class packer;
  function logic [7:0] range(); return p::N[31:24]; endfunction
  function logic [7:0] indexed(int k); return p::N[8*k +: 8]; endfunction
  function logic [7:0] concat(); return {p::N[3], p::N[0]}; endfunction
endclass
module top;
  packer pk = new;
  initial $display("T|%h %h %h", pk.range(), pk.indexed(1), pk.concat());
endmodule
"#,
    );
    assert!(
        has(&out, "T|12 56 03"),
        "untyped package constant part/select in class method broken: {out:?} (expect T|12 56 03)"
    );
}

#[test]
fn packed_array_formal_element_width_3172() {
    // #3172: `bytes[i]` on a `logic [3:0][7:0] bytes` packed formal keeps the
    // 8-bit element width for reads (and writes) in interpreted and compiled
    // paths. bytes[1] of 32'h44332211 is byte 0x22.
    let out = run(
        r#"
class packer;
  function logic [7:0] pick(logic [3:0][7:0] bytes, int i); return bytes[i]; endfunction
  function logic [7:0] poke(logic [3:0][7:0] bytes); bytes[2] = 8'hab; return bytes[2]; endfunction
endclass
module top;
  packer pk = new;
  initial $display("T|%h %h", pk.pick(32'h44332211, 1), pk.poke(32'h0));
endmodule
"#,
    );
    assert!(
        has(&out, "T|22 ab"),
        "packed-array formal element width broken: {out:?} (expect T|22 ab)"
    );
}

#[test]
fn method_local_shadowed_by_module_two_state_keeps_xz_3202() {
    // #3202: the module declares a 2-state `p::two_t s`; a method-local 4-state
    // `mixed_t s` (logic `a` field) must keep x's from `x = 8'bxxxx0001`.
    let out = run(
        r#"
package p;
  typedef struct packed { bit [7:0] a; bit [7:0] b; } two_t;
endpackage
module top;
  typedef struct packed { logic [7:0] a; bit [7:0] b; } mixed_t;
  p::two_t s;
  class C;
    function automatic logic [15:0] same_name(logic [7:0] x);
      mixed_t s = 16'hffff; s.a = x; return s;
    endfunction
  endclass
  C c = new; logic [7:0] x = 8'bxxxx0001;
  initial $display("T|%b", c.same_name(x));
endmodule
"#,
    );
    assert!(
        has(&out, "T|xxxx000111111111"),
        "method-local 4-state var wrongly 2-state-scrubbed: {out:?} (expect T|xxxx000111111111)"
    );
}

#[test]
fn two_state_class_property_scrubs_xz_3201() {
    // #3201: a 2-state static class property and a 2-state struct member inside
    // a class property both scrub x/z on store (`x = 8'bxxxx0001` -> 00000001).
    let out = run(
        r#"
package p;
  typedef struct packed { bit [7:0] a; bit [7:0] b; } two_t;
endpackage
module top;
  class C;
    static bit [7:0] sb;
    p::two_t ps;
  endclass
  C c = new; logic [7:0] x = 8'bxxxx0001;
  initial begin
    C::sb = x; c.ps.a = x;
    $display("T|%b %b", C::sb, c.ps.a);
  end
endmodule
"#,
    );
    assert!(
        has(&out, "T|00000001 00000001"),
        "2-state class property struct member not scrubbed: {out:?} (expect T|00000001 00000001)"
    );
}