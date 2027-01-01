use super::output;

#[test]
fn suspending_task_3197() {
    let got = output(
        r##"
module top;
  class driver #(int W = 32);
    typedef logic [W-1:0] data_t;
    logic [31:0] seen;
    task send(input logic [W-1:0] a); seen = a; endtask
    task send_delay(input logic [W-1:0] a); seen = a; #1; endtask
    task send_typedef(input data_t a); seen = a; #1; endtask
    task send_wait(input logic [W-1:0] a); seen = a; wait (1); endtask
    task get(output logic [W-1:0] a); #1 a = 32'h80001235; endtask
    task change(inout logic [W-1:0] a); #1 a = a + 1; endtask
  endclass
  driver #(32) d = new;
  logic [31:0] r;
  initial begin
    d.send(32'h80001235);         $display("input, no delay:       %h", d.seen);
    d.send_delay(32'h80001235);   $display("input, delay:          %h", d.seen);
    d.send_typedef(32'h80001235); $display("typedef input, delay:  %h", d.seen);
    d.send_wait(32'h80001235);    $display("input, wait:           %h", d.seen);
    d.get(r);                     $display("output, delay:         %h", r);
    r = 32'h80001235; d.change(r); $display("inout, delay:          %h", r);
  end
endmodule
"##,
    );
    assert_eq!(
        got,
        [
            "input, no delay: 80001235",
            "input, delay: 80001235",
            "typedef input, delay: 80001235",
            "input, wait: 80001235",
            "output, delay: 80001235",
            "inout, delay: 80001236"
        ]
    );
}

#[test]
fn child_constants_3198() {
    let got = output(
        r##"
module child;
  localparam W = 32, TW = 48;
  class c;
    task out(output logic [W-1:0] a); a = 32'hdeadb107; endtask
    function logic [W-1:0] result(); return 32'hdeadb107; endfunction
    task out_tw(output logic [TW-1:0] a); a = 48'h1234deadb107; endtask
    function logic [47:0] in_tw(logic [TW-1:0] a); return a; endfunction
  endclass
  c o = new; logic [31:0] w; logic [47:0] x;
  initial begin
    o.out(w);    $display("output formal %h", w);
    $display("result %h", o.result());
    o.out_tw(x); $display("output formal, name also in top %h", x);
    $display("input formal, name also in top %h", o.in_tw(48'h1234deadb107));
  end
endmodule
module top;
  localparam TW = 16;
  child u ();
endmodule
"##,
    );
    assert_eq!(
        got,
        [
            "output formal deadb107",
            "result deadb107",
            "output formal, name also in top 1234deadb107",
            "input formal, name also in top 1234deadb107"
        ]
    );
}

#[test]
fn extern_method_3200() {
    let got = output(
        r##"
module top;
  class c;
    localparam W = 32;
    extern function int f(input logic [W-1:0] a);
  endclass
  function int c::f(input logic [W-1:0] a); return $bits(a); endfunction
  c o = new;
  initial $display("bits %0d", o.f(0));
endmodule
"##,
    );
    assert_eq!(got, ["bits 32"]);
}

#[test]
fn packed_ref_element_3242() {
    let got = output(
        r##"
module top;
  logic [3:0][7:0] v;
  logic [3:0][7:0] arr [2];
  function automatic void store(ref logic [3:0][7:0] bytes);
    bytes[1] = 8'hee;
  endfunction
  function automatic logic [7:0] load(ref logic [3:0][7:0] bytes);
    return bytes[2];
  endfunction
  initial begin
    v = 32'h44332211;
    arr[1] = 32'h44332211;
    $display("load:  variable %h, array element %h", load(v), load(arr[1]));
    store(v);
    store(arr[1]);
    $display("store: variable %h, array element %h", v, arr[1]);
  end
endmodule
"##,
    );
    assert_eq!(
        got,
        [
            "load: variable 33, array element 33",
            "store: variable 4433ee11, array element 4433ee11"
        ]
    );
}

#[test]
fn nested_packed_field_3261() {
    let got = output(
        r##"
module top;
  typedef struct packed { logic [7:0] hi; logic [7:0] lo; } pair_t;
  typedef struct { pair_t pair; int n; } rec_t;
  rec_t a, b;
  function automatic logic [7:0] get(input rec_t r);
    return r.pair.hi;
  endfunction
  function automatic void put(ref rec_t r);
    r.pair.hi = 8'hab;
  endfunction
  initial begin
    a.pair = 16'habcd;
    b.pair = 16'h0000;
    put(b);
    $display("get %h put %h", get(a), b.pair);
    $finish;
  end
endmodule
"##,
    );
    assert_eq!(got, ["get ab put ab00"]);
}
