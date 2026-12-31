`ifndef SVTEST_DEFS_SVH
  `define SVTEST_DEFS_SVH
  `define SVTEST_INIT int failures; failures = 0;
  `define SVTEST_CHECK(expr, msg) \
    if (!(expr)) begin failures++; $display("FAIL @%0t : %s", $time, msg); end
  `define C(id, e, x) \
    if ((e) !== (x)) begin failures++; $display("FAIL %s: got %h (expected %h)", id, (e), x); end
  `define SVTEST_PASSFAIL \
    if (failures == 0) $display("TEST_PASS"); \
    else begin $display("TEST_FAIL count=%0d", failures); $fatal(1); end
`endif
// Xezim bug #2852 + cousins: an *indexed* read of a package-scope packed
// parameter (`p::P[i]`, `p::P[i].f`, `p::P[i][b+:w]`, ...) drops the package
// qualifier and resolves the bare name in the using scope (a local shadow, an
// imported name, another package's item, another module's local, or X).
// Whole-array reads (`p::P`), scalar reads (`p::S`), unshadowed package
// *variable* indexed reads and the elaborated/bytecode contexts are correct,
// so each group pairs broken indexed reads with controls xezim already gets
// right.  (A package *variable* whose base name is shadowed by a module-local
// variable is corrupted design-wide to 01/00 -- groups G, H4, Q4.)
//   A #2852 core (orig.sv semantics)  I class-scope params
//   B element/member/part/bit reads   J $unit-scope params (control)
//   C type/range variants             K explicit item import
//   D evaluation contexts             L package localparams
//   E local-shadowing matrix          M package functions/tasks
//   F package variable (control)      N class methods/members
//   G package variable + shadow       O enum-typed indexed reads
//   H unpacked array (control)        P procedural/generate/iface/port
//   Q package variable writes         R extended cousins (new axes)
package p;
  typedef struct packed { logic [3:0] lo; logic [7:0] f; } t_t;
  typedef struct packed { t_t x; logic [3:0] y; } u_t;
  typedef t_t arr_t [1:0];
  typedef enum logic [1:0] {E0 = 2'd0, E1 = 2'd1, E2 = 2'd2} e_t;
  typedef union packed { logic [11:0] raw; t_t s; } un_t;
  typedef struct packed { logic [3:0] hi; logic [3:0] f; } s_t;
  typedef struct packed { s_t x; s_t y; } n_t;
  typedef struct packed { t_t s; logic [3:0] k; } v_t;
  typedef struct packed { logic [7:0] a; logic [7:0] b; } qf_t;
  typedef struct packed { e_t e; logic [7:0] f; } es_t;
  typedef enum bit signed [31:0] { EA = 0, EB = 1, EC = 2 } e1_t;
  typedef enum bit signed [31:0] { MA = 3, MB = 5 } e3_t;
  typedef enum bit signed [31:0] { NA = 1, NB = 2 } e4_t;
  typedef enum bit signed [31:0] { OA = 4, OB = 6 } e5_t;
  typedef enum bit signed [31:0] { PA6 = 7, PB6 = 9 } e6_t;

  parameter t_t [1:0] P = {12'h0bb, 12'h0cc};
  parameter t_t [1:0] PL = {12'h1b0, 12'h2c1};
  parameter t_t [0:1] PA = {12'h0dd, 12'h0ee};
  parameter t_t [1:0][1:0] P2 = {12'h001, 12'h002, 12'h003, 12'h004};
  parameter u_t [1:0] Q = {16'h0a1b, 16'h0c2d};
  parameter arr_t TP = {12'h0dd, 12'h0ee};
  parameter e_t [1:0] E = {E1, E2};
  parameter un_t [1:0] U = {12'h0f1, 12'h0f2};
  parameter logic [1:0][7:0] W = {8'h11, 8'h22};
  parameter logic [3:0][7:0] W3 = {8'h55, 8'h66, 8'h77, 8'h88};
  parameter logic [1:0][1:0][7:0] W4 = {8'h01, 8'h02, 8'h03, 8'h04};
  parameter logic [7:0] WU [1:0] = '{8'h33, 8'h44};
  parameter int IU [1:0] = '{1, 2};
  parameter logic [7:0] S = 8'h77;
  parameter s_t [1:0] SM = {8'h12, 8'h23};
  parameter logic [3:0] NIB [1:0] = '{4'ha, 4'hb};
  parameter int SEL [1:0] = '{1, 0};
  parameter n_t [1:0] NN = {16'h1234, 16'h5678};
  parameter v_t [1:0] VV = {16'h0abc, 16'h0def};
  parameter qf_t [1:0] PFQ = {16'h1122, 16'h3344};
  parameter e1_t [1:0] EE = {EC, EA};
  parameter t_t [1:0][1:0][1:0] P3D =
    {12'h301, 12'h302, 12'h303, 12'h304, 12'h305, 12'h306, 12'h307, 12'h308};
  parameter logic [1:0][1:0][1:0][7:0] W4D =
    {8'h41, 8'h42, 8'h43, 8'h44, 8'h45, 8'h46, 8'h47, 8'h48};
  parameter bit [1:0][7:0] BW = {8'ha5, 8'h5a};
  parameter bit signed [1:0][7:0] BY = {8'h12, 8'h34};
  parameter logic signed [1:0][7:0] SW = {8'h80, 8'h7f};
  parameter es_t [1:0] ES = {10'h1e2, 10'h0e1};
  parameter t_t [0:0] P1E = '{12'h0ee};

  localparam t_t [1:0] LPK = {12'h1dd, 12'h1ee};
  localparam logic [1:0][7:0] LPW = {8'h12, 8'h13};
  localparam t_t [1:0][1:0] LP2 = {12'h201, 12'h202, 12'h203, 12'h204};
  localparam e_t [1:0] LE = {E2, E1};
  localparam e1_t [1:0] LE1 = {EB, EC};
  localparam e3_t [1:0] LE3 = {MB, MA};
  localparam e4_t [1:0] LE4 = {NB, NA};
  localparam e5_t [1:0] LE5 = {OA, OB};
  localparam e6_t [1:0] LE6 = {PA6, PB6};
  localparam s_t [1:0] LSM = {8'h34, 8'h56};
  localparam logic [7:0] LS = 8'h6b;

  t_t a = 12'h0aa, b = 0, c = 0;
  t_t V [1:0] = {12'h0f1, 12'h0f2};
  logic [1:0][7:0] WV = {8'h11, 8'h22};
  logic [1:0][7:0] WX = {8'h11, 8'h22};
  t_t UU [2] = '{12'h0a1, 12'h0a2};
  t_t VT [1:0] = {12'h0aa, 12'h099};
  int VC = 7;

  function automatic logic [7:0] pf(); return P[1].f; endfunction
  function automatic logic [7:0] pf_qf(); return PFQ[1].a; endfunction
  function automatic logic [7:0] pf_idx(); return P[SEL[1]].f; endfunction
  function automatic logic [7:0] pf_local();
    t_t [1:0] P;
    P = {12'h011, 12'h022};
    return p::P[1].f;
  endfunction
  task automatic pt(output logic [7:0] o); o = P[1].f; endtask
endpackage

// second package: own P shadows the bare name when reading p::P
package p2;
  typedef struct packed { logic [3:0] lo; logic [7:0] f; } t2_t;
  parameter t2_t [1:0] P = {12'h041, 12'h042};
  parameter logic [1:0][7:0] W = {8'h21, 8'h22};
  function automatic logic [7:0] pf(); return P[1].f; endfunction
  // reads p::P while p2's own P shadows the bare name
  function automatic logic [7:0] pf_cross(); return p::P[1].f; endfunction
endpackage

// third package: own P shadows the bare name when reading p::P
package p3;
  parameter logic [1:0][7:0] P = {8'hc1, 8'hc2};
  function automatic logic [7:0] pf3(); return p::P[1].f; endfunction
endpackage

// $unit-scope controls: the defect is package scope, $unit scope is fine.
typedef struct packed { logic [3:0] lo; logic [7:0] f; } ut_t;
parameter ut_t [1:0] UP = {12'h0bb, 12'h0cc};
parameter logic [1:0][7:0] UW = {8'h11, 8'h22};
typedef enum bit signed [31:0] { UA = 1, UB = 2 } uen_t;
parameter uen_t [1:0] UE = {UB, UA};
int prg_fail = 0; // written by the program block, read by top

class C;
  parameter logic [1:0][7:0] CP = {8'h55, 8'h66};
  localparam p::t_t [1:0] CLP = {12'h6b1, 12'h6c2};
  localparam p::t_t [1:0][1:0] CLP2 = {12'h601, 12'h602, 12'h603, 12'h604};
  localparam logic [1:0][7:0] CW = {8'h71, 8'h72};
  localparam int CN [1:0] = '{3, 4};
  localparam p::e_t [1:0] CE = {p::E2, p::E1};
  localparam p::e1_t [1:0] CE1 = {p::EB, p::EC};
  localparam p::e3_t [1:0] CE3 = {p::MB, p::MA};
  localparam p::e4_t [1:0] CE4 = {p::NB, p::NA};
  localparam p::e5_t [1:0] CE5 = {p::OA, p::OB};
  localparam p::e6_t [1:0] CE6 = {p::PA6, p::PB6};
  localparam logic [3:0] CNIB [1:0] = '{4'hc, 4'hd};
  localparam p::s_t [1:0] CSM = {8'h56, 8'h78};
  localparam p::t_t [1:0][1:0] C2D = {12'h701, 12'h702, 12'h703, 12'h704};
  localparam p::t_t [1:0][1:0][1:0] C3D =
    {12'h801, 12'h802, 12'h803, 12'h804, 12'h805, 12'h806, 12'h807, 12'h808};
  localparam logic [1:0][1:0][1:0][7:0] C4D =
    {8'h91, 8'h92, 8'h93, 8'h94, 8'h95, 8'h96, 8'h97, 8'h98};
  localparam logic [1:0][1:0][7:0] CW3 = {8'h91, 8'h92, 8'h93, 8'h94};
  localparam logic [7:0] CWU [1:0] = '{8'h8a, 8'h8b};
  localparam int CIU [1:0] = '{5, 6};
  localparam logic [7:0] CS = 8'h8c;
  localparam p::t_t [1:0] CPK = {12'h0dd, 12'h0ee};
  localparam p::n_t [1:0] CQ = {16'h4321, 16'h8765};
  localparam p::v_t [1:0] CU = {16'h0fed, 16'h0dec};
  localparam p::un_t [1:0] CD = {12'h0d1, 12'h0d2};
  static logic [1:0][7:0] CSV = {8'h81, 8'h82};
  static logic [1:0][7:0] W = {8'h31, 8'h32};
  static logic [1:0][7:0] P = {8'hd1, 8'hd2}; // class-property shadow of p::P
  logic [7:0] qpi = p::P[1].f;
  logic [7:0] qpi2 [1:0] = '{p::P[1].f, p::P[0].f};

  static function logic [7:0] get_cp(); return C::CP[1]; endfunction
  function logic [7:0] m_struct(); return p::P[1].f; endfunction
  static function logic [7:0] m_packed(); return p::W[1]; endfunction
  static function logic [7:0] get_cp0();   return C::CP[0];   endfunction
  static function logic [7:0] get_cpw();   return C::CP;      endfunction
  static function logic [7:0] get_cppart(); return C::CP[1][3:0]; endfunction
  static function logic [7:0] get_clp();   return C::CLP[1].f; endfunction
  static function logic [7:0] get_csv();   return C::CSV[1];  endfunction
  static function logic [7:0] get_pkgfn(); return p::pf_qf(); endfunction
  static function logic [7:0] m_shadow_w();
    logic [1:0][7:0] W;
    W = {8'h61, 8'h62};
    return p::W[1];
  endfunction
  static function logic [7:0] m_case();
    logic [7:0] r;
    r = 8'h00;
    case (p::P[1].f)
      8'hbb: r = 8'hbb;
      default: r = 8'h01;
    endcase
    return r;
  endfunction
  static function logic [7:0] m_tern();
    return (p::P[1].f == 8'hbb) ? p::P[0].f : 8'h00;
  endfunction
  static function logic [7:0] m_fmt();
    string s; s = $sformatf("%h", p::P[1].f);
    return (s == "bb") ? 8'hbb : 8'h00;
  endfunction
  static function logic [7:0] m_bits();
    return ($bits(p::P[1]) == 12) ? 8'hbb : 8'h00;
  endfunction
  static function logic [7:0] m_concat();
    logic [7:0] t; t = {p::P[1].f}; return t;
  endfunction
  static function logic [7:0] m_nested();
    logic [7:0] r; r = 8'h00;
    begin : blk
      logic [7:0] inner;
      inner = p::P[1].f;
      r = inner;
    end
    return r;
  endfunction

  static function logic [7:0] m_loop();
    logic [7:0] r; int k; r = 8'h00;
    for (k = 0; k < 1; k++) r = p::P[1].f;
    while (k < 2) begin r = p::P[1].f; k++; end
    return r;
  endfunction
  static function logic [7:0] m_pidx();  return p::P[p::SEL[1]].f; endfunction
  static function logic [7:0] m_p2();    return p2::P[1].f;   endfunction
  static function logic [7:0] m_lpk();   return p::LPK[1].f;  endfunction
  static function logic [7:0] m_lpw();   return p::LPW[1];    endfunction
  static function logic [7:0] m_wv();    return p::WV[1];     endfunction
  static function logic [7:0] m_enum();  return p::E[1];      endfunction
  static function logic [7:0] m_part();  return p::P[1][3:0]; endfunction
  static function logic [7:0] m_2d();    return p::P2[1][0].f; endfunction
  static function logic [7:0] m_3d();    return p::P3D[1][0][1].f; endfunction
  static function logic [7:0] m_4d();    return p::W4D[1][0][0]; endfunction
  static function logic [7:0] m_w3();    return p::W3[1];     endfunction
  static function logic [7:0] m_w4();    return p::W4[1][0];  endfunction
  static function logic [7:0] m_wu();    return p::WU[1];     endfunction
  static function logic [7:0] m_iu();    return p::IU[1];     endfunction
  static function logic [7:0] m_scalar(); return p::S;        endfunction
  static function logic [7:0] m_qf();    return p::PFQ[1].a;  endfunction
  static function logic [7:0] m_nn();    return p::NN[1].y.f; endfunction
  static function logic [7:0] m_vv();    return p::VV[1].s.f; endfunction
  static function logic [7:0] m_shdw();
    p::t_t [1:0] P;
    P = {12'h011, 12'h022};
    return p::P[1].f;
  endfunction
  // ---- R-group cousins ----------------------------------------------------
  function logic [7:0] m_cshdw(); return p::P[1].f; endfunction // vs property P
  static function logic [7:0] m_defarg(logic [7:0] v = p::P[1].f); return v; endfunction
  static function logic [7:0] m_bw();  return p::BW[1]; endfunction
  static function logic [7:0] m_by();  return p::BY[1]; endfunction
  static function logic [7:0] m_sw();  return p::SW[1]; endfunction
  static function logic [7:0] m_es();  return p::ES[1].f; endfunction
  static function logic [7:0] m_p1e(); return p::P1E[0].f; endfunction
  static function logic [7:0] m_psp(); return p::P[1].f[3+:4]; endfunction
  static function logic [7:0] m_p2p(); return p::P2[1][0][3:0]; endfunction
  static function logic [7:0] m_inside(); return p::P[1].f inside {8'hbb, 8'hcc}; endfunction
  static function logic [7:0] m_arith(); return p::P[1].f + 8'h01; endfunction
  static function logic [7:0] m_shift(); return p::P[1].f >> 4; endfunction
  static function logic [7:0] m_red();   return &p::P[1].f; endfunction
  static function logic [7:0] m_clog2(); return $clog2(p::P[1].f + 1); endfunction
  static function logic [7:0] m_cross(); return p2::pf_cross(); endfunction
  static function logic [7:0] m_p3();    return p3::pf3(); endfunction
  static function logic [7:0] m_dowhile();
    logic [7:0] r; r = 8'h00;
    do r = p::P[1].f; while (r == 8'h00);
    return r;
  endfunction
  static function logic [7:0] m_idxarr();
    logic [7:0] loc [1:0] = '{8'h31, 8'h32};
    return loc[p::SEL[1]];
  endfunction
endclass

class CC;
  rand bit [7:0] v;
  constraint c1 { v == p::P[1].f; }
  logic [7:0] cv = p::P[1].f;
endclass

class PC #(int N = 1);
  logic [7:0] o = p::P[N].f;
endclass


// ---- local-shadowing matrix: each module shadows the bare name `P` in a
// ---- different way; the qualified read `p::P[1].f` must still see the
// ---- package parameter (8'hbb), not the shadow.
module sh1; p::t_t [1:0] P = {12'h011, 12'h022}; logic [7:0] o; initial o = p::P[1].f; endmodule
module sh2; p::t_t P = 12'h033; logic [7:0] o; initial o = p::P[1].f; endmodule
module sh3; p::t_t P [1:0] = '{12'h044, 12'h055}; logic [7:0] o; initial o = p::P[1].f; endmodule
module sh4; logic [1:0][7:0] P = {8'h66, 8'h77}; logic [7:0] o; initial o = p::P[1].f; endmodule
module sh5; parameter p::t_t [1:0] P = {12'h088, 12'h099}; logic [7:0] o; initial o = p::P[1].f; endmodule
module sh6; wire [7:0] P = 8'haa; logic [7:0] o; initial o = p::P[1].f; endmodule
module sh7; int P = 5; logic [7:0] o; initial o = p::P[1].f; endmodule
module sh8; logic [7:0] o; initial o = p::P[1].f; endmodule // no shadow at all
module sh9; logic [7:0] o; initial o = p::P[1].f; logic [1:0][7:0] P = {8'he1, 8'he2}; endmodule

// explicit item import of the very same parameter (no wildcard masking)
module imp_item; import p::P; logic [7:0] o; initial o = p::P[1].f; endmodule
// import of *another* package's P: bare `P` resolves to p2::P after the strip
module imp2; import p2::P; logic [7:0] o; initial o = p::P[1].f; endmodule

// package *variable* (not parameter) packed array -- control group
module vsh; logic [1:0][7:0] WX = {8'h33, 8'h44}; logic [7:0] o; initial o = p::WX[1]; endmodule
module vsh_w; logic [1:0][7:0] WX = {8'h33, 8'h44}; logic [7:0] o; initial begin #1 p::WX[1] = 8'h99; o = p::WX[1]; end endmodule
module vsh_fn;
  logic [1:0][7:0] WX = {8'h33, 8'h44};
  logic [7:0] o_rd, o_wr;
  function automatic logic [7:0] f(); return p::WX[1]; endfunction
  task automatic tk(output logic [7:0] o); o = p::WX[1]; endtask
  initial begin o_rd = f(); tk(o_wr); end
endmodule
module vsh_tk;
  logic [1:0][7:0] WX = {8'h33, 8'h44};
  logic [7:0] o;
  task automatic tk(); o = p::WX[1]; endtask
  initial tk();
endmodule
module vsh_wr;
  logic [1:0][7:0] WX = {8'h33, 8'h44};
  logic [7:0] o_wr, o_rd, o_c;
  initial begin
    #1 p::WX[1] = 8'h5a;
    o_wr = p::WX[1];
    o_rd = WX[1];
    o_c  = (p::WX[1] == WX[1]) ? 8'h09 : 8'h00;
  end
endmodule


// ---- procedural-context modules: the same indexed read inside every kind of
// ---- statement/construct the interpreter evaluates.
module ctx_fn;
  logic [7:0] o_fork, o_blk, o_rep, o_while, o_for, o_comb;
  function automatic logic [7:0] fn_blk();
    logic [7:0] r; r = 8'h00;
    begin : fb r = p::P[1].f; end
    return r;
  endfunction
  function automatic logic [7:0] fn_case();
    logic [7:0] r; r = 8'h00;
    case (p::P[1].f)
      8'hbb: r = 8'hcc;
      default: r = 8'h00;
    endcase
    return r;
  endfunction
  task automatic tk_out(output logic [7:0] v);
    begin : tb
      v = p::P[1].f;
    end
  endtask
  initial begin
    fork  o_fork = p::P[1].f; join
    begin : nb o_blk = p::P[0].f; end
    repeat (2) @(posedge $root.top.clk) o_rep = p::P[1].f;
    o_while = 8'h00;
    while (o_while == 8'h00) o_while = p::P[1].f;
    for (int i = 0; i < 1; i++) o_for = p::P[1].f;
    o_comb = (p::P[1].f == 8'hbb) ? p::P[1].f : 8'h00;
  end
endmodule

module ctx_part;
  logic [3:0] o_up, o_dn, o_var, o_w;
  logic [7:0] o_nib, o_2d, o_str, o_cat;
  initial begin
    o_up  = p::P[1].f[7:4];
    o_dn  = p::P[1].f[3:0];
    o_var = p::P[1].f[3+:4];
    o_w   = p::P[1].f[0+:4];
    o_nib = p::NIB[1];
    o_2d  = p::P2[1][0].f;
    o_str = p::SM[1].f;
    o_cat = {p::P[0].f, p::P[1].f} >> 8;
  end
endmodule

module ctx_sys;
  logic [7:0] o_fmt, o_bits, o_size, o_high, o_low, o_left, o_right, o_oh, o_sgn;
  initial begin
    o_fmt  = ($sformatf("%h", p::P[1].f) == "bb") ? 8'hbb : 8'h00;
    o_bits = ($bits(p::P[1]) == 12) ? 8'hbb : 8'h00;
    o_size = ($size(p::P) == 2) ? 8'hbb : 8'h00;
    o_high = ($high(p::P) == 1) ? 8'hbb : 8'h00;
    o_low  = ($low(p::P) == 0) ? 8'hbb : 8'h00;
    o_left = ($left(p::P) == 1) ? 8'hbb : 8'h00;
    o_right= ($right(p::P) == 0) ? 8'hbb : 8'h00;
    o_oh   = ($sformatf("%0d", p::P[1].f) == "187") ? 8'hbb : 8'h00;
    o_sgn  = ($signed(p::P[1].f) == -69) ? 8'hbb : 8'h00;
  end
endmodule

module ctx_assert;
  logic [7:0] o_pre, o_def;
  initial begin
    assert (p::P[1].f == 8'hbb) else o_pre = 8'h01;
    o_pre = 8'hbb;
    if (p::P[1].f == 8'hbb) o_def = 8'hbb; else o_def = 8'h00;
  end
endmodule


module ctx_pkgfn;
  logic [1:0][7:0] W = {8'h51, 8'h52};
  logic [7:0] o, o_fn, o_qf, o_idx, o_local, o_tk;
  initial begin
    o       = p::P[1].f;
    o_fn    = p::pf();
    o_qf    = p::pf_qf();
    o_idx   = p::pf_idx();
    o_local = p::pf_local();
    p::pt(o_tk);
  end
endmodule

module ctx_p2;
  logic [7:0] o_p, o_p2, o_w, o_w2, o_fn, o_fn2;
  initial begin
    o_p   = p::P[1].f;
    o_p2  = p2::P[1].f;
    o_w   = p::W[1];
    o_w2  = p2::W[1];
    o_fn  = p::pf();
    o_fn2 = p2::pf();
  end
endmodule

module ctx_assignpat;
  logic [7:0] o_cast, o_stream, o_rep;
  logic [1:0][7:0] o_pat, o_agg;
  initial begin
    o_pat    = '{default: p::P[1].f};
    o_cast   = 8'(p::P[1].f);
    {>>{o_stream}} = {<<8{p::P[0].f}};
    o_rep    = {2{p::P[1].f[3:0]}};
    o_agg    = '{p::P[0].f, p::P[1].f};
  end
endmodule

module ctx_par #(parameter logic [7:0] V = p::P[1].f,
                 parameter p::t_t U = p::P[1],
                 parameter p::t_t T = p::TP[1],
                 parameter logic [7:0] L = p::LPW[1]) ();
  logic [7:0] o_v, o_u, o_t, o_l;
  initial begin
    o_v = V; o_u = U.f; o_t = T.f; o_l = L;
  end
endmodule

module ctx_port #(parameter int N = 2) (input logic [7:0] i, output logic [7:0] o);
  logic [7:0] o_n;
  assign o = (N == 2) ? p::P[1].f : i;
  assign o_n = N[7:0] + 8'h01;
endmodule

program prg;
  // program items are not visible from modules, so report via $unit
  initial begin
    if (p::P[1].f !== 8'hbb) prg_fail = 1;
    wait (1'b0); // LRM 24.7: implicit $finish at end of program
  end
endprogram

interface ifc_ctx;
  logic [7:0] o = p::P[1].f;
  logic [7:0] w = p::W[1];
endinterface

interface ifc_sh;
  logic [1:0][7:0] P = {8'hf1, 8'hf2};
  logic [7:0] o;
  initial o = p::P[1].f;
endinterface

module ctx_cov;
  logic [7:0] o;
  covergroup cg @(posedge $root.top.clk);
    cp: coverpoint p::P[1].f;
  endgroup
  cg c1 = new();
  initial o = p::P[1].f;
endmodule


module sub_assign;
  p::t_t a;
  initial a = p::P[1];
endmodule

interface ifc_assign;
  p::t_t a;
  initial a = p::P[1];
endinterface

module par_mod #(parameter logic [7:0] V = p::P[1].f) ();
  logic [7:0] o;
  initial o = V;
endmodule

module port_mod(input logic [7:0] i, output logic [7:0] o);
  assign o = i;
endmodule

module ctx_gen;
  logic [7:0] o_g, o_gc, o_gp, o_l, o_lp;
  logic [15:0] wide;
  for (genvar g = 0; g < 1; g++) begin : gl
    logic [7:0] gf;
    initial gf = p::P[1].f;
    assign o_g = gf;
  end
  if (p::P[1].f == 8'hbb) begin : gc
    initial o_gc = p::P[1].f;
  end
  case (p::P[1].f)
    8'hbb: begin : gp initial o_gp = p::P[1].f; end
    default: begin : gpd initial o_gp = 8'h00; end
  endcase
  let le = p::P[1].f;
  initial begin
    o_l  = le;
    o_lp = p::LPW[1];
    wide = {p::P[1].f, p::P[1].f};
  end
endmodule

module ctx_ff;
  logic clk = 1'b0;
  logic [7:0] o;
  always_ff @(posedge clk) o <= p::P[1].f;
  initial begin #1 clk = 1'b1; #1 clk = 1'b0; end
endmodule

module ctx_alw;
  logic [7:0] o;
  always @(top.clk) o = p::P[1].f;
endmodule

module ctx_let;
  let le = p::P[1].f;
  logic [7:0] o;
  initial o = le;
endmodule

module ctx_blksh;
  logic [7:0] o1, o2;
  initial begin : nbs
    p::t_t [1:0] P;
    P = {12'h012, 12'h013};
    o1 = p::P[1].f;
  end
  task automatic tk(input p::t_t [1:0] P);
    o2 = p::P[1].f;
  endtask
  initial tk({12'h033, 12'h044});
endmodule

module vsh_upk;
  logic [7:0] o;
  initial o = p::UU[1].f;
endmodule


module top;
  logic clk = 1'b0;
  always #1 clk = ~clk;
  // locals from the original report: bare P/a/b shadow the package names
  p::t_t [1:0] P = {12'h011, 12'h022};
  p::t_t a = 12'h055, b = 0;
  parameter logic [7:0] MP = p::P[1].f; // elaborated control

  C c = new();
  CC ccv = new();
  PC #(0) pc0 = new();
  PC #(1) pc1 = new();

  sub_assign  u_sub();
  ifc_assign  u_ifc_a();
  par_mod     u_par();
  logic [7:0] cport_o, cport2_o, cport3_o, cport4_o;
  port_mod    u_port(p::P[1].f, cport_o);
  ctx_port #(2) u_ctx_port(p::P[1].f, cport2_o);
  ctx_port #(p::SEL[1]) u_ctx_port3(p::W[1], cport3_o);
  ctx_port #(4) u_ctx_port4(p::P2[1][0].f, cport4_o);

  sh1 u_sh1(); sh2 u_sh2(); sh3 u_sh3(); sh4 u_sh4(); sh5 u_sh5();
  sh6 u_sh6(); sh7 u_sh7(); sh8 u_sh8(); sh9 u_sh9();
  imp_item u_imp_item(); imp2 u_imp2();
  vsh u_vsh(); vsh_w u_vsh_w(); vsh_fn u_vsh_fn(); vsh_tk u_vsh_tk(); vsh_wr u_vsh_wr();
  vsh_upk u_vsh_upk();
  ctx_fn u_ctx_fn(); ctx_part u_ctx_part(); ctx_sys u_ctx_sys(); ctx_assert u_ctx_assert();
  ctx_pkgfn u_ctx_pkgfn(); ctx_p2 u_ctx_p2(); ctx_assignpat u_ctx_assignpat();
  ctx_par u_ctx_par(); ctx_par #(.V(p::P[0].f)) u_ctx_par2();
  prg prg_i();
  ifc_ctx u_ifc_ctx(); ifc_sh u_ifc_sh();
  ctx_cov u_ctx_cov();
  ctx_gen u_ctx_gen(); ctx_ff u_ctx_ff(); ctx_alw u_ctx_alw(); ctx_let u_ctx_let();
  ctx_blksh u_ctx_blksh();

  logic [7:0] tk2, er;
  string sf;

  initial begin : main
    `SVTEST_INIT
    void'(ccv.randomize());
    #4; // let the helper modules' initials settle (2 clock edges)

    // ---- A. #2852 core, verbatim from the original report ----------------
    `C("A1", p::P[1].f, 8'hbb)
    `C("A2", P[1].f, 8'h11)
    `C("A3", p::a.f, 8'haa)
    `C("A4", a.f, 8'h55)
    p::b.f = 8'h10;
    `C("A5", p::b, 12'h010)
    `C("A6", b, 12'h000)
    p::c.f = 8'h10;
    `C("A7", p::c, 12'h010)
    `C("A8", p::P[1], 12'h0bb)
    `C("A9", p::P, 24'hbb0cc)

    // ---- B. element / member / part / bit reads --------------------------
    `C("B1", p::P[0].f, 8'hcc)
    `C("B2", p::P[0], 12'h0cc)
    `C("B3", p::P[1].lo, 4'h0)
    `C("B4", p::P[1].f[3:0], 4'hb)
    `C("B5", p::P[1].f[7:4], 4'hb)
    `C("B6", p::P[1][3:0], 4'hb)
    `C("B7", p::P[1][11:8], 4'h0)
    `C("B8", p::W[1], 8'h11)
    `C("B9", p::W[0], 8'h22)

    // ---- C. type / range / dimension variants ----------------------------
    `C("C1", p::PL[1].f, 8'hb0)
    `C("C2", p::PA[1].f, 8'hee)
    `C("C3", p::PA[0].f, 8'hdd)
    `C("C4", p::P2[1][0].f, 8'h02)
    `C("C5", p::P2[0][1].f, 8'h03)
    `C("C6", p::E[1], 2'd1)
    `C("C7", p::Q[1].x.f, 8'ha1)
    `C("C8", p::Q[1].y, 4'hb)
    `C("C9", p::TP[1].f, 8'hdd)
    `C("C10", p::U[1].s.f, 8'hf1)
    `C("C11", p::U[1].raw, 12'h0f1)
    `C("C12", p::W3[1], 8'h77)
    `C("C13", p::W4[1][0], 8'h02)
    `C("C14", p::W4[1][1], 8'h01)
    `C("C15", p::WU[1], 8'h33)
    `C("C16", p::WU[0], 8'h44)
    `C("C17", p::NIB[1], 4'ha)
    `C("C18", p::IU[1], 1)
    `C("C19", p::S, 8'h77)
    `C("C20", p::SM[1].f, 4'h2)
    `C("C21", p::NN[1].y.f, 4'h4)
    `C("C22", p::VV[1].s.f, 8'hab)
    `C("C23", p::PFQ[1].a, 8'h11)
    `C("C24", p::EE[1], 2)
    `C("C25", p::P, 24'hbb0cc)


    // ---- D. evaluation contexts -------------------------------------------
    `C("D1", u_sub.a, 12'h0bb)
    `C("D2", u_ifc_a.a, 12'h0bb)
    `C("D3", u_par.o, 8'hbb)
    `C("D4", cport_o, 8'hbb)
    `C("D5", cport2_o, 8'hbb)
    `C("D6", cport3_o, 8'h11)
    `C("D7", cport4_o, 8'h02)
    sf = $sformatf("%h", p::P[1].f);
    `SVTEST_CHECK(sf == "bb", "D8: $sformatf of p::P[1].f")
    `C("D9", $bits(p::P[1]), 12)
    `C("D10", $size(p::P), 2)
    `C("D11", $high(p::P), 1)
    `C("D12", $low(p::P), 0)
    `C("D13", $left(p::P), 1)
    `C("D14", $right(p::P), 0)
    `C("D15", $sformatf("%0d", p::P[1].f) == "187", 1)
    `C("D16", $signed(p::P[1].f), -69)
    `C("D17", {p::P[0].f, p::P[1].f} >> 8, 8'hcc)
    `C("D18", {2{p::P[1].f[3:0]}}, 8'hbb)
    `C("D19", p::P[1].f inside {8'hbb, 8'hcc}, 1'b1)
    `C("D20", p::P[1].f + 8'h01, 8'hbc)

    // ---- E. local-shadowing matrix ----------------------------------------
    `C("E1", u_sh1.o, 8'hbb)
    `C("E2", u_sh2.o, 8'hbb)
    `C("E3", u_sh3.o, 8'hbb)
    `C("E4", u_sh4.o, 8'hbb)
    `C("E5", u_sh5.o, 8'hbb)
    `C("E6", u_sh6.o, 8'hbb)
    `C("E7", u_sh7.o, 8'hbb)
    `C("E8", u_sh8.o, 8'hbb)

    // ---- F. package variable packed array of structs (control) ------------
    `C("F1", p::V[1], 12'h0f1)
    `C("F2", p::V[1].f, 8'hf1)

    // ---- G. package variable packed logic array ---------------------------
    `C("G1", p::WV[1], 8'h11)
    `C("G2", u_vsh.o, 8'h11)
    `C("G3", u_vsh_w.o, 8'h99)
    `C("G4", u_vsh_fn.o_rd, 8'h11)
    `C("G5", u_vsh_fn.o_wr, 8'h11)


    // ---- H. package unpacked array of packed structs (control) -------------
    `C("H1", p::UU[1], 12'h0a2)
    `C("H2", p::UU[1].f, 8'ha2)
    `C("H3", u_vsh_upk.o, 8'ha2)
    `C("H4", u_vsh_tk.o, 8'h11)

    // ---- I. class-scope parameter packed array ----------------------------
    `C("I1", C::CP[1], 8'h55)
    `C("I2", C::get_cp(), 8'h55)
    `C("I3", C::get_cp0(), 8'h66)
    `C("I4", C::get_cpw(), 8'h66)
    `C("I5", C::get_cppart(), 4'h5)
    `C("I6", C::CLP[1].f, 8'hb1)
    `C("I7", C::CLP2[1][0].f, 8'h02)
    `C("I8", C::CW[1], 8'h71)
    `C("I9", C::CN[1], 3)
    `C("I10", C::CNIB[1], 4'hc)
    `C("I11", C::CSM[1].f, 4'h6)
    `C("I12", C::C2D[1][0].f, 8'h02)
    `C("I13", C::C3D[1][0][1].f, 8'h03)
    `C("I14", C::C4D[1][0][0], 8'h94)
    `C("I15", C::CW3[1][0], 8'h92)
    `C("I16", C::CWU[1], 8'h8a)
    `C("I17", C::CIU[1], 5)
    `C("I18", C::CS, 8'h8c)
    `C("I19", C::CPK[1].f, 8'hdd)
    `C("I20", C::CQ[1].y.f, 4'h1)
    `C("I21", C::CU[1].s.f, 8'hfe)
    `C("I22", C::CD[1].s.f, 8'hd1)
    `C("I23", C::CSV[1], 8'h81)
    `C("I24", C::W[1], 8'h31)

    // ---- J. $unit-scope parameter packed array (control) ------------------
    `C("J1", UP[1].f, 8'hbb)
    `C("J2", UW[1], 8'h11)
    `C("J3", UE[1], UB)

    // ---- K. explicit item import ------------------------------------------
    `C("K1", u_imp_item.o, 8'hbb)

    // ---- L. package localparam packed arrays -------------------------------
    `C("L1", p::LPK[1].f, 8'hdd)
    `C("L2", p::LPK[0].f, 8'hee)
    `C("L3", p::LPW[1], 8'h12)
    `C("L4", p::LP2[1][0].f, 8'h02)
    `C("L5", p::LS, 8'h6b)
    `C("L6", p::LSM[1].f, 4'h4)
    `C("L7", p::SEL[1], 1)
    `C("L8", p::P[p::SEL[1]].f, 8'hbb)


    // ---- M. package-scope functions and tasks -----------------------------
    `C("M1", p::pf(), 8'hbb)
    `C("M2", p::pf_qf(), 8'h11)
    `C("M3", p::pf_idx(), 8'hbb)
    `C("M4", p::pf_local(), 8'hbb)
    `C("M5", u_ctx_pkgfn.o, 8'hbb)
    `C("M6", u_ctx_pkgfn.o_fn, 8'hbb)
    `C("M7", u_ctx_pkgfn.o_qf, 8'h11)
    `C("M8", u_ctx_pkgfn.o_idx, 8'hbb)
    `C("M9", u_ctx_pkgfn.o_local, 8'hbb)
    `C("M10", u_ctx_pkgfn.o_tk, 8'hbb)

    // ---- N. class methods, static members, initializers, constraints ------
    `C("N1", c.m_struct(), 8'hbb)
    `C("N2", C::m_packed(), 8'h11)
    `C("N3", C::m_case(), 8'hbb)
    `C("N4", C::m_tern(), 8'hcc)
    `C("N5", C::m_fmt(), 8'hbb)
    `C("N6", C::m_bits(), 8'hbb)
    `C("N7", C::m_concat(), 8'hbb)
    `C("N8", C::m_nested(), 8'hbb)
    `C("N9", C::m_loop(), 8'hbb)
    `C("N10", C::m_pidx(), 8'hbb)
    `C("N11", C::m_p2(), 8'h41)
    `C("N12", C::m_lpk(), 8'hdd)
    `C("N13", C::m_lpw(), 8'h12)
    `C("N14", C::m_wv(), 8'h11)
    `C("N15", C::m_enum(), 2'd1)
    `C("N16", C::m_part(), 4'hb)
    `C("N17", C::m_2d(), 8'h02)
    `C("N18", C::m_3d(), 8'h03)
    `C("N19", C::m_4d(), 8'h44)
    `C("N20", C::m_w3(), 8'h77)
    `C("N21", C::m_w4(), 8'h02)
    `C("N22", C::m_wu(), 8'h33)
    `C("N23", C::m_iu(), 1)
    `C("N24", C::m_scalar(), 8'h77)
    `C("N25", C::m_qf(), 8'h11)
    `C("N26", C::m_nn(), 4'h4)
    `C("N27", C::m_vv(), 8'hab)
    `C("N28", C::m_shdw(), 8'hbb)
    `C("N29", C::m_shadow_w(), 8'h11)
    `C("N30", C::get_clp(), 8'hb1)
    `C("N31", C::get_csv(), 8'h81)
    `C("N32", C::get_pkgfn(), 8'h11)
    `C("N33", c.qpi, 8'hbb)
    `C("N34", c.qpi2[1], 8'hbb)
    `C("N35", c.qpi2[0], 8'hcc)
    `C("N36", ccv.cv, 8'hbb)
    `C("N37", ccv.v, 8'hbb)
    `C("N38", pc0.o, 8'hcc)
    `C("N39", pc1.o, 8'hbb)

    // ---- O. enum-typed indexed reads --------------------------------------
    `C("O1", p::LE[1], 2'd2)
    `C("O2", p::LE1[1], 1)
    `C("O3", p::LE3[1], 5)
    `C("O4", p::LE4[1], 2)
    `C("O5", p::LE5[1], 4)
    `C("O6", p::LE6[1], 7)
    `C("O7", p::EE[1], 2)
    `C("O8", C::CE[1], 2'd2)
    `C("O9", C::CE1[1], 1)
    `C("O10", C::CE3[1], 5)
    `C("O11", C::CE4[1], 2)
    `C("O12", C::CE5[1], 4)
    `C("O13", C::CE6[1], 7)


    // ---- P. procedural / generate / interface / program / port contexts ---
    u_ctx_fn.tk_out(tk2);
    `C("P1", u_ctx_fn.o_fork, 8'hbb)
    `C("P2", u_ctx_fn.o_blk, 8'hcc)
    `C("P3", u_ctx_fn.o_rep, 8'hbb)
    `C("P4", u_ctx_fn.o_while, 8'hbb)
    `C("P5", u_ctx_fn.o_for, 8'hbb)
    `C("P6", u_ctx_fn.o_comb, 8'hbb)
    `C("P7", u_ctx_fn.fn_blk(), 8'hbb)
    `C("P8", u_ctx_fn.fn_case(), 8'hcc)
    `C("P9", tk2, 8'hbb)
    `C("P10", u_ctx_part.o_up, 4'hb)
    `C("P11", u_ctx_part.o_dn, 4'hb)
    `C("P12", u_ctx_part.o_var, 4'h7)
    `C("P13", u_ctx_part.o_w, 4'hb)
    `C("P14", u_ctx_part.o_nib, 8'h0a)
    `C("P15", u_ctx_part.o_2d, 8'h02)
    `C("P16", u_ctx_part.o_str, 8'h02)
    `C("P17", u_ctx_part.o_cat, 8'hcc)
    `C("P18", u_ctx_sys.o_fmt, 8'hbb)
    `C("P19", u_ctx_sys.o_bits, 8'hbb)
    `C("P20", u_ctx_sys.o_size, 8'hbb)
    `C("P21", u_ctx_sys.o_high, 8'hbb)
    `C("P22", u_ctx_sys.o_low, 8'hbb)
    `C("P23", u_ctx_sys.o_left, 8'hbb)
    `C("P24", u_ctx_sys.o_right, 8'hbb)
    `C("P25", u_ctx_sys.o_oh, 8'hbb)
    `C("P26", u_ctx_sys.o_sgn, 8'hbb)
    `C("P27", u_ctx_assert.o_pre, 8'hbb)
    `C("P28", u_ctx_assert.o_def, 8'hbb)
    `C("P29", u_ctx_gen.o_g, 8'hbb)
    `C("P30", u_ctx_gen.wide, 16'hbbbb)
    `C("P31", u_ctx_gen.o_gc, 8'hbb)
    `C("P32", u_ctx_gen.o_gp, 8'hbb)
    `C("P33", u_ctx_gen.o_l, 8'hbb)
    `C("P34", u_ctx_gen.o_lp, 8'h12)
    `C("P35", u_ctx_assignpat.o_pat[1], 8'hbb)
    `C("P36", u_ctx_assignpat.o_cast, 8'hbb)
    `C("P37", u_ctx_assignpat.o_stream, 8'hcc)
    `C("P38", u_ctx_assignpat.o_rep, 8'hbb)
    `C("P39", u_ctx_assignpat.o_agg[1], 8'hcc)
    `C("P40", u_ctx_par.o_v, 8'hbb)
    `C("P41", u_ctx_par.o_u, 8'hbb)
    `C("P42", u_ctx_par.o_t, 8'hdd)
    `C("P43", u_ctx_par.o_l, 8'h12)
    `C("P44", u_ctx_par2.o_v, 8'hcc)
    `C("P45", u_ctx_par2.o_t, 8'hdd)
    `C("P46", cport_o, 8'hbb)
    `C("P47", cport3_o, 8'h11)
    `C("P48", u_ctx_port3.o_n, 8'h02)
    `C("P49", prg_fail, 0)
    `C("P50", u_ifc_ctx.o, 8'hbb)
    `C("P51", u_ifc_ctx.w, 8'h11)
    `C("P52", u_ctx_cov.o, 8'hbb)
    `C("P53", u_ctx_p2.o_p, 8'hbb)
    `C("P54", u_ctx_p2.o_p2, 8'h41)
    `C("P55", u_ctx_p2.o_w, 8'h11)
    `C("P56", u_ctx_p2.o_w2, 8'h21)
    `C("P57", u_ctx_p2.o_fn, 8'hbb)
    `C("P58", u_ctx_p2.o_fn2, 8'h41)

    // ---- Q. package variable indexed writes (control) ---------------------
    p::V[1].f = 8'h5a;
    `C("Q1", p::V[1], 12'h05a)
    p::WV[1] = 8'h66;
    `C("Q2", p::WV[1], 8'h66)
    p::UU[1].f = 8'h77;
    `C("Q3", p::UU[1], 12'h077)
    `C("Q4", u_vsh_wr.o_wr, 8'h5a)
    `C("Q5", u_vsh_wr.o_rd, 8'h33)
    `C("Q6", u_vsh_wr.o_c, 8'h00)

    // ---- R. extended cousins -----------------------------------------------
    // 2-state / signed / enum-field / single-element type variants
    `C("R1", p::BW[1], 8'ha5)
    `C("R2", p::BY[1], 8'h12)
    `C("R3", p::SW[1], 8'h80)
    `C("R4", p::ES[1].f, 8'he2)
    `C("R5", p::ES[1].e, p::E1)
    `C("R6", p::P1E[0].f, 8'hee)
    // part-select shapes not covered above
    `C("R7", p::P[1].f[3+:4], 4'h7)
    `C("R8", p::P2[1][0][3:0], 4'h2)
    // enum element as case selector with enum labels
    er = 8'h00;
    case (p::E[1]) p::E1: er = 8'h01; default: er = 8'h00; endcase
    `C("R9", er, 8'h01)
    // operator-operand contexts (inside/arith/shift/reduction/clog2)
    `C("R10", C::m_inside(), 1'b1)
    `C("R11", C::m_arith(), 8'hbc)
    `C("R12", C::m_shift(), 8'h0b)
    `C("R13", C::m_red(), 1'b0)
    `C("R14", C::m_clog2(), 8'h08)
    // do-while loop and local array indexed by a package element
    `C("R15", C::m_dowhile(), 8'hbb)
    `C("R16", C::m_idxarr(), 8'h31)
    // new shadow kinds: declaration-after-use, import of another package's P,
    // named-block local, task formal, class property, interface local
    `C("R17", u_sh9.o, 8'hbb)
    `C("R18", u_imp2.o, 8'hbb)
    `C("R19", u_ctx_blksh.o1, 8'hbb)
    `C("R20", u_ctx_blksh.o2, 8'hbb)
    `C("R21", c.m_cshdw(), 8'hbb)
    `C("R22", u_ifc_sh.o, 8'hbb)
    // cross-package: p2/p3 functions reading p::P under their own P shadow
    `C("R23", p2::pf_cross(), 8'hbb)
    `C("R24", p3::pf3(), 8'hbb)
    `C("R25", C::m_cross(), 8'hbb)
    `C("R26", C::m_p3(), 8'hbb)
    // further procedural contexts: always_ff NBA, always @(*), let
    `C("R27", u_ctx_ff.o, 8'hbb)
    `C("R28", u_ctx_alw.o, 8'hbb)
    `C("R29", u_ctx_let.o, 8'hbb)
    // method-context variants of the new type shapes
    `C("R30", C::m_bw(), 8'ha5)
    `C("R31", C::m_by(), 8'h12)
    `C("R32", C::m_sw(), 8'h80)
    `C("R33", C::m_es(), 8'he2)
    `C("R34", C::m_p1e(), 8'hee)
    `C("R35", C::m_psp(), 8'h07)
    `C("R36", C::m_p2p(), 8'h02)
    // class method default argument; module parameter initializer (control)
    `C("R37", c.m_defarg(), 8'hbb)
    `C("R38", MP, 8'hbb)

    `SVTEST_PASSFAIL
    $finish;
  end
endmodule
