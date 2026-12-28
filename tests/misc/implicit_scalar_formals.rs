//! §13.5: a bare name inherits the previous type but a new
//! direction without a type starts a one-bit, four-state formal.

#[test]
fn a_new_direction_ends_type_inheritance() {
    let src = r#"
module top;
  function automatic [8:0] pack_bits(input [3:0] a, b, input x = 4'hc);
    return {a, b, x};
  endfunction
  function automatic [8:0] legacy;
    input [3:0] a, b;
    input x;
    legacy = {a, b, x};
  endfunction
  task automatic copy(input [3:0] a, b, input x, zbit, output y, inout q);
    $display("%b %b %b %b %b", a, b, x, zbit, q);
    y = a;
    q = ~q;
  endtask
  logic [3:0] arg = 4'h9;
  wire [8:0] ansi = pack_bits(arg, 4'he, 4'hb);
  wire [8:0] old_style = legacy(arg, 4'he, 4'hb);
  initial begin
    logic [3:0] y, q;
    q = 4'he;
    #1;
    $display("%h %h", ansi, old_style);
    $display("%h %h", pack_bits(.b(4'he), .a(arg), .x(4'hb)), pack_bits(arg, 4'he));
    copy(arg, 4'he, 4'b111x, 4'b010z, y, q);
    $display("%b %b", y, q);
  end
endmodule
"#;
    // {4'h9, 4'he, 1'b1} = 9'h13d. The default has bit zero clear.
    let result = xezim::simulate(src, 100).unwrap();
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.trim())
        .collect();
    assert_eq!(
        lines,
        ["13d 13d", "13d 13c", "1001 1110 x z 0", "0001 0001"]
    );
}

/// §13.5.1: the same conversion applies after a caller becomes hot.
/// A string port keeps the free function out of the inline path.
#[test]
fn method_and_delegated_calls_keep_the_declared_width() {
    let src = r#"
module top;
  parameter int W = 4;
  function automatic int pick(input string tag, input [W-1:0] a, input x);
    return (a || x) ? 7 : 3;
  endfunction
  class C;
    function int call_pick();
      return pick("tag", 8'h10, 8'h02);
    endfunction
    function void update(input [3:0] a, output y, inout q);
      y = a;
      q = ~q;
    endfunction
    function logic [7:0] use_update();
      logic [3:0] y, q;
      q = 4'he;
      update(4'hb, y, q);
      return {y, q};
    endfunction
    static function logic [8:0] pack_bits(input [3:0] a, b, input x);
      return {a, b, x};
    endfunction
  endclass
  initial begin
    C c = new;
    int errors = 0;
    for (int i = 0; i < 65; i++) begin
      if (c.call_pick() !== 3) errors++;
      if (c.use_update() !== 8'h11) errors++;
      if (C::pack_bits(4'h9, 4'he, 4'hb) !== 9'h13d) errors++;
    end
    $display("errors=%0d", errors);
  end
endmodule
"#;
    let result = xezim::simulate(src, 100).unwrap();
    assert_eq!(result.output.len(), 1);
    assert_eq!(result.output[0].message.trim(), "errors=0");
}
