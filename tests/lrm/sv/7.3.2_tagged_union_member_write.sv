// IEEE 1800-2023 §7.3.2/§11.9: a member of a tagged union may be written with
// dot notation when it is the current tag; writing a wrong-tag member is a
// run-time error. This mirrors the kirimasim ch11 regression (dot-write
// replaces the active member's payload in place; the tag bits are unchanged).
module tu_write;
  typedef union tagged {
    int Int;
    bit [7:0] Byte;
    real R;
  } tu_t;

  tu_t t;

  initial begin
    t = tagged Int 5;
    $display("T|w|int-read=%0d", t.Int);
    t = tagged Byte 8'hA5;
    t.Byte = 8'h3C;                 // current tag matches -> legal in-place write
    $display("T|w|byte2=%h", t.Byte);
    $display("T|w|byte-again=%h", t.Byte);   // still Byte after the write
    t = tagged R 1.5;
    t.R = 2.5;                      // matching real member
    $display("T|w|real=%.1f", t.R);
    $finish;
  end
endmodule

// A wrong-tag dot write is a run-time error, not a compile-time one.
module tu_write_mismatch;
  typedef union tagged { int Int; bit [7:0] Byte; } tu_t;
  tu_t t;
  initial begin
    t = tagged Int 5;
    t = tagged Byte 8'hA5;
    t.Int = 7;                      // tag is Byte -> run-time error
  end
endmodule