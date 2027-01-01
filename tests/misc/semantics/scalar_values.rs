use super::output;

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
fn high_impedance_buffer_880() {
    let got = output(
        r##"
module t;
  wire o, p;
  buf g1 (o, 1'bz);
  not g2 (p, 1'bz);
  initial begin
    #5 $display("o=%b p=%b", o, p);
    $finish;
  end
endmodule
"##,
    );
    assert_eq!(got, ["o=x p=x"]);
}

#[test]
fn signed_member_shift_3257() {
    let got = output(
        r#"
module top;
  typedef struct { byte b; shortint h; } s_t;
  s_t s;
  byte pb;
  int j, k;
  bit tick;
  function automatic void f();
    j = s.b >> 2;
    k = pb >> 2;
    $display("member %h variable %h", j, k);
  endfunction
  always @(posedge tick) f();
  initial begin
    s.b = -3;
    pb = -3;
    f();
    #1 tick = 1;
    #1 $finish;
  end
endmodule
"#,
    );
    assert_eq!(
        got,
        [
            "member 3fffffff variable 3fffffff",
            "member 3fffffff variable 3fffffff"
        ]
    );
}
