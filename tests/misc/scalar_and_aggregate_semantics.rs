//! IEEE 1800-2023 §§6.11, 7.4, 7.9, 11.8, 13.4, 15.4, 18.5 and 25.9.
fn output(sv: &str) -> Vec<String> {
    xezim::simulate(sv, 100)
        .unwrap()
        .output
        .iter()
        .map(|o| o.message.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn core_unit_enum_shadow_811() {
    let mut got = output(
        r##"
typedef enum logic [1:0] {RED, GREEN} color_t;
module child (input logic [7:0] d);
  logic [7:0] RED = 8'h33;
  initial #1 $display("child: RED %h, d %h", RED, d);
endmodule
module top;
  logic [7:0] GREEN = 8'h5a;
  color_t c = RED;
  child u (.d(GREEN));
  initial #2 $display("top: GREEN %h, c %0d", GREEN, c);
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["child: RED 33, d 5a", "top: GREEN 5a, c 0"]);
}

#[test]
fn core_qualified_constant_select_812() {
    let mut got = output(
        r##"
package p;
  typedef struct packed { logic v; logic [7:0] a; } r_t;
  typedef r_t [2:0] map_t;
  localparam map_t W = '{'{v: 1'b1, a: 8'd9}, '{v: 1'b0, a: 8'd0}, '{v: 1'b1, a: 8'd5}};
endpackage

module top;
  localparam int N = p::W[0].a;
  logic [N-1:0] q;
  if (p::W[2].a == 9) begin : g
    initial $display("generate block");
  end
  initial $display("W %b, N %0d, q %0d bits", p::W, N, $bits(q));
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "W 100001001000000000100000101, N 5, q 5 bits",
            "generate block"
        ]
    );
}

#[test]
fn core_nested_record_pattern_813() {
    let mut got = output(
        r##"
module top;
  typedef struct packed { logic v; logic [7:0] a; } r_t;
  typedef struct packed { r_t [2:0] m; logic z; } big_t;
  localparam big_t W = '{m: '{'{1'b1, 8'd9}, '{1'b0, 8'd0}, '{1'b1, 8'd5}}, z: 1'b1};
  initial $display("%b_%b_%b_%b", W.m[2], W.m[1], W.m[0], W.z);
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["100001001_000000000_100000101_1"]);
}

#[test]
fn core_record_call_pattern_814() {
    let mut got = output(
        r##"
module top;
  typedef struct packed { logic v; logic [7:0] a; } r_t;
  typedef r_t [2:0] map_t;
  function automatic r_t entry(int n); return '{v: 1'b1, a: n}; endfunction
  localparam r_t ONE = entry(5);
  localparam map_t W = '{entry(9), entry(0), entry(5)};
  initial $display("ONE %b, W %b", ONE, W);
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["ONE 100000101, W 100001001100000000100000101"]);
}

#[test]
fn core_package_element_bits_815() {
    let mut got = output(
        r##"
package p;
  typedef struct packed { logic v; logic [7:0] a; } r_t;
  localparam r_t W [3] = '{9'h109, 9'h000, 9'h105};
endpackage

module top;
  localparam int N = $bits(p::W[2]);
  initial $display("N %0d", N);
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["N 9"]);
}

#[test]
fn core_constant_record_writes_817() {
    let mut got = output(
        r##"
package p;
  typedef struct packed { logic v; logic [7:0] a; } r_t;
  typedef r_t [2:0] map_t;
  function automatic map_t make();
    map_t m;
    m = '0;
    m[0].v=1; m[0].a=5;
    m[2].v=1; m[2].a=9;
    return m;
  endfunction
  localparam map_t M = make();
endpackage

module top;
  initial begin
    $display("constant %b", p::M);
    $display("run time %b", p::make());
  end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "constant 100001001000000000100000101",
            "run time 100001001000000000100000101"
        ]
    );
}

#[test]
fn core_constant_named_elements_820() {
    let mut got = output(
        r##"
package p;
  typedef logic [1:0] id_t;
  typedef id_t [7:0] map_t;
  typedef enum logic [1:0] {OFF, PAR, MERGED} unit_t;
  typedef unit_t [3:0] units_t;

  function automatic int first_merged(units_t t);
    for (int i = 0; i < 4; i++) if (t[i] == MERGED) return i;
    return -1;
  endfunction

  function automatic map_t with_init();
    map_t r = '0;
    r[1] = 3;
    return r;
  endfunction

  function automatic map_t without_init();
    map_t r;
    r = '0;
    r[1] = 3;
    return r;
  endfunction
endpackage

module top;
  localparam int F = p::first_merged(8'b00_10_00_01);
  localparam p::map_t A = p::with_init();
  localparam p::map_t B = p::without_init();
  if (F == 2) begin : g
    initial $display("generate block");
  end
  initial begin
    $display("constant %0d %h %h", F, A, B);
    $display("run time %0d %h %h", p::first_merged(8'b00_10_00_01), p::with_init(), p::without_init());
  end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "constant 2 000c 000c",
            "generate block",
            "run time 2 000c 000c"
        ]
    );
}

#[test]
fn core_multidimensional_parameter_821() {
    let mut got = output(
        r##"
module child #(parameter int MAP [2][2] = '{'{0, 0}, '{0, 0}});
  function automatic int element(int i, int k);
    return MAP[i][k];
  endfunction
  localparam int E = element(1, 0);
  logic [E-1:0] v;
  if (E == 5) begin : g
    initial $display("generate block");
  end
  initial #1 $display("E %0d, v %0d bits, called at run time: %0d", E, $bits(v), element(1, 0));
endmodule

module top;
  localparam int MAP [2][2] = '{'{1, 3}, '{5, 2}};
  function automatic int element(int i, int k);
    return MAP[i][k];
  endfunction
  localparam int E = element(1, 0);
  logic [E-1:0] v;
  initial $display("E %0d, v %0d bits, called at run time: %0d", E, $bits(v), element(1, 0));

  child #(.MAP(MAP)) c();
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "E 5, v 5 bits, called at run time: 5",
            "E 5, v 5 bits, called at run time: 5",
            "generate block"
        ]
    );
}

#[test]
fn core_child_enum_scope_824() {
    let mut got = output(
        r##"
module child; typedef enum logic {a, z} e_t; e_t e = z; endmodule
module top;
  logic [7:0] a = 8'h00;
  child u();
  initial begin #1 a = 8'h5a; #1 $display("%0d bits, %h", $bits(a), a); end
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["8 bits, 5a"]);
}

#[test]
fn core_string_order_836() {
    let mut got = output(
        r##"
module top;
  parameter string A = "b", B = "aa";
  localparam bit GT = A > B;
  localparam bit LT = A < B;
  string a = A, b = B;
  if (A > B) initial #1 $display("generate: greater");
  else       initial #1 $display("generate: not greater");
  initial $display("constant: %0d %0d  variables: %0d %0d", GT, LT, a > b, a < b);
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["constant: 1 0 variables: 1 0", "generate: greater"]);
}

#[test]
fn two_state_stores_3201() {
    let mut got = output(
        r##"
package p;
  typedef struct packed { bit [7:0] a; bit [7:0] b; } two_t;
  bit [15:0] v; int i; two_t s;
endpackage
module top;
  typedef struct { p::two_t s; } box_t;
  class C; static bit [7:0] sb; p::two_t s; bit [7:0] b; endclass
  C h = new; box_t m; bit [7:0] mv;
  logic [7:0] x = 8'bxxxx0001;
  initial begin
    automatic box_t u;
    p::v = {8'h12, x}; $display("package vector                    %h", p::v);
    p::i = x;          $display("package int                       %h", p::i);
    p::s.a = x;        $display("package struct member             %h", p::s.a);
    C::sb = x;         $display("static property C::sb             %h", C::sb);
    u.s.a = x;         $display("local unpacked struct, member     %h", u.s.a);
    h.s.a = x;         $display("struct property, member           %h", h.s.a);
    m.s.a = x;         $display("module's unpacked struct, member  %h", m.s.a);
    h.b = x;           $display("vector property                   %h", h.b);
    mv = x;            $display("module variable                   %h", mv);
  end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "local unpacked struct, member 01",
            "module variable 01",
            "module's unpacked struct, member 01",
            "package int 00000001",
            "package struct member 01",
            "package vector 1201",
            "static property C::sb 01",
            "struct property, member 01",
            "vector property 01"
        ]
    );
}

#[test]
fn local_record_shadow_3202() {
    let mut got = output(
        r##"
module top;
  typedef struct packed { logic [7:0] a; bit [7:0] b; } mixed_t;
  typedef struct packed { bit [7:0] a; bit [7:0] b; } two_t;
  two_t s;
  class C;
    function automatic logic [15:0] same_name(logic [7:0] x);
      mixed_t s = 16'hffff; s.a = x; return s;
    endfunction
    function automatic logic [15:0] own_name(logic [7:0] x);
      mixed_t t = 16'hffff; t.a = x; return t;
    endfunction
  endclass
  C c; logic [7:0] x;
  initial begin
    c = new; x = 8'bxxxx0001;
    $display("same name %b", c.same_name(x));
    $display("own name  %b", c.own_name(x));
  end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        ["own name xxxx000111111111", "same name xxxx000111111111"]
    );
}

#[test]
fn narrow_mask_3211() {
    let mut got = output(
        r##"
module top;
  function automatic logic [15:0] f(input logic [15:0] x); return x ^ 16'h0f08; endfunction
  function automatic logic [15:0] h(input logic one, input logic [15:0] x); return one | f(x); endfunction
  logic [15:0] zero = 0, a, b, c, d;
  logic one = 1;
  logic [7:0] v = 8'h07;
  initial begin
    a = one | f(zero);     // 0f09
    b = v[2:0] | f(zero);  // 0f0f
    c = h(one, zero);      // 0f09
    d = f(zero) | one;     // 0f09
    $display("%h %h %h %h", a, b, c, d);
    $finish;
  end
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["0f09 0f0f 0f09 0f09"]);
}

#[test]
fn constrained_cycle_3220() {
    let mut got = output(
        r##"
class item;
    randc bit [2:0] v;
    constraint c {v != 3;}
endclass

module top;
    initial begin
        automatic item o = new;
        repeat (5) begin
            automatic bit [7:0] seen = 0;
            repeat (7) begin
                void'(o.randomize());
                seen[o.v] = 1;
            end
            $display("%0d different values", $countones(seen));
        end
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "7 different values",
            "7 different values",
            "7 different values",
            "7 different values",
            "7 different values"
        ]
    );
}

#[test]
fn forked_mailbox_output_3222() {
    let mut got = output(
        r##"
class c;
    mailbox #(int) m = new;
    task run();
        int v = -1;
        fork
            m.get(v);
            #10 m.put(9);
        join
        $display("v = %0d", v);
    endtask
endclass

module top;
    initial begin
        automatic c o = new;
        o.run();
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["v = 9"]);
}

#[test]
fn queued_record_interface_3224() {
    let mut got = output(
        r##"
interface ifc;
    logic [3:0] a = 5;
endinterface

class cfg;
    virtual ifc vif;
endclass

module top;
    typedef struct {cfg c;} rec_t;
    ifc u ();
    initial begin
        automatic rec_t r, tmp, q[$];
        r.c = new;
        r.c.vif = u;
        q.push_back(r);
        tmp = q[0];
        if (r.c.vif.a !== 5 || tmp.c.vif.a !== 5) $display("bad record");
        $display("read %0d", q[0].c.vif.a);
        q[0].c.vif.a = 9;
        $display("write %0d", u.a);
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["read 5", "write 9"]);
}

#[test]
fn static_interface_collection_3225() {
    let mut got = output(
        r##"
interface ifc;
    int id = 4;
endinterface

class db #(type T = int);
    static T m[string];
    static function T get(string n); return m[n]; endfunction
endclass

module top;
    ifc u ();
    initial begin
        virtual ifc v;
        db#(virtual ifc)::m["a"] = u;
        v = db#(virtual ifc)::get("a");
        if (v == null) $display("%0d entry, null", db#(virtual ifc)::m.num());
        else $display("%0d entry, id %0d", db#(virtual ifc)::m.num(), v.id);
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(got, ["1 entry, id 4"]);
}

#[test]
fn wide_keys_3229() {
    let mut got = output(
        r##"
class c;
    int a[bit [64:0]];
    function void run();
        bit [64:0] k;
        int s = 0, n = 0;
        foreach (a[i]) begin
            $display("key %h", i);
            s += a[i];
        end
        $display("foreach %0d", s);
        s = 0;
        if (a.first(k)) do begin s += a[k]; n++; end while (n < 5 && a.next(k));
        $display("next %0d in %0d steps", s, n);
    endfunction
endclass

module top;
    initial begin
        automatic c o = new;
        o.a[65'h0_0000_0000_0000_0005] = 3;
        o.a[65'h1_0000_0000_0000_0005] = 7;
        o.run();
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "foreach 10",
            "key 00000000000000005",
            "key 10000000000000005",
            "next 10 in 2 steps"
        ]
    );
}

#[test]
fn unsigned_keys_3229() {
    let mut got = output(
        r##"
class c;
    int a[bit [63:0]];
    function void run();
        bit [63:0] k;
        int s = 0, n = 0;
        foreach (a[i]) begin
            $display("key %h", i);
            s += a[i];
        end
        $display("foreach %0d", s);
        s = 0;
        if (a.first(k)) do begin s += a[k]; n++; end while (n < 5 && a.next(k));
        $display("next %0d in %0d steps", s, n);
    endfunction
endclass

module top;
    initial begin
        automatic c o = new;
        o.a[64'h5] = 3;
        o.a[64'h8000000000000005] = 7;
        o.run();
    end
endmodule
"##,
    );
    got.sort();
    assert_eq!(
        got,
        [
            "foreach 10",
            "key 0000000000000005",
            "key 8000000000000005",
            "next 10 in 2 steps"
        ]
    );
}

#[test]
fn sparse_integral_relations_3219() {
    let got = output(
        r#"
class pattern;
    rand bit [31:0] a, b;
    constraint c { b == ((a << 8) | (a >> 24)); b == 32'h34567812; }
endclass
class ratio;
    rand bit [31:0] a, b;
    constraint c { b inside {[3:9]}; a/b == 7; a%b == 2; }
endclass
module top;
    initial begin
        automatic pattern x = new;
        automatic ratio y = new;
        if (x.randomize() && x.a == 32'h12345678) $display("rotate");
        if (y.randomize() && y.b >= 3 && y.b <= 9 && y.a == 7*y.b+2) $display("ratio");
    end
endmodule
"#,
    );
    assert_eq!(got, ["rotate", "ratio"]);
}

#[test]
fn joint_distribution_3221() {
    let got = output(
        r#"
class pair;
    rand bit [3:0] s, l;
    constraint c { 5'(s) + l <= 15; l > 0; }
endclass
module top;
    initial begin
        automatic pair p = new;
        automatic int errors = 0, tail = 0;
        repeat (1200) begin
            if (!p.randomize()) errors++;
            if (p.l == 15) tail++;
        end
        if (!errors && tail > 0 && tail < 40) $display("balanced");
    end
endmodule
"#,
    );
    assert_eq!(got, ["balanced"]);
}
