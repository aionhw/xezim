//! Event-edge gating: a fire must not be elided when the block reads its
//! clock as DATA (§9.2, §9.4.1).
//!
//! The edge engine drops true clock signals from a block's data-read set,
//! because a free-running clock toggles every cycle and leaving it in the
//! change-check would never let a flop skip. A block of the form
//! `always @(cen or clk)` with `if (clk === 1'b1 && ...)` inside, however,
//! branches on the clock's LEVEL. Its outcome after a fire caused by `cen`
//! therefore differs from the following clock edge even when every tracked
//! data input is unchanged. Gating such a block on "no data-input change"
//! elides the clocked fire, and any write the body performs with it.
//!
//! This is the shape the ARM `RAM_2048x32` UD model uses (it latches its
//! controls on a `clk`/`cen` change and commits the memory row on the clock
//! edge), so the elision loses a memory write. Two identical instances
//! differing only in `cen`'s time-0 value used to disagree: the one whose
//! `cen` toggled recorded no row.
//!
//! `XEZIM_EVENT_EDGE=0` also made this pass — the elision was the whole
//! difference — and inserting a `$display` in the body hid it by making the
//! block opaque (non-gateable). The `$display` here sits in the testbench,
//! not in the gateable block, so the elision stays live.

use xezim::simulate;

#[test]
fn clock_read_as_data_is_not_gated_away() {
    let result = simulate(
        r#"
module mem_model (
    input  wire        CLK,
    input  wire        CEN,     // active low
    input  wire        GWEN,    // 0 = write
    input  wire [10:0] A,
    input  wire [31:0] D,
    input  wire [31:0] WEN
);
  reg [255:0] mem [0:255];
  reg [255:0] row, row_mask, new_data;
  integer     row_address, mux_address;
  reg         CEN_int, GWEN_int, LAST_CLK;
  reg  [10:0] A_int;
  reg  [31:0] D_int, WEN_int, write_enable;

  integer i;
  initial begin
    for (i = 0; i < 256; i = i + 1) mem[i] = {256{1'b0}};
    row = 0; row_mask = 0; new_data = 0;
    row_address = 0; mux_address = 0;
    LAST_CLK = 1'b0; CEN_int = 1'b1; GWEN_int = 1'b1;
    A_int = 0; D_int = 32'h0; WEN_int = 32'h0;
  end

  // The write lives in a task that reads the module-scope latches.
  task automatic read_write;
    begin
      if (CEN_int === 1'b0) begin
        mux_address = A_int & 3'b111;
        row_address = A_int >> 3;
        row         = mem[row_address];
        write_enable = ~({32{GWEN_int}} | WEN_int);
        // Byte-per-bit spread of the 32-bit lanes into the 256-bit row.
        row_mask = {7'b0, write_enable[31], 7'b0, write_enable[30],
                    7'b0, write_enable[29], 7'b0, write_enable[28],
                    7'b0, write_enable[27], 7'b0, write_enable[26],
                    7'b0, write_enable[25], 7'b0, write_enable[24],
                    7'b0, write_enable[23], 7'b0, write_enable[22],
                    7'b0, write_enable[21], 7'b0, write_enable[20],
                    7'b0, write_enable[19], 7'b0, write_enable[18],
                    7'b0, write_enable[17], 7'b0, write_enable[16],
                    7'b0, write_enable[15], 7'b0, write_enable[14],
                    7'b0, write_enable[13], 7'b0, write_enable[12],
                    7'b0, write_enable[11], 7'b0, write_enable[10],
                    7'b0, write_enable[9],  7'b0, write_enable[8],
                    7'b0, write_enable[7],  7'b0, write_enable[6],
                    7'b0, write_enable[5],  7'b0, write_enable[4],
                    7'b0, write_enable[3],  7'b0, write_enable[2],
                    7'b0, write_enable[1],  7'b0, write_enable[0]} << mux_address;
        new_data = {7'b0, D_int[31], 7'b0, D_int[30],
                    7'b0, D_int[29], 7'b0, D_int[28],
                    7'b0, D_int[27], 7'b0, D_int[26],
                    7'b0, D_int[25], 7'b0, D_int[24],
                    7'b0, D_int[23], 7'b0, D_int[22],
                    7'b0, D_int[21], 7'b0, D_int[20],
                    7'b0, D_int[19], 7'b0, D_int[18],
                    7'b0, D_int[17], 7'b0, D_int[16],
                    7'b0, D_int[15], 7'b0, D_int[14],
                    7'b0, D_int[13], 7'b0, D_int[12],
                    7'b0, D_int[11], 7'b0, D_int[10],
                    7'b0, D_int[9],  7'b0, D_int[8],
                    7'b0, D_int[7],  7'b0, D_int[6],
                    7'b0, D_int[5],  7'b0, D_int[4],
                    7'b0, D_int[3],  7'b0, D_int[2],
                    7'b0, D_int[1],  7'b0, D_int[0]} << mux_address;
        if (GWEN_int !== 1'b1) begin
          row = (row & ~row_mask) | (row_mask & new_data);
          mem[row_address] = row;
        end
      end
    end
  endtask

  // Level-sensitive list, and the body branches on CLK's level.
  always @(CEN or CLK) begin
    if (CLK === 1'b1 && LAST_CLK === 1'b0) begin
      CEN_int  = CEN;
      LAST_CLK = CLK;
      if (CEN_int != 1'b1) begin
        GWEN_int = GWEN;
        A_int    = A;
        D_int    = D;
        WEN_int  = WEN;
      end
      read_write;
    end else begin
      LAST_CLK = CLK;
    end
  end
endmodule

module tb;
  reg         clk = 1'b0;
  always #5 clk = ~clk;

  // Identical stimulus; only the time-0 value of CEN differs.
  reg         cena = 1'b0, cenb = 1'b1;
  reg         gwena = 1'b1, gwenb = 1'b1;
  reg  [10:0] aa = 11'd0, ab = 11'd0;
  reg  [31:0] da = 32'h0, db = 32'h0;
  reg  [31:0] wena = {32{1'b1}}, wenb = {32{1'b1}};

  mem_model ra (.CLK(clk), .CEN(cena), .GWEN(gwena), .A(aa), .D(da), .WEN(wena));
  mem_model rb (.CLK(clk), .CEN(cenb), .GWEN(gwenb), .A(ab), .D(db), .WEN(wenb));

  initial begin
    #22;
    @(negedge clk);
    #2;
    cena = 1'b0; gwena = 1'b0; aa = 11'd100; da = 32'hA5A5_0000; wena = 32'h0;
    cenb = 1'b0; gwenb = 1'b0; ab = 11'd100; db = 32'hA5A5_0000; wenb = 32'h0;
    @(posedge clk);
    #1;
    $display("rowA=%h", ra.mem[12]);
    $display("rowB=%h", rb.mem[12]);
    $finish;
  end
endmodule
"#,
        1000,
    )
    .expect("simulation");

    let lines: Vec<_> = result.output.iter().map(|e| e.message.as_str()).collect();
    let want = "1000100000100010100010000010001000000000000000000000000000000000";
    assert!(
        lines.iter().any(|l| l.contains(&format!("rowA={want}"))),
        "cen already low: the write was lost, {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains(&format!("rowB={want}"))),
        "cen low after toggling: the clocked fire was elided, {lines:?}"
    );
}
