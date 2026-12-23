// e6_clocked_rtl: a plain digital pipeline on a non-overlapping two-phase
// clock: two counters, a 32-bit Galois LFSR, a four-state FSM with a
// combinational next-state block, and a three-stage datapath whose stages
// alternate between the phases. Four-state `logic` throughout.
`timescale 1ns/1ns
module top;
`ifndef N
  `define N 1000000
`endif
  logic phi1 = 1'b0, phi2 = 1'b0;
  always begin
    #1 phi1 = 1'b1;
    #4 phi1 = 1'b0;
    #1 phi2 = 1'b1;
    #4 phi2 = 1'b0;
  end

  localparam logic [1:0] IDLE = 2'd0, LOAD = 2'd1, RUN = 2'd2, DRAIN = 2'd3;
  logic [31:0] cyc = 32'd0, cnt_b = 32'd0, lfsr = 32'h1;
  logic [31:0] s1 = 32'd0, s2 = 32'd0, s3 = 32'd0, acc = 32'd0;
  logic [7:0]  run_len = 8'd0;
  logic [1:0]  state = IDLE, next_state;
  logic [15:0] visits = 16'd0;

  always @(posedge phi1) begin
    cyc  <= cyc + 32'd1;
    lfsr <= {lfsr[30:0], 1'b0} ^ (lfsr[31] ? 32'h04c11db7 : 32'h0);
    s1   <= lfsr + cnt_b;
    s3   <= s2 ^ {s2[15:0], s2[31:16]};
  end

  always_comb begin
    next_state = state;
    case (state)
      IDLE:  if (lfsr[3:0] == 4'hf) next_state = LOAD;
      LOAD:  next_state = RUN;
      RUN:   if (run_len == 8'd0) next_state = DRAIN;
      DRAIN: if (s3[0]) next_state = IDLE;
    endcase
  end

  always @(posedge phi2) begin
    cnt_b <= cnt_b + 32'd3;
    s2    <= s1 + (s1 >> 3);
    state <= next_state;
    case (state)
      LOAD:    run_len <= lfsr[7:0];
      RUN:     run_len <= run_len - 8'd1;
      default: run_len <= run_len;
    endcase
    if (state == RUN) acc <= acc + s3;
    else              acc <= acc ^ {acc[0], acc[31:1]};
    if (state == LOAD) visits <= visits + 16'd1;
  end

  initial begin
    if ($test$plusargs("bench_setup")) $finish;
    #(`N * 10);
    $display("CHECKSUM e6_clocked_rtl cycles=%0d lfsr=%h acc=%h s3=%h state=%0d visits=%0d",
             cyc, lfsr, acc, s3, state, visits);
    $finish;
  end
endmodule
