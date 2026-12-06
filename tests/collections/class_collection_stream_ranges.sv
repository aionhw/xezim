// IEEE 1800-2023 §11.4.14.4, §7.5, §7.10, §8.4: a slice or `with [range]` of a
// queue, dynamic array or fixed array property of an object, streamed through
// a handle, packs the selected elements; unpacking into a range resizes a
// dynamic array or queue and writes only the range of a fixed array.
class C;
  byte unsigned q[$];
  byte unsigned d[];
  byte unsigned f[4];
  byte unsigned fd[3:0];
  int len = 2;
endclass
module top;
  C o, r;
  logic [31:0] w;
  logic [15:0] h;
  logic [7:0] b;
  initial begin
    o = new;
    r = new;
    o.q = '{8'h11, 8'h22, 8'h33};
    o.d = '{8'h44, 8'h55, 8'h66};
    o.f = '{8'h77, 8'h88, 8'h99, 8'haa};
    o.fd = '{8'h01, 8'h02, 8'h03, 8'h04};
    h = {>>{o.q[1:2]}};
    $display("T|q slice %h", h);
    h = {>>{o.q with [0+:o.len]}};
    $display("T|q with %h", h);
    b = {>>{o.d[2]}};
    $display("T|d single %h", b);
    h = {>>{o.d with [1:2]}};
    $display("T|d with %h", h);
    h = {>>{o.f[1:2]}};
    $display("T|f slice %h", h);
    h = {>>{o.fd[2:1]}};
    $display("T|fd slice %h", h);
    w = {<<8{o.d with [0+:3]}};
    $display("T|d rev %h", w);
    {>>{r.q with [0+:2]}} = 16'hbeef;
    $display("T|unpack q %0d %h %h", r.q.size(), r.q[0], r.q[1]);
    {>>{r.d with [0+:3]}} = 24'h010203;
    $display("T|unpack d %0d %h", r.d.size(), r.d[2]);
    {>>{r.f with [1:2]}} = 16'h0a0b;
    $display("T|unpack f %h %h %h", r.f[0], r.f[1], r.f[2]);
  end
endmodule
