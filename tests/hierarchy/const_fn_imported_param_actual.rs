//! §13.4.3, §26.3: the actuals of a constant function call are evaluated in
//! the calling scope, so a package parameter the calling module imports
//! (`vbits(NA)` under `import p::*`, a header import, `import p::NB`) is read
//! there. In a child whose parent does not import the package, the dimension
//! the call sized was 1 bit wide, a port sized by it was 1 bit and a generate
//! condition on it took the wrong branch (OpenTitan's `otp_ctrl` shape).
//! `vbits(p::NA)` and a localparam set from the call were already right.
use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let mut out: Vec<String> = simulate(src, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|l| l.message.clone())
        .filter(|m| m.starts_with("T|"))
        .collect();
    out.sort();
    out
}

#[test]
fn constant_function_actual_reads_a_parameter_the_child_imports() {
    let out = lines(
        r#"
package util_pkg;
  function automatic integer vbits(integer value);
    return (value == 1) ? 1 : $clog2(value);
  endfunction
  parameter int NA = 9;
  parameter int NB = 17;
endpackage
package cfg_pkg;
  typedef enum int { A, B, C, D, E, F, G, H, I, NumIdx } idx_e;
  parameter int NumAgents = int'(NumIdx);
endpackage
module m_body ();
  import util_pkg::*;
  logic [vbits(NA)-1:0] a;
  logic [util_pkg::vbits(NA)-1:0] b;
  logic [vbits(NA + 8)-1:0] c;
  logic [vbits(util_pkg::NA)-1:0] d;
  initial begin
    a = 9;
    $display("T|body a=%0d/%0d b=%0d c=%0d d=%0d", $bits(a), a, $bits(b), $bits(c), $bits(d));
  end
endmodule
module m_hdr import cfg_pkg::*; #(parameter int P = 0) ();
  import util_pkg::vbits;
  logic [vbits(NumAgents)-1:0] idx;
  initial begin
    idx = 9;
    $display("T|hdr%0d idx=%0d/%0d", P, $bits(idx), idx);
  end
endmodule
module m_item ();
  import util_pkg::vbits;
  import util_pkg::NB;
  logic [vbits(NB)-1:0] a;
  initial $display("T|item a=%0d", $bits(a));
endmodule
module m_port import util_pkg::*; (input logic [vbits(NA)-1:0] i);
  initial #1 $display("T|port i=%0d/%0d", $bits(i), i);
endmodule
module m_gen ();
  import util_pkg::*;
  if (vbits(NA) == 4) begin : g4
    initial $display("T|gen 4");
  end else begin : gx
    initial $display("T|gen other");
  end
endmodule
module top;
  logic [3:0] x = 4'd9;
  m_body ub ();
  m_hdr uh0 ();
  m_hdr #(.P(5)) uh1 ();
  m_item ui ();
  m_port up (.i(x));
  m_gen ug ();
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T|body a=4/9 b=4 c=5 d=4",
            "T|gen 4",
            "T|hdr0 idx=4/9",
            "T|hdr5 idx=4/9",
            "T|item a=5",
            "T|port i=4/9",
        ],
        "{out:#?}"
    );
}
