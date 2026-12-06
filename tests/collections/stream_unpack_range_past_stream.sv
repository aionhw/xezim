// IEEE 1800-2023 §11.4.14.3, §11.4.14.4: unpacking into `d with [0 +: len]`
// after `len` was unpacked from the same stream. A stream with fewer bits than
// the range needs is an error; only the elements the stream fills are
// written, so a length read from the stream does not size the array.
class P;
  int len;
  byte d[];
endclass
module top;
  P r;
  initial begin
    r = new;
    {>>{r.len, r.d with [0 +: r.len]}} = 48'h000f_4240_aabb;
    $display("T|len %0d size %0d d0 %h d1 %h", r.len, r.d.size(), r.d[0], r.d[1]);
    {>>{r.len, r.d with [0 +: r.len]}} = 56'h0000_0002_ccdd_ee;
    $display("T|len %0d size %0d d0 %h d1 %h", r.len, r.d.size(), r.d[0], r.d[1]);
  end
endmodule
