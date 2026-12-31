// §7.2.1, §26.3: members of a packed structure that are named like the
// constants of a package that the module imports with a wildcard: parameters
// of 160 and 32 bits, a localparam, a typed parameter and an enum label. An
// import makes the names of the package visible as plain names only; it never
// gives a member another meaning. `plain` is the same register file without
// the import.
package pk;
  parameter [4:0][31:0] USERS = {32'd4, 32'd3, 32'd2, 32'd1, 32'd0};
  parameter [31:0] OWNER = 0;
  localparam LOCK = 5;
  parameter int SIZE = 1;
  typedef enum logic [1:0] {OFF, MODE} mode_t;
endpackage

`define REGISTERS \
  typedef struct packed { logic [1:0] USERS; logic OWNER, LOCK, SIZE, MODE, FREE; } strobe_t; \
  strobe_t s; \
  assign s = '{USERS: {adr == 6, adr == 5}, OWNER: adr == 0, LOCK: adr == 1, SIZE: adr == 2, \
               MODE: adr == 3, FREE: adr == 4}; \
  always_ff @(posedge clk) \
    if (rst) r <= '1; \
    else begin \
      if (s.OWNER && wr) r[0] <= d; \
      if (s.LOCK && wr) r[1] <= d; \
      if (s.SIZE && wr) r[2] <= d; \
      if (s.MODE && wr) r[3] <= d; \
      if (s.FREE && wr) r[4] <= d; \
      for (int i = 0; i < 2; i++) if (s.USERS[i] && wr) r[5 + i] <= d; \
    end \
  assign rd = s.OWNER ? r[0] : s.LOCK ? r[1] : s.SIZE ? r[2] : s.MODE ? r[3] : s.FREE ? r[4] \
            : s.USERS[0] ? r[5] : s.USERS[1] ? r[6] : 8'h00;

module importing import pk::*; (input logic clk, rst, wr, input logic [2:0] adr,
                                input logic [7:0] d, output logic [6:0][7:0] r,
                                output logic [7:0] rd);
  `REGISTERS
endmodule

module plain (input logic clk, rst, wr, input logic [2:0] adr, input logic [7:0] d,
              output logic [6:0][7:0] r, output logic [7:0] rd);
  `REGISTERS
endmodule

module bench;
  logic clk = 0, rst = 1, wr = 1;
  logic [2:0] adr = 0;
  logic [7:0] d = 0, rda, rdb;
  logic [6:0][7:0] ra, rb;
  importing u_a (.*, .r(ra), .rd(rda));
  plain u_b (.*, .r(rb), .rd(rdb));
  initial begin
    #1 clk = 1;
    #1 clk = 0;
    rst = 0;
    for (int i = 0; i < 8; i++) begin
      adr = 3'(i); d = 8'(8'h10 + i);
      #1 clk = 1;
      #1 clk = 0;
      #1 $display("T %0d %h %h %h %h", adr, ra, rda, rb, rdb);
    end
    $finish;
  end
endmodule

module top;
  bench u_bench ();
endmodule
