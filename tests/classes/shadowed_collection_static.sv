// §8.9, §8.14: static collections on either side of a hidden name, plain and parameterized, through super, this, handles and class scopes.
`define CLS(N, BD, DD) \
class b_``N #(int W = 8); BD; function void bp(); this.s[1] = 5; endfunction function int bg(); return s[1]; endfunction endclass \
class d_``N extends b_``N #(12); DD; \
  function void dp(); s[1] = 7; endfunction function int dg(); return this.s[1]; endfunction \
  function void sp(); super.s[1] = super.s[1] + 4; endfunction function int sg(); return super.s[1]; endfunction endclass
`define RUN(N) begin d_``N o = new; d_``N o2 = new; b_``N #(12) h; h = o; o.bp(); o.dp(); \
  `CK(`"N base`", o.bg(), 5) `CK(`"N derived`", o.dg(), 7) `CK(`"N super read`", o.sg(), 5) o.sp(); \
  `CK(`"N super write`", h.s[1], 9) `CK(`"N derived kept`", o.s[1], 7) o2.bp(); o2.dp(); o2.sp(); `CK(`"N second object`", o2.sg() * 10 + o2.dg(), 97) end
class pb #(int W = 8); static int s[int]; static int f[2]; function void bp(int v); s[0] = v; f[1] = v; endfunction function int bg(); return this.s[0] + this.f[1]; endfunction endclass
class pd #(int N = 1) extends pb #(N + 1); int s[$]; int f[$]; function void dp(); s.push_back(N); f.push_back(N); endfunction
  function int dg(); return s.size() * 100 + s[0] * 10 + super.s[0] + super.f[1]; endfunction endclass
`define CK(N, GOT, WANT) begin int g; g = GOT; if (g !== (WANT)) begin errs++; $display("FAIL %s got %0d want %0d", N, g, WANT); end else $display("PASS %s", N); end
`CLS(sfix_sfix, static int s[3], static int s[3])
`CLS(sfix_fix, static int s[3], int s[3])
`CLS(fix_sfix, int s[3], static int s[3])
`CLS(sfix_assoc, static int s[3], int s[int])
`CLS(sassoc_fix, static int s[int], int s[3])
`CLS(sassoc_sassoc, static int s[int], static int s[int])
`CLS(assoc_sassoc, int s[int], static int s[int])
`CLS(sassoc_sfix, static int s[int], static int s[3])
`CLS(fix_fix, int s[3], int s[3])
module top; int errs = 0; pd #(3) p3; pd #(5) p5; pb #(4) p4;
  initial begin
    `RUN(sfix_sfix) `RUN(sfix_fix) `RUN(fix_sfix) `RUN(sfix_assoc) `RUN(sassoc_fix) `RUN(sassoc_sassoc) `RUN(assoc_sassoc) `RUN(sassoc_sfix) `RUN(fix_fix)
    p3 = new; p5 = new; p4 = p3; p3.bp(3); p5.bp(4); p3.dp(); p5.dp();
    `CK("param derived 3", p3.dg(), 136) `CK("param derived 5", p5.dg(), 158) `CK("param base 3", p3.bg(), 6) `CK("param base 5", p5.bg(), 8)
    `CK("param handle", p4.s[0] * 10 + p4.f[1], 33) `CK("param scope", pb#(4)::s[0] * 10 + pb#(6)::s[0], 34)
    if (errs == 0) $display("ALL PASS"); else $display("%0d FAILED", errs); $finish;
  end
endmodule
