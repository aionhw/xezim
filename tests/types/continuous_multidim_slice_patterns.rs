//! IEEE 1800-2023 §7.4.6, §10.9.1, §10.10: a continuous assignment
//! pattern to a multidimensional unpacked-array part select spreads over the
//! selected elements only. A default unbased-unsized 1 fills every element bit.

use xezim::simulate;

#[test]
fn continuous_multidim_slice_default_patterns_spread() {
    let sim = simulate(
        r#"
`timescale 1ns/1ps
module ce_mux (
  input wire logic [1:0] d_i [8:0],
  input wire logic [8:0] s_i,
  output logic [1:0] m_o
);
  logic [8:0] d_trans [1:0];
  for (genvar i = 0; i < 2; i++) begin : g_trans_outer
    for (genvar j = 0; j < 9; j++) begin : g_trans_inner
      assign d_trans[i][j] = d_i[j][i];
    end
  end
  for (genvar i = 0; i < 2; i++) begin : g_mux
    assign m_o[i] = |(s_i & d_trans[i]);
  end
endmodule

module top;
  logic [8:0] sel = 9'h000;
  logic [1:0] dyn = 2'bxx;
  logic [1:0] src [1:0][8:0];
  logic [1:0] dst [1:0][8:0];
  logic [1:0] asc [1:0][0:8];
  wire [1:0] m [1:0];

  for (genvar bank = 0; bank < 2; bank++) begin : g_bank
    for (genvar i = 0; i < 7; i++) begin : g_data
      assign src[bank][i] = dyn;
      assign dst[bank][i] = src[bank][i];
    end
    assign src[bank][8:7] = '{default: '1};
    assign dst[bank][8:7] = src[bank][8:7];
    assign asc[bank][7:8] = '{default: '1};
    ce_mux u_mux (.d_i(dst[bank]), .s_i(sel), .m_o(m[bank]));
  end

  initial begin
    #1 sel = 9'h080;
    #1 $display("SRC7=%b DST7=%b M0=%b SRC8=%b DST8=%b M1=%b FREE=%b ASC7=%b ASC8=%b",
                src[0][7], dst[0][7], m[0], src[1][8], dst[1][8], m[1],
                src[0][6], asc[0][7], asc[0][8]);
    $finish;
  end
endmodule
"#,
        2_000,
    )
    .expect("simulate");
    let lines: Vec<_> = sim.output.iter().map(|out| out.message.as_str()).collect();
    assert!(
        lines.contains(&"SRC7=11 DST7=11 M0=11 SRC8=11 DST8=11 M1=11 FREE=xx ASC7=11 ASC8=11"),
        "{lines:?}"
    );
}

/// §6.6.1: a net cell resolves its slice driver and its separate driver.
#[test]
fn slice_driver_resolves_with_overlapping_cell_driver() {
    let sim = xezim::simulate(
        r#"
module top;
  wire [7:0] a [0:1][0:1];
  wire [7:0] ordinary;
  logic [7:0] src = 8'h55;
  assign a[0][0:1] = '{src,src};
  assign a[0][1] = 8'haa;
  assign ordinary = src;
  assign ordinary = 8'haa;
  initial begin
    #2 $display("T|lane0=%h lane1=%h ordinary=%h",a[0][0],a[0][1],ordinary);
    $finish;
  end
endmodule
"#,
        10_000,
    )
    .expect("simulate");
    let messages: Vec<_> = sim.output.iter().map(|line| line.message.as_str()).collect();
    assert!(messages.contains(&"T|lane0=55 lane1=xx ordinary=xx"), "{messages:?}");
}
