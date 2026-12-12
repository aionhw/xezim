//! §27.5, §6.20.2, §10.9.1: a localparam in a generate block takes the value
//! of its assignment pattern as one in the module body does. A packed array
//! or vector localparam given an assignment pattern (`'{3'd3, 3'd2, 3'd1,
//! 3'd0}`, `'{Dw'(32'd7), ...}`, `'{1,1,1,1,0,0,0,0}`) read 0 in an if- or
//! for-generate block, in place and through a child's parameter override
//! (the shape of OpenTitan's prim_lfsr testbench), and a packed struct or
//! array of packed structs given a pattern read 0 too. A concatenation and
//! an unpacked-array pattern were already right.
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
fn packed_pattern_localparam_in_generate_blocks() {
    let out = lines(
        r#"
module top;
  if (1) begin : gi
    localparam logic [3:0][2:0] D = '{3'd3, 3'd2, 3'd1, 3'd0};
    localparam logic [7:0]      F = '{1,1,1,1,0,0,0,0};
    localparam int              U [2] = '{7, 9};
    initial $display("T|if  D=%h F=%h U=%0d,%0d", D, F, U[0], U[1]);
  end
  for (genvar k = 5; k <= 5; k++) begin : gf
    localparam int Dw = $clog2(k);
    localparam int Dc = 3;
    localparam logic [3:0][Dw-1:0] A = '{Dw'(32'd3), Dw'(32'd2), Dw'(32'd1), Dw'(32'd0)};
    localparam logic [3:0][Dw-1:0] B = '{3'd3, 3'd2, 3'd1, 3'd0};
    localparam logic [3:0][Dc-1:0] C = '{Dc'(32'd3), Dc'(32'd2), Dc'(32'd1), Dc'(32'd0)};
    localparam logic [3:0][Dw-1:0] E = {3'd3, 3'd2, 3'd1, 3'd0};
    localparam logic [7:0]         F = '{1,1,1,1,0,0,0,0};
    localparam logic [3:0][Dw-1:0] DF = '{default: 3'd5};
    initial $display("T|for A=%h B=%h C=%h E=%h F=%h DF=%h", A, B, C, E, F, DF);
    if (1) begin : nest
      localparam logic [3:0][2:0] ND = '{3'd3, 3'd2, 3'd1, 3'd0};
      initial $display("T|nested ND=%h", ND);
    end
  end
  case (1)
    1: begin : gc
      typedef struct packed { logic [3:0] a; logic [3:0] b; } s_t;
      localparam s_t S = '{a:4'h3, b:4'h4};
      localparam s_t [1:0] SA = '{'{a:4'h5, b:4'h6}, '{a:4'h7, b:4'h8}};
      initial $display("T|case S=%h SA=%h", S, SA);
    end
  endcase
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T|case S=34 SA=5678",
            "T|for A=688 B=688 C=688 E=688 F=f0 DF=b6d",
            "T|if  D=688 F=f0 U=7,9",
            "T|nested ND=688",
        ],
        "{out:?}"
    );
}

/// The prim_lfsr testbench shape: the pattern sizes its elements by a
/// localparam of the iteration and reaches the child as an override.
#[test]
fn packed_pattern_localparam_reaches_a_child_override() {
    let out = lines(
        r#"
module dut #(parameter int unsigned W = 8, localparam int unsigned IW = $clog2(W),
             parameter logic [W-1:0][IW-1:0] Perm = '0);
  initial begin
    logic [W-1:0] t; t = '0;
    for (int k = 0; k < W; k++) t[Perm[k]] = 1'b1;
    $display("T|W=%0d Perm=%h t=%b", W, Perm, t);
  end
endmodule
module top;
  for (genvar k = 5; k <= 8; k += 3) begin : g
    localparam int Dw = $clog2(k);
    localparam logic [7:0][Dw-1:0] P = '{Dw'(32'd7), Dw'(32'd6), Dw'(32'd5), Dw'(32'd4),
                                          Dw'(32'd3), Dw'(32'd2), Dw'(32'd1), Dw'(32'd0)};
    initial $display("T|k=%0d P=%h", k, P);
    dut #(.W(k), .Perm(P)) u();
  end
endmodule
"#,
    );
    assert_eq!(
        out,
        [
            "T|W=5 Perm=4688 t=11111",
            "T|W=8 Perm=fac688 t=11111111",
            "T|k=5 P=fac688",
            "T|k=8 P=fac688",
        ],
        "{out:?}"
    );
}
