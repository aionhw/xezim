// The members of the copied struct have different element types (IEEE 1800-2023
// 7.2.2, 7.6): 4-state vectors with x and z, signed 2-state bytes, reals, strings
// and enums. Prints PASS or FAIL per check.
typedef enum { RED, GREEN, BLUE } color_t;
typedef struct {
  logic [7:0] lv[2];
  byte        sb[2];
  real        r[2];
  string      s[2];
  color_t     c[2];
} mix_t;

class box;
  mix_t arr[2];
  mix_t q[$];
  function new();
    mix_t t;
    q.push_back(t);
    q[0].lv[0] = 8'hxF;  q[0].lv[1] = 8'h5z;
    q[0].sb[0] = -3;     q[0].sb[1] = 100;
    q[0].r[0]  = 1.5;    q[0].r[1]  = -2.25;
    q[0].s[0]  = "abc";  q[0].s[1]  = "de";
    q[0].c[0]  = BLUE;   q[0].c[1]  = GREEN;
    arr[1].lv[0] = 8'h11; arr[1].lv[1] = 8'h22;
    arr[1].sb[0] = 1;     arr[1].sb[1] = 2;
    arr[1].r[0]  = 7.0;   arr[1].r[1]  = 8.0;
    arr[1].s[0]  = "old"; arr[1].s[1]  = "older";
    arr[1].c[0]  = RED;   arr[1].c[1]  = RED;
  endfunction
  function void copy();
    arr[1] = q[0];
  endfunction
endclass

module top;
  int bad;
  box b;
  task automatic ok(string what, bit cond);
    if (cond) $display("PASS %s", what);
    else begin $display("FAIL %s", what); bad++; end
  endtask
  initial begin
    b = new();
    b.copy();
    ok("4-state vector element 0", b.arr[1].lv[0] === 8'hxF);
    ok("4-state vector element 1", b.arr[1].lv[1] === 8'h5z);
    ok("signed byte element 0", b.arr[1].sb[0] == -3);
    ok("signed byte element 1", b.arr[1].sb[1] == 100);
    ok("real element 0", b.arr[1].r[0] == 1.5);
    ok("real element 1", b.arr[1].r[1] == -2.25);
    ok("string element 0", b.arr[1].s[0] == "abc");
    ok("string element 1", b.arr[1].s[1] == "de");
    ok("enum element 0", b.arr[1].c[0] == BLUE);
    ok("enum element 1", b.arr[1].c[1] == GREEN);
    if (bad == 0) $display("PASS all checks"); else $display("FAIL %0d checks", bad);
    $finish;
  end
endmodule
