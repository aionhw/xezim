//! §23.3.2.3, §23.3.2.4, §23.9: an implicit `.name` connection, and each
//! port a `.*` fills, connects the same-named net visible at the instance.
//! Inside a generate block that is the block's own declaration (or an
//! enclosing block's), which hides a same-named net of the module; both
//! connected to the module-scope net, so the block's net read z and the
//! module's net got every block's driver. Forms: if, case and for blocks,
//! nested blocks, an inout port of an interface, and an instance at module
//! scope, which keeps the module's net.

use xezim::simulate;

const SRC: &str = r#"
module drv (output logic o);
  initial begin o = 0; #5 o = 1; end
endmodule
module rd (input logic o, output logic seen);
  assign seen = o;
endmodule
interface cif (inout clk);
  bit drive = 0; bit o_clk = 0;
  task automatic start(); drive = 1; o_clk = 1; endtask
  assign clk = drive ? o_clk : 1'bz;
endinterface
module top;
  wire o;
  logic s_top;
  if (1) begin : gi
    wire o;
    drv u(.o);
  end
  for (genvar k = 0; k < 2; k++) begin : g
    wire o;
    drv u(.*);
    wire clk;
    cif ci(.clk);
    initial ci.start();
  end
  if (1) begin : outer
    wire o;
    if (1) begin : inner
      drv u(.o);
    end
    if (1) begin : inner2
      wire o;
      drv u(.*);
    end
  end
  case (1)
    1: begin : gc
      wire o;
      logic seen;
      drv u(.o);
      rd r(.o, .seen);
    end
  endcase
  rd rt(.o, .seen(s_top));
  initial #7 begin
    $display("GI %b", gi.o);
    $display("G %b %b CLK %b %b", g[0].o, g[1].o, g[0].clk, g[1].clk);
    $display("NESTED %b %b", outer.o, outer.inner2.o);
    $display("CASE %b %b", gc.o, gc.seen);
    $display("TOP %b %b", o, s_top);
  end
endmodule
"#;

#[test]
fn implicit_connections_in_generate_blocks_bind_the_block_net() {
    let sim = simulate(SRC, 100).unwrap_or_else(|e| panic!("rejected: {e}"));
    let msgs: Vec<&str> = sim.output.iter().map(|l| l.message.trim_end()).collect();
    for want in ["GI 1", "G 1 1 CLK 1 1", "NESTED 1 1", "CASE 1 1", "TOP z z"] {
        assert!(msgs.contains(&want), "missing {want:?} in {msgs:?}");
    }
}
