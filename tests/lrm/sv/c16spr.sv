// IEEE 1800-2023 §16.5 (#1717): an assertion whose body is a *referenced*
// sequence/property carries that declaration's clock inside the body, which
// the parser cannot peel. Both the bare sequence-as-body form and the
// property-that-wraps-a-sequence form (previously silently dropped) must
// recover the declaration's clock and fire on it like their inline
// equivalent: a pass action on a true preponed sample, a fail action on a
// false one. Validated byte-for-byte against Questa (same 12 lines).
module c16spr;
  logic clk = 0;
  logic a = 0;
  always #5 clk = ~clk;
  initial begin #2 a = 1; #8 a = 0; #8 a = 1; #10 a = 0; end

  sequence sa; @(posedge clk) a; endsequence

  // Bare referenced sequence as the whole body.
  aa: assert property (sa) $display("T|A|P t=%0t", $time); else $display("T|A|F t=%0t", $time);

  // A declared property whose body is just that sequence (sequence
  // referenced from inside a property declaration).
  property pc; sa; endproperty
  ac: assert property (pc) $display("T|C|P t=%0t", $time); else $display("T|C|F t=%0t", $time);

  initial begin #60 $display("T|done"); $finish; end
endmodule