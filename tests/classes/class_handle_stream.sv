// IEEE 1800-2023 §11.4.14.1, §11.4.14.3: a class handle in a stream is
// streamed as the data members of its object, base class members first and in
// declaration order (static properties are not members of the object); a
// handle member streams its own object, and a null handle streams nothing.
// Unpacking into a class handle writes the members the same way.
class base; byte b0; endclass
class pt extends base;
  int a; byte b; static int s;
  string str; int q[$];
endclass
class nest; pt p; bit [3:0] k; endclass
class item; endclass
class holder #(type T = int); T h; bit [7:0] tag; endclass
class sm; byte x; int y; endclass
module top;
  pt p; nest n; item it; holder #(pt) hp; sm u;
  bit [127:0] v; bit [255:0] w; bit [39:0] r;
  int errors;
  task automatic check(string what, logic [255:0] got, logic [255:0] exp);
    if (got === exp) $display("T|PASS|%s", what);
    else begin
      $display("T|FAIL|%s got %h expected %h", what, got, exp);
      errors++;
    end
  endtask
  initial begin
    p = new; p.b0 = 8'h66; p.a = 32'h11223344; p.b = 8'h55; p.str = "AB"; p.q = '{7, 8};
    v = {>>{p}}; check("object", v, 128'h66112233445541420000000700000008);
    v = {<<8{p}}; check("object, bytes reversed", v, 128'h08000000070000004241554433221166);
    v = {<<{p}}; check("object, bits reversed", v, 128'h10000000e00000004282aa22cc448866);
    n = new; n.k = 4'h9;
    v = {>>{n}}; check("null handle member", v, 128'h90000000000000000000000000000000);
    n.p = p;
    w = {>>{n}}; check("handle member", w, 256'h6611223344554142000000070000000890000000000000000000000000000000);
    v = {>>{8'hAA, it, 8'hBB}}; check("object without members", v, 128'haabb0000000000000000000000000000);
    it = null;
    v = {>>{8'hCC, it, 8'hDD}}; check("null handle", v, 128'hccdd0000000000000000000000000000);
    hp = new; hp.h = p; hp.tag = 8'h5A;
    w = {>>{hp}}; check("type-parameter member", w, 256'h661122334455414200000007000000085a000000000000000000000000000000);
    u = new;
    {>>{u}} = 40'h66_11223344;
    check("unpack", {u.x, u.y}, 40'h6611223344);
    {<<8{u}} = 40'h66_11223344;
    check("unpack, bytes reversed", {u.x, u.y}, 40'h4433221166);
    u.x = 8'h12; u.y = 32'h3456789a;
    r = {>>{u}}; check("pack after unpack", r, 40'h123456789a);
    $display("T|SUMMARY|%0d", errors);
  end
endmodule
