// A value parameter of a class that is declared with a data type has that type, whatever width and
// signing the literal that gives its value has (IEEE 1800-2023 6.20.2, 8.25): `bit F = 0` is one bit,
// `bit [3:0] V = 8'hF5` is 4'h5, `byte B = 200` is -56, `int unsigned U = -1` is 4294967295.
// Self-checking: each line below checks one specialization; the expected text is written in the design
// and is what the reference simulator prints. The last line is "ALL PASS (<n> checks)" or "FAILS=<k> of <n>".
package tp;
  int fails = 0, checks = 0;

  function automatic void check(string tag, string got, string want);
    checks++;
    if (got == want) $display("PASS %s", tag);
    else begin fails++; $display("FAIL %s: got [%s] want [%s]", tag, got, want); end
  endfunction

  // what a parameter P looks like to a user: its value, width, a concatenation, an inversion, a comparison
  `define OBS(P) $sformatf("b=%b bits=%0d cat=%b not=%b neg=%b", P, $bits(P), {P, P}, ~P, P < 0)
  // for 8- and 32-bit types: value, width, sign, and an unsigned or signed subtraction
  `define OBSN(P) $sformatf("d=%0d bits=%0d neg=%b sub=%b", P, $bits(P), P < 0, P - 9 < 0)

  class cbit #(bit P = 0);
    logic [$bits(P)-1:0] pv;                     // a property sized by the parameter
    function string obs();   return `OBS(P); endfunction
    function int    pbits(); return $bits(pv); endfunction
  endclass
  class clog  #(logic P = 0);                    function string obs(); return `OBS(P); endfunction endclass
  class cvec  #(bit [3:0] P = 0);                function string obs(); return `OBS(P); endfunction endclass
  class cwide #(bit [3:0] P = 8'hAB);            function string obs(); return `OBS(P); endfunction endclass
  class csgn  #(bit signed [3:0] P = -1);        function string obs(); return `OBS(P); endfunction endclass
  class ctwo  #(bit [3:0] P = 4'bx01z);          function string obs(); return `OBS(P); endfunction endclass
  class cuns  #(int unsigned P = 5);             function string obs(); return `OBSN(P); endfunction endclass
  class cint  #(integer P = 5);                  function string obs(); return `OBSN(P); endfunction endclass
  class cbyt  #(byte P = 300);
    function string obs(); return {`OBSN(P), $sformatf(" b=%b", P)}; endfunction
  endclass
  // a default that reads an earlier parameter
  class cchain #(bit A = 1, bit B = A);          function string obs(); return `OBS(B); endfunction endclass
  class cinv   #(bit [3:0] A = 5, bit [7:0] B = {~A, ~A});
    function string obs(); return `OBS(B); endfunction
  endclass
  // the `parameter` keyword and a second parameter
  class ckw #(parameter bit P = 0, int Q = 1);   function string obs(); return `OBS(P); endfunction endclass
  // typed parameters meet in one unsigned expression
  class cmix #(int W = 8, bit [3:0] V = 5, bit F = 1, byte B = -2);
    function int total(); return W + V + F + B; endfunction
  endclass
  // a static method reads the parameters from the specialization, not from an object
  class cstat #(bit F = 0, bit [3:0] V = 5, byte B = 3);
    static function string s(); return $sformatf("%b %0d %b %0d %0d", F, $bits(F), V, $bits(B), B); endfunction
  endclass
  // parameters bound by an extends clause
  class cbase #(bit F = 0, bit [3:0] V = 4'h3);
    function string obs(); return {`OBS(F), " ", `OBS(V)}; endfunction
  endclass
  class cder extends cbase #(1, 8'hF5);
  endclass
  // a printed parameter in a type name, as a library names a type, and a table keyed by that name
  class cname #(parameter bit F = 0, int W = 64);
    static function string type_name(); return $sformatf("cname#(%b %0d)", F, W); endfunction
    virtual function string get_type_name(); return type_name(); endfunction
  endclass
endpackage

// module and interface parameters of the same declarations are the controls: right before and after
module mctl #(bit F = 0, bit [3:0] V = 8'hF5, byte B = 200, string EXP = "0 1 0101 -56")();
  string tag;
  initial begin
    #1; $sformat(tag, "%m");
    tp::check(tag, $sformatf("%b %0d %b %0d", F, $bits(F), V, B), EXP);
  end
endmodule
interface ictl #(bit F = 0, int unsigned U = -1, string EXP = "0 1 4294967295 0")();
  string tag;
  initial begin
    #1; $sformat(tag, "%m");
    tp::check(tag, $sformatf("%b %0d %0d %b", F, $bits(F), U, U - 9 < 0), EXP);
  end
endinterface

module top;
  import tp::*;
  cbit #()  b0 = new;   cbit #(1)  b1 = new;   cbit #(3)  b3 = new;   cbit #(.P(2)) b2 = new;
  clog #()  l0 = new;   clog #(1'bx) lx = new; clog #(5)  l5 = new;
  cvec #()  v0 = new;   cvec #(5)  v5 = new;   cvec #(8'hF5) vw = new;
  cwide #() w0 = new;   cwide #(2) w2 = new;
  csgn #()  s0 = new;   csgn #(8)  s8 = new;   csgn #(4'sd7) s7 = new;
  ctwo #()  t0 = new;
  cuns #()  u0 = new;   cuns #(-1) um = new;
  cint #()  i0 = new;   cint #(-3) i3 = new;
  cbyt #()  y0 = new;   cbyt #(200) y2 = new;
  cchain #() h0 = new;  cchain #(0) h1 = new;  cchain #(0, 1) h2 = new;
  cinv #()  n0 = new;   cinv #(2)  n2 = new;
  ckw #()   k0 = new;   ckw #(1)   k1 = new;   ckw #(.Q(7)) kq = new;
  cmix #()  m0 = new;   cmix #(8, 5, 1, 4) m1 = new;
  cbase #() a0 = new;   cder d0 = new;
  cname #() c0 = new;

  mctl #()  mc0();      mctl #(1, 8'h35, -56, "1 1 0101 -56") mc1();
  ictl #()  ic0();      ictl #(1, 5, "1 1 5 0")  ic1();

  initial begin
    check("cbit#()",         b0.obs(), "b=0 bits=1 cat=00 not=1 neg=0");
    check("cbit#(1)",        b1.obs(), "b=1 bits=1 cat=11 not=0 neg=0");
    check("cbit#(3)",        b3.obs(), "b=1 bits=1 cat=11 not=0 neg=0");
    check("cbit#(.P(2))",    b2.obs(), "b=0 bits=1 cat=00 not=1 neg=0");
    check("cbit property width", $sformatf("%0d", b0.pbits()), "1");
    check("clog#()",         l0.obs(), "b=0 bits=1 cat=00 not=1 neg=0");
    check("clog#(1'bx)",     lx.obs(), "b=x bits=1 cat=xx not=x neg=x");
    check("clog#(5)",        l5.obs(), "b=1 bits=1 cat=11 not=0 neg=0");
    check("cvec#()",         v0.obs(), "b=0000 bits=4 cat=00000000 not=1111 neg=0");
    check("cvec#(5)",        v5.obs(), "b=0101 bits=4 cat=01010101 not=1010 neg=0");
    check("cvec#(8'hF5)",    vw.obs(), "b=0101 bits=4 cat=01010101 not=1010 neg=0");
    check("cwide#() default 8'hAB", w0.obs(), "b=1011 bits=4 cat=10111011 not=0100 neg=0");
    check("cwide#(2)",       w2.obs(), "b=0010 bits=4 cat=00100010 not=1101 neg=0");
    check("csgn#() default -1",  s0.obs(), "b=1111 bits=4 cat=11111111 not=0000 neg=1");
    check("csgn#(8) is -8",      s8.obs(), "b=1000 bits=4 cat=10001000 not=0111 neg=1");
    check("csgn#(4'sd7)",        s7.obs(), "b=0111 bits=4 cat=01110111 not=1000 neg=0");
    check("ctwo#() 4'bx01z in a 2-state type", t0.obs(), "b=0010 bits=4 cat=00100010 not=1101 neg=0");
    check("cuns#() unsigned",    u0.obs(), "d=5 bits=32 neg=0 sub=0");
    check("cuns#(-1)",           um.obs(), "d=4294967295 bits=32 neg=0 sub=0");
    check("cint#()",             i0.obs(), "d=5 bits=32 neg=0 sub=1");
    check("cint#(-3)",           i3.obs(), "d=-3 bits=32 neg=1 sub=1");
    check("cbyt#() 300 is 44",   y0.obs(), "d=44 bits=8 neg=0 sub=0 b=00101100");
    check("cbyt#(200) is -56",   y2.obs(), "d=-56 bits=8 neg=1 sub=1 b=11001000");
    check("cchain#() B = A",     h0.obs(), "b=1 bits=1 cat=11 not=0 neg=0");
    check("cchain#(0)",          h1.obs(), "b=0 bits=1 cat=00 not=1 neg=0");
    check("cchain#(0,1)",        h2.obs(), "b=1 bits=1 cat=11 not=0 neg=0");
    check("cinv#() B = {~A,~A}", n0.obs(), "b=10101010 bits=8 cat=1010101010101010 not=01010101 neg=0");
    check("cinv#(2)",            n2.obs(), "b=11011101 bits=8 cat=1101110111011101 not=00100010 neg=0");
    check("ckw#()",          k0.obs(), "b=0 bits=1 cat=00 not=1 neg=0");
    check("ckw#(1)",         k1.obs(), "b=1 bits=1 cat=11 not=0 neg=0");
    check("ckw#(.Q(7))",     kq.obs(), "b=0 bits=1 cat=00 not=1 neg=0");
    check("cmix#() W+V+F+B unsigned", $sformatf("%0d", m0.total()), "268");
    check("cmix#(8,5,1,4)",           $sformatf("%0d", m1.total()), "18");
    check("cbase#() F, V",   a0.obs(), "b=0 bits=1 cat=00 not=1 neg=0 b=0011 bits=4 cat=00110011 not=1100 neg=0");
    check("cder extends cbase#(1, 8'hF5)", d0.obs(),
          "b=1 bits=1 cat=11 not=0 neg=0 b=0101 bits=4 cat=01010101 not=1010 neg=0");

    // through the class scope and a static method, outside any object
    check("$bits(cbit#()::P)",  $sformatf("%0d", $bits(cbit#()::P)), "1");
    check("%b cbit#(1)::P",     $sformatf("%b", cbit#(1)::P), "1");
    check("$bits(cvec#(5)::P)", $sformatf("%0d", $bits(cvec#(5)::P)), "4");
    check("%b cvec#(8'hF5)::P", $sformatf("%b", cvec#(8'hF5)::P), "0101");
    check("$bits(cbyt#()::P)",  $sformatf("%0d", $bits(cbyt#()::P)), "8");
    check("$bits({cbit#(1)::P, cbit#(1)::P})", $sformatf("%0d", $bits({cbit#(1)::P, cbit#(1)::P})), "2");
    check("cstat#()::s()",      cstat#()::s(), "0 1 0101 8 3");
    check("cstat#(1, 8'hF5, 200)::s()", cstat#(1, 8'hF5, 200)::s(), "1 1 0101 8 -56");

    // a type name built from a printed parameter, and a table keyed by it
    begin
      string registry[string];
      registry["cname#(0 64)"] = "found";
      check("type_name default", cname#()::type_name(), "cname#(0 64)");
      check("type_name (1)",     cname#(1)::type_name(), "cname#(1 64)");
      check("type_name (3, 32)", cname#(3, 32)::type_name(), "cname#(1 32)");
      check("get_type_name",     c0.get_type_name(), "cname#(0 64)");
      check("registry lookup by type_name", registry.exists(cname#()::type_name()) ? registry[cname#()::type_name()] : "missing", "found");
      check("type_name equals the literal", (cname#()::type_name() == "cname#(0 64)") ? "equal" : "different", "equal");
    end

    #2;
    if (fails == 0) $display("ALL PASS (%0d checks)", checks);
    else $display("FAILS=%0d of %0d", fails, checks);
    $finish;
  end
endmodule
