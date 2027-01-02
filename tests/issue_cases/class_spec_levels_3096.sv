// mwe.sv -- parameterized-class specializations in Xezim 0.11.8 (git 2e105fd85)
// IEEE 1800-2023 8.4/8.15/8.16/8.17/8.24/8.25/8.25.1/8.26.  Primary defect:
// `b = d;` where G#(T) extends T, so G#(G#(P)) IS-A G#(P) -- a plain legal
// upcast Xezim rejects as "distinct specializations ... need $cast", aborting
// the run.  Checks: S1..S33 foundational, C-01..C-205 cousins; every
// `ifndef _DISABLE_XEZIM_BUG_ guard wraps one rejected statement and its
// `else leg $casts so dependent checks still run.  xezim: no define ->
// Simulation error (41 rejections, 0 checks run); +define ->
// TEST_FAIL count=63 (see ISSUE.md).
`timescale 1ns/1ps

`ifndef SVTEST_DEFS_SVH
`define SVTEST_DEFS_SVH
`define INIT \
  int failures; \
  failures = 0;
`define CHK(expr, msg) \
  if (!(expr)) begin \
    failures++; \
    $display("FAIL @%0t : %s", $time, msg); \
  end
`define PASSFAIL \
  if (failures == 0) begin \
    $display("TEST_PASS"); \
  end else begin \
    $display("TEST_FAIL count=%0d", failures); \
    $fatal(1); \
  end
`endif

package pk;
  typedef logic [6:0] s7_t;
  typedef s7_t s7_alias_t;
  localparam int W12 = 12;
  class item;
    int id = 7;
  endclass
  class item2 extends item;      // subclass of a package class as type arg
    int id2 = 21;
  endclass
  typedef logic [3:0] n4_t;      // package typedef alias used from 2 modules
  localparam int N3 = 3;
endpackage

package pk3;
  class thing;                   // imported vs package-qualified type argument
    int id = 9;
  endclass
endpackage

package pk4;                    // package-scope typedef of a specialization
  class box #(type T = int);
    static int made = 0;
    function new();
      made++;
    endfunction
  endclass
  typedef box #(byte) bb_t;
  typedef bb_t bb2_t;            // typedef of that typedef
endpackage

// $unit-scope declarations
class base;
  int id = 1;
endclass

class two #(type A = int, type B = byte, int N = 1);
  static int s_cnt = 0;          // per-specialization static (8.25)
  typedef A a_t;                 // class-scope typedef & localparam (8.25.1)
  localparam int A_BITS = $bits(A);
  static function string show();
    return $sformatf("%0d,%0d,%0d", $bits(A), $bits(B), N);
  endfunction
  extern static function int ext_sum();  // out-of-block method (8.24)
endclass

function int two::ext_sum();
  return $bits(A) + $bits(B) + N;
endfunction

class holder #(type T = base);
  function int id();
    T o = new;
    return o.id;
  endfunction
endclass

class P;
  int k = 5;
  virtual function int get();
    return k;
  endfunction
endclass

// the heart of the primary defect: the base class of G is its own type
// parameter, so G#(G#(P)) is a *direct subclass* of G#(P) (8.25,
// "class D4 #(type P = C#(real)) extends P").
class G #(type T = P) extends T;
  int m = 7;
  virtual function int get();    // virtual override on parameterized base T
    return m;
  endfunction
  function int get_super();      // super.method() when base is type param T
    return super.get();
  endfunction
endclass


// cousin hierarchy: a generic class whose base class is its own type
// parameter AND which carries a value parameter, so specialization identity,
// inheritance and static storage all depend on the parameter list.
class Leaf;                      // non-parameterized root of the chain
  int k = 5;
  static int root_hits = 0;      // shared by every Cn specialization
  function new();
    root_hits++;
  endfunction
  virtual function int get();
    return k;
  endfunction
  virtual function string tag();
    return "Leaf";
  endfunction
  virtual function int vtag();
    return 1;
  endfunction
endclass

class Cn #(type T = Leaf, int N = 1) extends T;
  typedef struct packed {
    logic [2:0] a;
    logic [3:0] b;
  } a_t;                         // 7 bits
  localparam int A_BITS = $bits(a_t);
  typedef logic [N-1:0] w_t;
  typedef Cn #(T, N) self_t;
  // class-scope typedefs of the specialization, spelled in every equivalent
  // way (8.25.1, 6.18.9)
  typedef self_t self2_t;                       // typedef of a typedef
  typedef Cn #(.T(T), .N(N)) named_t;           // named arguments
  localparam int W = N;
  typedef Cn #(T, W) lp_t;                      // localparam value argument
  typedef Cn #(Leaf, 2) concrete_t;             // concrete specialization
  typedef enum bit [1:0] { RED = 2'd1, GREEN = 2'd2, BLUE = 2'd3 } col_t;

  int       m = 7;
  w_t       w;
  static int cnt = 0;            // per-specialization
  static int seq = 0;            // per-specialization
  int       id;

  function new();
    cnt++;
    seq++;
    id = seq;
  endfunction

  virtual function int get();
    return m;
  endfunction
  virtual function int vtag();
    return 10 + N;
  endfunction : vtag
  virtual function string tag();
    return "Cn";
  endfunction : tag
  static function int stat();
    return 100 + N;
  endfunction : stat
  virtual function int shadow_param();
    int N;                       // shadows the class parameter
    N = 42;
    return Cn::N + N;            // class-scope :: disambiguates (8.25.1)
  endfunction : shadow_param
  function int get_super();
    return super.get();
  endfunction
  function int vtag_super();
    return super.vtag();
  endfunction
  function int tag_super_len();
    return super.tag().len();
  endfunction
  virtual function self_t clone_like();
    self_t s;
    s = new;
    s.m = m;
    return s;
  endfunction : clone_like
  extern function int ext_id();
  extern static function int ext_stat();
endclass

function int Cn::ext_id();
  return id + Cn::A_BITS;
endfunction : ext_id

function int Cn::ext_stat();
  return Cn::N * 2;
endfunction : ext_stat

// non-parameterized class that extends one concrete specialization
class Fixed3 extends Cn #(Leaf, 3);
  typedef Cn #(Leaf, 3) f_t;                     // subclass-scope typedef
  virtual function int vtag();
    return 403;
  endfunction : vtag
endclass

// extends the specialization through a *typedef* of it; super. then resolves
// into the Cn#(Leaf,2) level (8.15, 8.25)
typedef Cn #(Leaf, 2) u_ca_t;    // $unit typedef of a specialization

class Fixed2 extends u_ca_t;
  function int sup_vtag();
    return super.vtag();
  endfunction
  function int sup_get();
    return super.get();
  endfunction
endclass

// a class whose type parameter is a specialization, with a member of that
// type -- $cast into a T-typed member (8.16, 8.25)
class H #(type T = Leaf);
  T t;
  function int do_cast(Leaf x);
    return $cast(t, x);
  endfunction
endclass

// interface class implemented by a parameterized class (8.26)
interface class IVal;
  pure virtual function int val();
endclass

class Impl #(type T = int, int K = 4) extends Leaf implements IVal;
  T   v;
  int kk;
  function new();
    kk = K;
  endfunction
  virtual function int val();
    return kk;
  endfunction : val
endclass

// holder that hands out a handle of its type parameter (upcast through a
// type-parameter-typed property)
class holder2 #(type T = pk::item);
  T o = new;
  function int id();
    return o.id;
  endfunction
  function T get_o();
    return o;
  endfunction
endclass


// a generic class declared in a module scope -- 8.25: each instance of the
// scope containing the generic class declaration creates a unique generic
// class, so the static slots must be per instance.
module holder_m #(int OFF = 0);
  class M #(type T = int) extends Leaf;
    static int hits = 0;
    int      tv;
    function new();
      tv = OFF + M::hits;
      hits++;
    endfunction
  endclass
  typedef M #(int) m_int_t;
  m_int_t a;
  initial a = new;
  function int get_tv();
    return a.tv;
  endfunction
  function int get_hits();
    return M #(int)::hits;
  endfunction
  function int bump();
    m_int_t x;
    x = new;
    return get_hits();
  endfunction
endmodule

// a $unit-scope generic class is one type for the whole system, so a static
// written in top must be visible (and callable) from another module.
module reader_m;
  function int read_cnt();
    return two #(int, byte, 1)::s_cnt;
  endfunction
  function string read_show();
    return two #(int, byte, 1)::show();
  endfunction
endmodule

module top;
  import pk3::thing;             // imported vs package-qualified type argument
  typedef two #(pk::s7_t, logic [4:0], 2) first_t;
  typedef two #(logic [4:0], pk::s7_t, 2) second_t;
  typedef two #(.A(pk::s7_t), .N(pk::W12)) named_t;
  typedef two #(int, byte, $bits(pk::s7_t)) bits_t;
  typedef two #(logic [4:0], byte, pk::W12) const_t;
  typedef holder #(pk::item) holder_t;

  // chained package typedef & local typedef wrapping a package typedef
  typedef pk::s7_t local_s7_t;
  typedef two #(pk::s7_alias_t, logic [4:0], 2) pkg_alias_t;
  typedef two #(local_s7_t, logic [4:0], 2) local_wrap_t;

  holder_t h = new;
  holder #(pk::item) g = new;

  G #(G #(P)) d = new;
  G #(P) b;
  P root_p;

  // ---- cousin declarations ----
  typedef Cn #(Leaf, 2)                   ca_t;
  typedef Cn #(Cn #(Leaf, 2), 3)          cb_t;
  typedef Cn #(Cn #(Cn #(Leaf, 2), 3), 4) cc_t;
  typedef Cn #(Leaf, 2)                   ca_alias_t;   // same type as ca_t
  typedef ca_t                            ca_t2_t;      // typedef of a typedef
  typedef two #(pk::s7_t, logic [4:0], 2) first_dup_t;  // same type as first_t
  typedef Impl #(int, 4)                  impl4_t;
  typedef Cn #(Leaf, 2)::col_t            col_pub_t;    // class-scope enum (8.25.1)
  typedef G #(P)                          g1_t;
  typedef G #(G #(P))                     g2_t;
  typedef G #(G #(G #(P)))                g3_t;
  typedef Cn #(Leaf, 3)                   cl3_t;
  typedef Cn #(Leaf, 1)                   Cn_default_t; // == Cn #() default
  localparam int LW = 2;                  // module localparam as spec argument

  ca_t        ca, ca2, ca_alias;
  ca_t2_t     ca_t2;
  cb_t        cb;
  cc_t        cc;
  Leaf        croot;
  Fixed3      fx;
  Fixed2      f2;
  impl4_t     im;
  IVal        iv;
  holder2 #(pk::item2) h2;
  pk::item    it;
  G #(G #(G #(P))) d3 = new;
  P                p_only;
  G #(P)           p_only_g;

  holder_m #(.OFF(0))   hm0 ();
  holder_m #(.OFF(100)) hm1 ();
  reader_m              rm  ();

  // polymorphism through a base-specialization parameter / return type (8.16)
  function int take_g(G #(P) x);
    return x.get();
  endfunction : take_g
  function int take_cn(ca_t x);
    return x.get();
  endfunction : take_cn
  function int take_self(Cn #(Leaf, 2)::self_t x);  // class-scope typedef formal
    return x.get();
  endfunction : take_self
  function g1_t make_g();
    g2_t t;
    g1_t r;
    int  rc;
    t = new;
`ifndef _DISABLE_XEZIM_BUG_
    // legal upcast: G#(G#(P)) IS-A G#(P) because G #(type T = P) extends T
    return t;
`else
    rc = $cast(r, t);
    return r;
`endif
  endfunction : make_g

  typedef struct { ca_t h; } cn_holder_t;  // struct member of a specialization

  function ca_t mk_cn2();   // return type is the base specialization
    cb_t t;
    ca_t r;
    int  rc;
    t = new;
`ifndef _DISABLE_XEZIM_BUG_
    return t;
`else
    rc = $cast(r, t);
    return r;
`endif
  endfunction : mk_cn2

  // module-scope class with a specialization-typed property: assignment and
  // $cast into `obj.p` (8.16)
  class MBox;
    ca_t p;
    function int pg();
      return p.get();
    endfunction
  endclass


  initial begin
  // ---- local declarations (must precede `INIT) ----
  g2_t            d2;
  g1_t            gb;
  g1_t            arr_g[2];
  ca_t            cn_l1;
  cb_t            cn_l2;
  cl3_t           cn_l3;
  ca_t            cn_arr[2];
  ca_t            cn_q[$];
  ca_t            cn_asa[string];
  ca_t            cn_null;
  Leaf            lf;
  col_pub_t       cp;
  g1_t            g_sel;
  g1_t            g_ret;
  ca_t2_t         ca2b;
  Cn_default_t    cd;
  Cn #(Leaf, 1)   cd2;
  IVal            ivv;
  impl4_t         im2;
  pk::item        pkitem;
  int             seq_a, seq_b;
  int             cnt_a, cnt_b;
  string          ks;
  cc_t            cc_clone;
  int             hm_a, hm_b;
  int             cast_rc;
  // specialization-signature canonicalization locals (8.25, 6.18.9, 6.20.2)
  two #(.A(pk::s7_t), .B(logic [4:0]), .N(2))   canon_named_t;
  two #(pk::s7_t, logic [4:0], 2)               canon_pos_t;
  two #(pk::s7_t)                               canon_partial_t;
  two #(pk::s7_t, byte, 1)                      canon_partial_full_t;
  two #(.N(2))                                  canon_partial_named_t;
  two #(int, byte, 2)                           canon_partial_named_full_t;
  two                                           canon_bare_t;
  two #(int, byte, 1)                           canon_bare_full_t;
  two #(pk::s7_t, logic [4:0], 2'd2)            canon_sized_t;
  two #(pk::s7_t, logic [4:0], 32'd2)           canon_sized32_t;
  two #(pk::s7_t, logic [4:0], 2'b10)           canon_bin_t;
  two #(pk::s7_t, logic [4:0], (2))             canon_paren_t;
  two #(pk::s7_t, logic [4:0], +2)              canon_unary_t;
  two #(pk::s7_t, logic [4:0], 1+1)             canon_expr_t;
  two #(pk::s7_t, logic [4:0], pk::W12)         canon_pkgconst_t;
  two #(pk::s7_t, logic [4:0], 12)              canon_lit12_t;
  two #(pk::s7_t, logic [4:0], $bits(pk::s7_t)) canon_bits_t;
  two #(pk::s7_t, logic [4:0], 7)               canon_lit7_t;
  two #(pk::s7_alias_t, logic [4:0], 2)         canon_alias_t;
  two #(logic [6:0], logic [4:0], 2)            canon_under_t;
  Cn #(ca_t, 3)                                 canon_nested_t;
  Cn #(Cn #(Leaf, 2), 3)                        canon_inline_t;
  holder #(thing)                               canon_imported_t;
  holder #(pk3::thing)                          canon_pkgqual_t;
  two #(.N(2), .A(pk::s7_t), .B(logic [4:0]))   canon_reord_t;
  two #(.A(pk::s7_t), .B(logic [4:0]), .N(2))   canon_reord_full_t;
  two #(.A(pk::s7_t), .N(2))                    canon_elide_t;
  two #(pk::s7_t, byte, 2)                      canon_elide_full_t;
  two #(pk::s7_t, logic [4:0], LW)              canon_lpw_t;
  // class-scope typedefs of a specialization as $cast destinations
  Cn #(Leaf, 2)::self_t      cs_self_t;
  Cn #(Leaf, 2)::self2_t     cs_self2_t;
  Cn #(Leaf, 2)::named_t     cs_named_t;
  Cn #(Leaf, 2)::lp_t        cs_lp_t;
  Cn #(Leaf, 2)::concrete_t  cs_concrete_t;
  Fixed3::f_t                cs_f_t;
  Fixed3::self_t             cs_inherited_t;
  // $cast into a T-typed member
  H #(Cn #(Leaf, 2))         hh;
  // struct member of a specialization type
  cn_holder_t                ch;
  int                        cast_ok;
  // further cousins
  ca_t            cn_dyn[];
  MBox            mb;
  pk4::bb_t       pbb;
  pk4::box #(byte) pbb2;
  pk4::bb2_t      pbb3;
  int             f2_cnt_a, f2_cnt_b;
  `INIT

  // S1..S33: foundational checks
  `CHK(first_t::show() == "7,5,2", $sformatf("S1 first_t::show exp 7,5,2 got %s", first_t::show()))
  `CHK(second_t::show() == "5,7,2", $sformatf("S2 second_t::show exp 5,7,2 got %s", second_t::show()))
  `CHK(named_t::show() == "7,8,12", $sformatf("S3 named_t::show exp 7,8,12 got %s", named_t::show()))
  `CHK(bits_t::show() == "32,8,7", $sformatf("S4 bits_t::show exp 32,8,7 got %s", bits_t::show()))
  `CHK(const_t::show() == "5,8,12", $sformatf("S5 const_t::show exp 5,8,12 got %s", const_t::show()))
  `CHK((two#(pk::s7_t, logic [4:0], 2)::show()) == "7,5,2", $sformatf("S6 inline spec 1 exp 7,5,2 got %s", two#(pk::s7_t, logic [4:0], 2)::show()))
  `CHK((two#(logic [4:0], pk::s7_t, 2)::show()) == "5,7,2", $sformatf("S7 inline spec 2 exp 5,7,2 got %s", two#(logic [4:0], pk::s7_t, 2)::show()))
  `CHK(h.id() === 7, $sformatf("S8 h.id() exp 7 got %0d", h.id()))
  `CHK(g.id() === 7, $sformatf("S9 g.id() exp 7 got %0d", g.id()))
  `CHK(d.k === 5, $sformatf("S10 d.k exp 5 got %0d", d.k))
  `CHK(d.m === 7, $sformatf("S11 d.m exp 7 got %0d", d.m))
  `CHK(d.get() === 7, $sformatf("S12 d.get() virtual exp 7 got %0d", d.get()))
  // per-specialization static isolation
  first_t::s_cnt = 42;
  second_t::s_cnt = 99;
  `CHK(first_t::s_cnt === 42, $sformatf("S13 first_t::s_cnt exp 42 got %0d", first_t::s_cnt))
  `CHK(second_t::s_cnt === 99, $sformatf("S14 second_t::s_cnt exp 99 got %0d", second_t::s_cnt))
  // chained / wrapped package typedefs
  `CHK(pkg_alias_t::show() == "7,5,2", $sformatf("S15 pkg_alias_t::show exp 7,5,2 got %s", pkg_alias_t::show()))
  `CHK(local_wrap_t::show() == "7,5,2", $sformatf("S16 local_wrap_t::show exp 7,5,2 got %s", local_wrap_t::show()))
  // class-scope typedef & localparam
  `CHK($bits(first_t::a_t) === 7, $sformatf("S17 $bits(first_t::a_t) exp 7 got %0d", $bits(first_t::a_t)))
  `CHK(first_t::A_BITS === 7, $sformatf("S18 first_t::A_BITS exp 7 got %0d", first_t::A_BITS))
  // extern method on a parameterized class
  `CHK(first_t::ext_sum() === 14, $sformatf("S19 first_t::ext_sum exp 14 got %0d", first_t::ext_sum()))
  `CHK(named_t::ext_sum() === 27, $sformatf("S20 named_t::ext_sum exp 27 got %0d", named_t::ext_sum()))
  // super.get() in G#(T) extends T
  `CHK(d.get_super() === 7, $sformatf("S21 d.get_super() exp 7 got %0d", d.get_super()))

  // ---- the primary defect: plain upcast G#(G#(P)) -> G#(P) ----
`ifndef _DISABLE_XEZIM_BUG_
  b = d;
`else
  cast_rc = $cast(b, d);
`endif
  `CHK(b != null, "S22 upcast b = d gave null")
  `CHK(b.k === 5, $sformatf("S23 b.k exp 5 got %0d", b.k))
  `CHK(b.m === 7, $sformatf("S24 b.m exp 7 got %0d", b.m))
  `CHK(b.get() === 7, $sformatf("S25 b.get() virtual exp 7 got %0d", b.get()))
  // handle aliasing across the upcast hierarchy
  d.k = 11;
  d.m = 22;
  `CHK(b.k === 11, $sformatf("S26 aliased b.k exp 11 got %0d", b.k))
  `CHK(b.m === 7, $sformatf("S27 aliased b.m (base copy) exp 7 got %0d", b.m))
  // reset for subsequent checks
  d.k = 5;
  d.m = 7;

  // dynamic $cast(b, d) & root base P upcast
  b = null;
  `CHK($cast(b, d) == 1, "S28 $cast(b, d) G#(G#(P)) -> G#(P) failed")
  if (b != null) begin
    `CHK(b.k === 5, $sformatf("S29 cast b.k exp 5 got %0d", b.k))
    `CHK(b.get() === 7, $sformatf("S30 cast b.get() exp 7 got %0d", b.get()))
  end
  root_p = d;
  `CHK(root_p != null, "S31 upcast root_p = d gave null")
  if (root_p != null) begin
    `CHK(root_p.k === 5, $sformatf("S32 root_p.k exp 5 got %0d", root_p.k))
    `CHK(root_p.get() === 7, $sformatf("S33 root_p.get() exp 7 got %0d", root_p.get()))
  end


  // C-01..C-14: construction / property init / virtual dispatch inside one
  //             specialization of Cn #(T = Leaf, N)
  ca  = new;
  ca2 = new;
  `CHK(ca.m === 7, $sformatf("C-01 ca.m exp 7 got %0d", ca.m))
  `CHK(ca.k === 5, $sformatf("C-02 ca.k (extends T) exp 5 got %0d", ca.k))
  `CHK(ca.get() === 7, $sformatf("C-03 ca.get() virtual exp 7 got %0d", ca.get()))
  `CHK(ca.vtag() === 12, $sformatf("C-04 ca.vtag() 10+N, N=2 exp 12 got %0d", ca.vtag()))
  `CHK(ca.tag() == "Cn", $sformatf("C-05 ca.tag() exp Cn got %s", ca.tag()))
  `CHK(ca.tag_super_len() === 4, $sformatf("C-06 ca.tag_super_len() (Leaf) exp 4 got %0d", ca.tag_super_len()))
  `CHK(ca.vtag_super() === 1, $sformatf("C-07 ca.vtag_super() (Leaf) exp 1 got %0d", ca.vtag_super()))
  `CHK(ca.get_super() === 5, $sformatf("C-08 ca.get_super() (Leaf) exp 5 got %0d", ca.get_super()))
  `CHK(ca.shadow_param() === 44, $sformatf("C-09 ca.shadow_param() 2+42 exp 44 got %0d", ca.shadow_param()))
  `CHK(ca.ext_id() === 8, $sformatf("C-10 ca.ext_id() 1+7 exp 8 got %0d", ca.ext_id()))
  `CHK(ca2.ext_id() === 9, $sformatf("C-11 ca2.ext_id() 2+7 exp 9 got %0d", ca2.ext_id()))
  `CHK(Cn #(Leaf, 2)::ext_stat() === 4, $sformatf("C-12 Cn#(Leaf,2)::ext_stat() N*2 exp 4 got %0d", Cn #(Leaf, 2)::ext_stat()))
  `CHK(Cn #(Leaf, 2)::stat() === 102, $sformatf("C-13 Cn#(Leaf,2)::stat() 100+N exp 102 got %0d", Cn #(Leaf, 2)::stat()))
  `CHK(ca.A_BITS === 7, $sformatf("C-14 ca.A_BITS exp 7 got %0d", ca.A_BITS))

  // C-15..C-30: class-scope typedefs / localparams / enums through ::
  //             (8.25.1) plus super() into the base specialization
  `CHK($bits(ca.w) === 2, $sformatf("C-15 ca.w width N=2 exp 2 got %0d", $bits(ca.w)))
  `CHK($bits(ca_t::a_t) === 7, $sformatf("C-16 $bits(ca_t::a_t) exp 7 got %0d", $bits(ca_t::a_t)))
  `CHK(ca_t::A_BITS === 7, $sformatf("C-17 ca_t::A_BITS exp 7 got %0d", ca_t::A_BITS))
  `CHK(cb_t::A_BITS === 7, $sformatf("C-18 cb_t::A_BITS exp 7 got %0d", cb_t::A_BITS))
  cp = col_pub_t'(2);
  `CHK(cp === 2'd2, $sformatf("C-19 class-scope enum col_pub_t exp 2 got %0d", cp))
  `CHK($bits(cp) === 2, $sformatf("C-20 $bits(col_pub_t) exp 2 got %0d", $bits(cp)))
  `CHK(Cn #(Leaf, 2)::A_BITS === 7, $sformatf("C-21 Cn#(Leaf,2)::A_BITS exp 7 got %0d", Cn #(Leaf, 2)::A_BITS))
  `CHK(ca_t::stat() === 102, $sformatf("C-22 ca_t::stat() via typedef exp 102 got %0d", ca_t::stat()))

  cb = new;
  cc = new;
  `CHK(cb.m === 7, $sformatf("C-23 cb.m exp 7 got %0d", cb.m))
  `CHK(cb.vtag() === 13, $sformatf("C-24 cb.vtag() 10+3 exp 13 got %0d", cb.vtag()))
  `CHK(cb.vtag_super() === 12, $sformatf("C-25 cb.vtag_super() (Cn#(Leaf,2)) exp 12 got %0d", cb.vtag_super()))
  `CHK(cb.tag_super_len() === 2, $sformatf("C-26 cb.tag_super_len() (Cn) exp 2 got %0d", cb.tag_super_len()))
  `CHK(cb.get_super() === 7, $sformatf("C-27 cb.get_super() exp 7 got %0d", cb.get_super()))
  `CHK(cb.shadow_param() === 45, $sformatf("C-28 cb.shadow_param() 3+42 exp 45 got %0d", cb.shadow_param()))
  `CHK(cc.vtag() === 14, $sformatf("C-29 cc.vtag() 10+4 exp 14 got %0d", cc.vtag()))
  `CHK(cc.vtag_super() === 13, $sformatf("C-30 cc.vtag_super() (Cn#(.,3)) exp 13 got %0d", cc.vtag_super()))


  // C-31..C-46: *** PRIMARY BUG FAMILY *** plain handle assignment between
  //             two *different* specializations of the same generic class
  //             that are related by inheritance.  Legal upcast (8.16).
`ifndef _DISABLE_XEZIM_BUG_
  cb = cc;
`else
  cast_rc = $cast(cb, cc);
`endif
  `CHK(cb != null, "C-31 upcast Cn#(Cn#(Cn#(Leaf,2),3),4) -> Cn#(Cn#(Leaf,2),3) gave null")
  `CHK(cb.get() === 7, $sformatf("C-32 cb.get() after upcast exp 7 got %0d", cb.get()))
  `CHK(cb.m === 7, $sformatf("C-33 cb.m after upcast exp 7 got %0d", cb.m))
  `CHK(cb.k === 5, $sformatf("C-34 cb.k after upcast exp 5 got %0d", cb.k))
  `CHK(cb.vtag() === 14, $sformatf("C-35 cb.vtag() virtual through upcast exp 14 got %0d", cb.vtag()))
`ifndef _DISABLE_XEZIM_BUG_
  ca = cc;
`else
  cast_rc = $cast(ca, cc);
`endif
  `CHK(ca != null, "C-36 two-level upcast to Cn#(Leaf,2) gave null")
  `CHK(ca.get() === 7, $sformatf("C-37 ca.get() after 2-level upcast exp 7 got %0d", ca.get()))
  `CHK(ca.vtag() === 14, $sformatf("C-38 ca.vtag() after 2-level upcast exp 14 got %0d", ca.vtag()))
  croot = cc;
  `CHK(croot != null, "C-39 three-level upcast to Leaf gave null")
  `CHK(croot.get() === 7, $sformatf("C-40 croot.get() dispatches Cn::get exp 7 got %0d", croot.get()))

  // handle aliasing across the upcast chain: every Cn level declares its own
  // `m`, so `m` through a base-specialization handle is the base sub-object
  // copy, while a virtual call still dispatches on the dynamic type.
  cc.m = 21;
  `CHK(cc.m === 21, $sformatf("C-41 cc.m (most derived copy) exp 21 got %0d", cc.m))
  `CHK(ca.m === 7, $sformatf("C-42 ca.m stays Cn#(Leaf,2) sub-object exp 7 got %0d", ca.m))
  `CHK(cb.m === 7, $sformatf("C-42b cb.m stays Cn#(.,3) sub-object exp 7 got %0d", cb.m))
  `CHK(croot.get() === 21, $sformatf("C-43 aliased croot.get() virtual exp 21 got %0d", croot.get()))
  cc.m = 7;
  `CHK(ca == croot, "C-44 handle equality base vs derived specialization (8.4)")
  `CHK(ca === croot, "C-45 handle case-equality base vs derived specialization (8.4)")
  `CHK(ca != null, "C-46 handle inequality against null")
  cc.k = 11;
  `CHK(ca.k === 11, $sformatf("C-46b k declared once (Leaf) so aliases exp 11 got %0d", ca.k))
  `CHK(croot.k === 11, $sformatf("C-46c croot.k exp 11 got %0d", croot.k))
  cc.k = 5;

  // C-47..C-60: $cast in every legal/illegal direction (8.16, 6.24.2)
  cn_l2 = null;
  `CHK($cast(cn_l2, cc) == 1, "C-47 $cast downcast Cn#(Cn#(Cn#(Leaf,2),3),4) from a Cn#(Leaf,2) handle must succeed")
  if (cn_l2 != null) begin
    `CHK(cn_l2.get() === 7, $sformatf("C-48 cn_l2.get() after $cast exp 7 got %0d", cn_l2.get()))
    `CHK(cn_l2.vtag() === 14, $sformatf("C-49 cn_l2.vtag() after $cast exp 14 got %0d", cn_l2.vtag()))
  end
  cn_l2 = null;
  `CHK($cast(cn_l2, ca2) == 0, "C-50 $cast onto an object that is really Cn#(Leaf,2) must fail (8.16 case 2)")
  `CHK(cn_l2 == null, "C-51 failed $cast must leave the destination untouched (still null)")
  cn_l1 = null;
  cn_null = null;
  `CHK($cast(cn_l1, cn_null) == 1, "C-52 $cast of the literal null handle must succeed (8.16 case 3)")
  `CHK(cn_l1 == null, "C-53 $cast of null must assign null")
  lf = null;
  `CHK($cast(lf, cn_null) == 1, "C-54 $cast null to a base-specialization handle")
  cn_l3 = null;
  `CHK($cast(cn_l3, cc) == 0, "C-55 $cast between two unrelated specializations of Cn must fail")
  `CHK($cast(cn_l3, ca) == 0, "C-56 $cast Cn#(Leaf,2) object into Cn#(Leaf,3) handle must fail")
`ifndef _DISABLE_XEZIM_BUG_
  gb = d;
`else
  cast_rc = $cast(gb, d);
`endif
  `CHK($cast(cn_l1, gb) == 0, "C-57 $cast of a G#(...) object into a Cn#(...) handle must fail")
`ifndef _DISABLE_XEZIM_BUG_
  cn_l2 = cc;
`else
  cast_rc = $cast(cn_l2, cc);
`endif
  `CHK($cast(cn_l1, cn_l2) == 1, "C-58 $cast upcast direction via $cast must succeed")
`ifndef _DISABLE_XEZIM_BUG_
  `CHK(take_cn(cc) === 7, $sformatf("C-59 polymorphic actual argument of a derived specialization exp 7 got %0d", take_cn(cc)))
`else
  cast_rc = $cast(cn_l1, cc);
  `CHK(take_cn(cn_l1) === 7, $sformatf("C-59 polymorphic actual argument of a derived specialization exp 7 got %0d", take_cn(cn_l1)))
`endif
  g_ret = make_g();
  `CHK(g_ret != null, "C-60 function whose declared return type is the base specialization")
  if (g_ret != null) begin
    `CHK(g_ret.get() === 7, $sformatf("C-60b g_ret.get() exp 7 got %0d", g_ret.get()))
  end


  // C-61..C-72: the same family on the G #(T) extends T chain
`ifndef _DISABLE_XEZIM_BUG_
  gb = d3;
`else
  cast_rc = $cast(gb, d3);
`endif
  `CHK(gb != null, "C-61 upcast G#(G#(G#(P))) -> G#(P) gave null")
  `CHK(gb.get() === 7, $sformatf("C-62 gb.get() after 2-level upcast exp 7 got %0d", gb.get()))
  `CHK(gb.k === 5, $sformatf("C-63 gb.k after upcast exp 5 got %0d", gb.k))
  root_p = d3;
  `CHK(root_p != null, "C-64 upcast G#(G#(G#(P))) -> P gave null")
  `CHK(root_p.get() === 7, $sformatf("C-65 root_p.get() dispatches G::get exp 7 got %0d", root_p.get()))
`ifndef _DISABLE_XEZIM_BUG_
  `CHK(take_g(d3) === 7, $sformatf("C-66 polymorphic actual G#(G#(G#(P))) -> G#(P) formal exp 7 got %0d", take_g(d3)))
  `CHK(take_g(d) === 7, $sformatf("C-67 polymorphic actual G#(G#(P)) -> G#(P) formal exp 7 got %0d", take_g(d)))
  arr_g[0] = d3;
  arr_g[1] = d;
`else
  cast_rc = $cast(gb, d3);
  `CHK(take_g(gb) === 7, $sformatf("C-66 polymorphic actual G#(G#(G#(P))) -> G#(P) formal exp 7 got %0d", take_g(gb)))
  cast_rc = $cast(gb, d);
  `CHK(take_g(gb) === 7, $sformatf("C-67 polymorphic actual G#(G#(P)) -> G#(P) formal exp 7 got %0d", take_g(gb)))
  cast_rc = $cast(gb, d3);
  arr_g[0] = gb;
  cast_rc = $cast(gb, d);
  arr_g[1] = gb;
`endif
  `CHK(arr_g[0].get() === 7, $sformatf("C-68 array element of base specialization exp 7 got %0d", arr_g[0].get()))
  `CHK(arr_g[1].get() === 7, $sformatf("C-69 array element 1 exp 7 got %0d", arr_g[1].get()))
  g_sel = (d3 != null) ? d3 : b;
  `CHK(g_sel != null, "C-70 conditional operator with mixed specialization operands (11.4.11)")
  if (g_sel != null) begin
    `CHK(g_sel.get() === 7, $sformatf("C-71 g_sel.get() exp 7 got %0d", g_sel.get()))
  end
  d2 = d3;
  `CHK(d2 != null, "C-72 upcast G#(G#(G#(P))) -> G#(G#(P)) gave null")

  // C-73..C-82: containers of parameterized-class handles (7.4/7.8/7.10)
  cn_arr[0] = ca;
`ifndef _DISABLE_XEZIM_BUG_
  cn_arr[1] = cc;
`else
  cast_rc = $cast(cn_l1, cc);
  cn_arr[1] = cn_l1;
`endif
  `CHK(cn_arr[0].get() === 7, $sformatf("C-73 fixed-array element exp 7 got %0d", cn_arr[0].get()))
  `CHK(cn_arr[1].get() === 7, $sformatf("C-74 fixed-array element holding a derived specialization exp 7 got %0d", cn_arr[1].get()))
  cn_q.delete();
  cn_q.push_back(ca);
  cn_q.push_back(cc);
  `CHK(cn_q.size() == 2, $sformatf("C-75 queue size exp 2 got %0d", cn_q.size()))
  `CHK(cn_q[0].get() === 7, $sformatf("C-76 queue[0].get() exp 7 got %0d", cn_q[0].get()))
  `CHK(cn_q[1].get() === 7, $sformatf("C-77 queue[1].get() exp 7 got %0d", cn_q[1].get()))
  cn_asa["aa"] = ca;
`ifndef _DISABLE_XEZIM_BUG_
  cn_asa["bb"] = cc;
`else
  cast_rc = $cast(cn_l1, cc);
  cn_asa["bb"] = cn_l1;
`endif
  `CHK(cn_asa.num() == 2, $sformatf("C-78 assoc-array num() exp 2 got %0d", cn_asa.num()))
  `CHK(cn_asa["aa"].get() === 7, $sformatf("C-79 assoc[aa].get() exp 7 got %0d", cn_asa["aa"].get()))
  `CHK(cn_asa["bb"].get() === 7, $sformatf("C-80 assoc[bb].get() exp 7 got %0d", cn_asa["bb"].get()))
  void'(cn_asa.first(ks));
  `CHK(ks == "aa", $sformatf("C-81 assoc.first(ks) exp aa got %s", ks))
  cn_asa.delete("bb");
  `CHK(cn_asa.num() == 1, $sformatf("C-82 assoc after delete exp 1 got %0d", cn_asa.num()))


  // C-83..C-98: static-variable isolation per specialization (6.21) plus
  //             statics inherited from the non-generic root
  cnt_a = ca_t::cnt;
  cnt_b = ca_t::seq;
  fx = new;                                   // fresh Cn #(Leaf, 3) object
  `CHK(cl3_t::cnt === 1, $sformatf("C-83 Cn#(Leaf,3)::cnt exp 1 got %0d", cl3_t::cnt))
  `CHK(fx.seq === 1, $sformatf("C-84 fx.seq (first object of this spec) exp 1 got %0d", fx.seq))
  `CHK(ca_t::cnt === cnt_a, "C-85 creating a Cn#(Leaf,3) object must not touch the Cn#(Leaf,2) static slot")
  `CHK(ca_t::seq === cnt_b, "C-86 ditto for the seq slot")
  `CHK(ca_t::cnt != cl3_t::cnt, "C-87 two specializations of Cn must not share one static slot")
  `CHK(fx.root_hits === Leaf::root_hits, "C-88 root_hits is declared once in the non-generic root, so every specialization must see the same slot")
  seq_a = Leaf::root_hits;
  cd = new;                                   // Cn #(Leaf, 1) == the default
  seq_b = Leaf::root_hits;
  `CHK(seq_b == seq_a + 1, $sformatf("C-89 Leaf::root_hits must advance by exactly one exp %0d got %0d", seq_a + 1, seq_b))
  `CHK(Cn_default_t::cnt === 1, $sformatf("C-90 Cn#(Leaf,1)::cnt exp 1 got %0d", Cn_default_t::cnt))
  `CHK(Cn_default_t::stat() === 101, $sformatf("C-91 Cn#(Leaf,1)::stat() 100+N exp 101 got %0d", Cn_default_t::stat()))
  `CHK(Cn_default_t::ext_stat() === 2, $sformatf("C-92 Cn#(Leaf,1)::ext_stat() N*2 exp 2 got %0d", Cn_default_t::ext_stat()))
  `CHK(Cn_default_t::A_BITS === 7, $sformatf("C-93 Cn#(Leaf,1)::A_BITS exp 7 got %0d", Cn_default_t::A_BITS))
  `CHK(cd.vtag() === 11, $sformatf("C-94 Cn#(Leaf,1).vtag() 10+1 exp 11 got %0d", cd.vtag()))
  `CHK(cd.get() === 7, $sformatf("C-95 Cn#(Leaf,1).get() exp 7 got %0d", cd.get()))
  `CHK(cl3_t::stat() === 103, $sformatf("C-96 Cn#(Leaf,3)::stat() exp 103 got %0d", cl3_t::stat()))
  `CHK(cl3_t::ext_stat() === 6, $sformatf("C-97 Cn#(Leaf,3)::ext_stat() exp 6 got %0d", cl3_t::ext_stat()))
  `CHK(fx.ext_id() === 8, $sformatf("C-98 fx.ext_id() exp 8 got %0d", fx.ext_id()))
  // the implicit super.new() chain must run one Cn::new() per level
  cnt_a = cb_t::cnt;
  cnt_b = ca_t::cnt;
  cb = new;
  `CHK(cb_t::cnt === cnt_a + 1, $sformatf("C-98b the derived specialization constructor must run exp %0d got %0d", cnt_a + 1, cb_t::cnt))
  `CHK(ca_t::cnt === cnt_b + 1, $sformatf("C-98c the implicit super.new() chain must also run the base specialization constructor exp %0d got %0d", cnt_b + 1, ca_t::cnt))

  // C-97..C-104: typedef aliases of the *same* specialization are the same
  //              type (6.18, 8.24)
  ca2b = ca;
  `CHK(ca2b != null, "C-97b assignment between two typedef aliases of the same specialization gave null")
  if (ca2b != null) begin
    `CHK(ca2b.get() === 7, $sformatf("C-98d ca2b.get() exp 7 got %0d", ca2b.get()))
    `CHK(ca2b.vtag() === 14, $sformatf("C-99 ca2b.vtag() exp 14 got %0d", ca2b.vtag()))
  end
  `CHK(ca_t::A_BITS === ca_t2_t::A_BITS, "C-100 identical specialization through two typedef chains shares localparams")
  `CHK($bits(ca_t::a_t) === $bits(ca_t2_t::a_t), "C-101 identical specialization through two typedef chains shares typedefs")
  `CHK(ca_t::stat() === ca_t2_t::stat(), "C-102 identical specialization through two typedef chains shares statics")
  `CHK(ca_t::stat() === Cn #(Leaf, 2)::stat(), "C-103 typedef alias vs direct specialization reference")
  `CHK(ca_t::cnt === Cn #(Leaf, 2)::cnt, "C-104 typedef alias sees the same static variable slot")


  // C-105..C-118: interface class (8.26) + type-parameter-typed property
  im = new;
  `CHK(im.kk === 4, $sformatf("C-105 Impl#(int,4).kk (K in new()) exp 4 got %0d", im.kk))
  `CHK(im.val() === 4, $sformatf("C-106 Impl#(int,4).val() exp 4 got %0d", im.val()))
  `CHK(im.get() === 5, $sformatf("C-107 Impl does not override get(), so Leaf::get() returns k exp 5 got %0d", im.get()))
  `CHK(im.k === 5, $sformatf("C-107b Impl inherits k from Leaf exp 5 got %0d", im.k))
  iv = im;
  `CHK(iv != null, "C-108 assignment of an implementing object to an interface-class handle gave null")
  if (iv != null) begin
    `CHK(iv.val() === 4, $sformatf("C-109 interface-class dispatch exp 4 got %0d", iv.val()))
  end
  im2 = im;
  `CHK(im2 != null, "C-109b assignment between two handles of the same specialization")
  if (im2 != null) begin
    im2.kk = 9;
    `CHK(im.val() === 9, $sformatf("C-109c aliased handle must see the write exp 9 got %0d", im.val()))
    im.kk = 4;
  end
  iv = null;
  `CHK(iv == null, "C-109d null assignment to an interface-class handle")

  h2 = new;
  `CHK(h2.id() === 7, $sformatf("C-110 holder2#(pk::item2).id() via the type-parameter-typed property exp 7 got %0d", h2.id()))
  pkitem = h2.get_o();
  `CHK(pkitem != null, "C-111 upcast of a type-parameter-typed property (item2 -> item) gave null")
  if (pkitem != null) begin
    `CHK(pkitem.id === 7, $sformatf("C-112 pkitem.id exp 7 got %0d", pkitem.id))
  end

  // C-113..C-118: virtual method whose return type is the specialization
  cn_l1 = ca.clone_like();
  `CHK(cn_l1 != null, "C-113 virtual method returning the specialization type gave null")
  if (cn_l1 != null) begin
    `CHK(cn_l1.get() === 7, $sformatf("C-114 clone_like().get() exp 7 got %0d", cn_l1.get()))
    `CHK(cn_l1.vtag() === 14, $sformatf("C-115 clone_like() is virtual, so it must build the dynamic type of *ca* (the 4 one) exp 14 got %0d", cn_l1.vtag()))
  end
  cc_clone = cc.clone_like();
  `CHK(cc_clone != null, "C-116 clone_like() on the 3-level derived specialization gave null")
  if (cc_clone != null) begin
    `CHK(cc_clone.vtag() === 14, $sformatf("C-117 clone_like() keeps the dynamic type exp 14 got %0d", cc_clone.vtag()))
    croot = cc_clone;
    `CHK(croot.get() === 7, $sformatf("C-118 upcast of the cloned object to Leaf exp 7 got %0d", croot.get()))
  end

  // C-119..C-123: generic class declared in a *module* scope -- 8.25: each
  //               instance of the enclosing scope creates a unique generic
  //               class, so the static slots must be per instance.
  cnt_a = hm0.get_hits();
  cnt_b = hm1.get_hits();
  hm_b = hm0.bump();
  `CHK(hm_b === cnt_a + 1, $sformatf("C-119 hm0 static slot must advance exp %0d got %0d", cnt_a + 1, hm_b))
  `CHK(hm1.get_hits() === cnt_b, "C-120 a generic class in another module instance must have its own static slot")
  `CHK(hm0.get_tv() === hm1.get_tv() - 100, "C-121 the value parameter OFF of the enclosing module must be captured per instance")
  hm_a = hm0.bump();
  `CHK(hm_a === hm_b + 1, $sformatf("C-122 repeated construction must keep advancing the same per-instance static slot exp %0d got %0d", hm_b + 1, hm_a))
  `CHK(hm1.get_hits() === cnt_b, $sformatf("C-123 two more constructions inside hm0 must not leak into the hm1 static slot exp %0d got %0d", cnt_b, hm1.get_hits()))

  // C-125: a $unit-scope generic class is one type for the whole system, so
  //        a static written in top must be visible from another module.
  two #(int, byte, 1)::s_cnt = 77;
  `CHK(rm.read_cnt() === 77, $sformatf("C-125 two#(int,byte,1)::s_cnt seen from reader_m exp 77 got %0d", rm.read_cnt()))


  // C-126..C-141: specialization-signature canonicalization.  Two spellings
  //               of the SAME specialization are the same type (8.25,
  //               6.18.9, 6.20.2).  Xezim compares the rendered argument
  //               text and rejects the assignment as "distinct
  //               specializations".
  canon_named_t = new;
  canon_pos_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_pos_t = canon_named_t;
`else
  cast_ok = $cast(canon_pos_t, canon_named_t);
`endif
  `CHK(canon_pos_t != null, "C-126 named vs positional specialization arguments denote the same type")

  canon_partial_t = new;
  canon_partial_full_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_partial_full_t = canon_partial_t;
`else
  cast_ok = $cast(canon_partial_full_t, canon_partial_t);
`endif
  `CHK(canon_partial_full_t != null, "C-127 partial positional argument list vs the full list")

  canon_partial_named_t = new;
  canon_partial_named_full_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_partial_named_full_t = canon_partial_named_t;
`else
  cast_ok = $cast(canon_partial_named_full_t, canon_partial_named_t);
`endif
  `CHK(canon_partial_named_full_t != null, "C-128 partial named argument list vs the full list")

  canon_bare_t = new;
  canon_bare_full_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_bare_full_t = canon_bare_t;
`else
  cast_ok = $cast(canon_bare_full_t, canon_bare_t);
`endif
  `CHK(canon_bare_full_t != null, "C-129 bare C vs C#(defaults)")

  canon_pos_t = new;
  canon_sized_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_sized_t = canon_pos_t;
`else
  cast_ok = $cast(canon_sized_t, canon_pos_t);
`endif
  `CHK(canon_sized_t != null, "C-130 sized literal 2'd2 vs unsized 2")

  canon_pos_t = new;
  canon_sized32_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_sized32_t = canon_pos_t;
`else
  cast_ok = $cast(canon_sized32_t, canon_pos_t);
`endif
  `CHK(canon_sized32_t != null, "C-131 sized literal 32'd2 vs unsized 2")

  canon_pos_t = new;
  canon_bin_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_bin_t = canon_pos_t;
`else
  cast_ok = $cast(canon_bin_t, canon_pos_t);
`endif
  `CHK(canon_bin_t != null, "C-132 binary literal 2'b10 vs decimal 2")

  canon_pos_t = new;
  canon_paren_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_paren_t = canon_pos_t;
`else
  cast_ok = $cast(canon_paren_t, canon_pos_t);
`endif
  `CHK(canon_paren_t != null, "C-133 parenthesized (2) vs 2")

  canon_pos_t = new;
  canon_unary_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_unary_t = canon_pos_t;
`else
  cast_ok = $cast(canon_unary_t, canon_pos_t);
`endif
  `CHK(canon_unary_t != null, "C-134 unary plus +2 vs 2")

  canon_pos_t = new;
  canon_expr_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_expr_t = canon_pos_t;
`else
  cast_ok = $cast(canon_expr_t, canon_pos_t);
`endif
  `CHK(canon_expr_t != null, "C-135 constant expression 1+1 vs 2")

  canon_pkgconst_t = new;
  canon_lit12_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_lit12_t = canon_pkgconst_t;
`else
  cast_ok = $cast(canon_lit12_t, canon_pkgconst_t);
`endif
  `CHK(canon_lit12_t != null, "C-136 package-qualified localparam pk::W12 vs literal 12")

  canon_bits_t = new;
  canon_lit7_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_lit7_t = canon_bits_t;
`else
  cast_ok = $cast(canon_lit7_t, canon_bits_t);
`endif
  `CHK(canon_lit7_t != null, "C-137 $bits(pk::s7_t) vs literal 7")

  canon_pos_t = new;
  canon_alias_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_alias_t = canon_pos_t;
`else
  cast_ok = $cast(canon_alias_t, canon_pos_t);
`endif
  `CHK(canon_alias_t != null, "C-138 package typedef alias pk::s7_alias_t vs pk::s7_t")

  canon_pos_t = new;
  canon_under_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_under_t = canon_pos_t;
`else
  cast_ok = $cast(canon_under_t, canon_pos_t);
`endif
  `CHK(canon_under_t != null, "C-139 typedef pk::s7_t vs its underlying type logic [6:0]")

  canon_nested_t = new;
  canon_inline_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_inline_t = canon_nested_t;
`else
  cast_ok = $cast(canon_inline_t, canon_nested_t);
`endif
  `CHK(canon_inline_t != null, "C-140 typedef-of-specialization ca_t vs the inline specialization Cn#(Leaf,2)")

  canon_imported_t = new;
  canon_pkgqual_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_pkgqual_t = canon_imported_t;
`else
  cast_ok = $cast(canon_pkgqual_t, canon_imported_t);
`endif
  `CHK(canon_pkgqual_t != null, "C-141 imported class name thing vs package-qualified pk3::thing as a type argument")



  // C-142..C-153: $cast whose destination type is a class-scope typedef of
  //               a specialization (8.25.1, 8.16).  Xezim returns 0 even
  //               when the source object IS that specialization.
  ca = new;
  cs_self_t = null;
  `CHK($cast(cs_self_t, ca) == 1, "C-142 $cast to Cn#(Leaf,2)::self_t from a Cn#(Leaf,2) object")
  cs_self2_t = null;
  `CHK($cast(cs_self2_t, ca) == 1, "C-143 $cast to Cn#(Leaf,2)::self2_t (typedef of a typedef)")
  cs_named_t = null;
  `CHK($cast(cs_named_t, ca) == 1, "C-144 $cast to Cn#(Leaf,2)::named_t (named-argument typedef)")
  cs_lp_t = null;
  `CHK($cast(cs_lp_t, ca) == 1, "C-145 $cast to Cn#(Leaf,2)::lp_t (localparam-argument typedef)")
  cs_concrete_t = null;
  `CHK($cast(cs_concrete_t, ca) == 1, "C-146 $cast to Cn#(Leaf,2)::concrete_t (concrete typedef)")
  fx = new;
  cs_f_t = null;
  `CHK($cast(cs_f_t, fx) == 1, "C-147 $cast to Fixed3::f_t from a Fixed3 object (control)")
  cs_inherited_t = null;
  `CHK($cast(cs_inherited_t, fx) == 1, "C-148 $cast to Fixed3::self_t (class-scope typedef inherited from the specialization)")
  cc = new;
  cs_self_t = null;
  `CHK($cast(cs_self_t, cc) == 1, "C-149 $cast to Cn#(Leaf,2)::self_t from a derived specialization")
  cb = new;
  cs_self_t = null;
  `CHK($cast(cs_self_t, cb) == 1, "C-150 $cast to Cn#(Leaf,2)::self_t from the 1-level derived specialization")
  cn_l3 = new;
  cs_self_t = null;
  `CHK($cast(cs_self_t, cn_l3) == 0, "C-151 $cast to Cn#(Leaf,2)::self_t from a sibling specialization must fail")
  lf = new;
  cs_self_t = null;
  `CHK($cast(cs_self_t, lf) == 0, "C-152 $cast to Cn#(Leaf,2)::self_t from a Leaf object must fail")
  cs_self_t = null;
  `CHK($cast(cs_self_t, null) == 1, "C-153 $cast null to Cn#(Leaf,2)::self_t must succeed")

  // C-154..C-163: $cast in the upcast direction between related
  //               specializations (8.16 case 1) and the sibling case
  //               (8.16 case 2).  Xezim returns 0 for the legal upcast and
  //               1 for the illegal sibling cast.
  cb = new;
  cn_l1 = null;
  `CHK($cast(cn_l1, cb) == 1, "C-154 $cast Cn#(Cn#(Leaf,2),3) -> Cn#(Leaf,2) must succeed")
  cc = new;
  cn_l1 = null;
  `CHK($cast(cn_l1, cc) == 1, "C-155 $cast Cn#(Cn#(Cn#(Leaf,2),3),4) -> Cn#(Leaf,2) must succeed")
  cn_l2 = null;
  `CHK($cast(cn_l2, cc) == 1, "C-156 $cast Cn#(Cn#(Cn#(Leaf,2),3),4) -> Cn#(Cn#(Leaf,2),3) must succeed")
  croot = null;
  `CHK($cast(croot, cb) == 1, "C-157 $cast Cn#(Cn#(Leaf,2),3) -> Leaf must succeed")
  croot = null;
  `CHK($cast(croot, cc) == 1, "C-158 $cast Cn#(Cn#(Cn#(Leaf,2),3),4) -> Leaf must succeed")
  cn_l3 = null;
  `CHK($cast(cn_l3, cb) == 0, "C-159 $cast Cn#(Cn#(Leaf,2),3) -> Cn#(Leaf,3) (sibling) must fail")
  cn_l3 = null;
  `CHK($cast(cn_l3, cc) == 0, "C-160 $cast Cn#(Cn#(Cn#(Leaf,2),3),4) -> Cn#(Leaf,3) (sibling) must fail")
  cn_l1 = null;
  `CHK($cast(cn_l1, ca) == 1, "C-161 $cast Cn#(Leaf,2) -> Cn#(Leaf,2) (same type) must succeed")
  cn_l1 = null;
  `CHK($cast(cn_l1, lf) == 0, "C-162 $cast Leaf -> Cn#(Leaf,2) (downcast of a Leaf object) must fail")
  cn_l1 = null;
  `CHK($cast(cn_l1, null) == 1, "C-163 $cast null -> Cn#(Leaf,2) must succeed")


  // C-164..C-168: $cast whose destination is a class member declared with
  //               the class's own type parameter (8.25, 8.16).
  hh = new;
  ca = new;
  `CHK(hh.do_cast(ca) == 1, "C-164 $cast into a T-typed member from the specialization T")
  cb = new;
  `CHK(hh.do_cast(cb) == 1, "C-165 $cast into a T-typed member from a specialization derived from T")
  cn_l3 = new;
  `CHK(hh.do_cast(cn_l3) == 0, "C-165b $cast into a T-typed member from a sibling specialization must fail")
  cc = new;
  `CHK(hh.do_cast(cc) == 1, "C-166 $cast into a T-typed member from a specialization derived from T")
  lf = new;
  `CHK(hh.do_cast(lf) == 0, "C-167 $cast into a T-typed member from a Leaf object must fail")
  `CHK(hh.do_cast(null) == 1, "C-168 $cast null into a T-typed member must succeed")

  // C-169..C-176: the primary defect at further syntactic positions --
  //                function return, function actual, array element, queue
  //                element, associative-array element, struct member,
  //                conditional operator, and the 2-level chain.
  cb = new;
`ifndef _DISABLE_XEZIM_BUG_
  cn_l1 = cb;
`else
  cast_ok = $cast(cn_l1, cb);
`endif
  `CHK(cn_l1 != null, "C-169 direct upcast Cn#(Cn#(Leaf,2),3) -> Cn#(Leaf,2)")
  if (cn_l1 != null) begin
    `CHK(cn_l1.get() === 7, $sformatf("C-169b cn_l1.get() exp 7 got %0d", cn_l1.get()))
  end
`ifndef _DISABLE_XEZIM_BUG_
  croot = cb;
`else
  cast_ok = $cast(croot, cb);
`endif
  `CHK(croot != null, "C-170 direct upcast Cn#(Cn#(Leaf,2),3) -> Leaf")
`ifndef _DISABLE_XEZIM_BUG_
  cn_arr[1] = cb;
`else
  cast_ok = $cast(cn_l1, cb);
  cn_arr[1] = cn_l1;
`endif
  `CHK(cn_arr[1] != null, "C-171 fixed-array element holding the 1-level derived specialization")
  if (cn_arr[1] != null) begin
    `CHK(cn_arr[1].get() === 7, $sformatf("C-171b cn_arr[1].get() exp 7 got %0d", cn_arr[1].get()))
  end
  cn_q.delete();
  cn_q.push_back(cb);
  `CHK(cn_q.size() == 1, $sformatf("C-172 queue size exp 1 got %0d", cn_q.size()))
  if (cn_q.size() == 1 && cn_q[0] != null) begin
    `CHK(cn_q[0].get() === 7, $sformatf("C-172b cn_q[0].get() exp 7 got %0d", cn_q[0].get()))
  end
`ifndef _DISABLE_XEZIM_BUG_
  cn_asa["cc"] = cb;
`else
  cast_ok = $cast(cn_l1, cb);
  cn_asa["cc"] = cn_l1;
`endif
  `CHK(cn_asa["cc"] != null, "C-173 associative-array element holding the 1-level derived specialization")
  if (cn_asa.exists("cc") && cn_asa["cc"] != null) begin
    `CHK(cn_asa["cc"].get() === 7, $sformatf("C-173b cn_asa[cc].get() exp 7 got %0d", cn_asa["cc"].get()))
  end
`ifndef _DISABLE_XEZIM_BUG_
  ch.h = cb;
`else
  cast_ok = $cast(cn_l1, cb);
  ch.h = cn_l1;
`endif
  `CHK(ch.h != null, "C-174 struct member holding the 1-level derived specialization")
  if (ch.h != null) begin
    `CHK(ch.h.get() === 7, $sformatf("C-174b ch.h.get() exp 7 got %0d", ch.h.get()))
  end
`ifndef _DISABLE_XEZIM_BUG_
  cn_l1 = (cb != null) ? cb : ca;
`else
  cast_ok = $cast(cn_l1, cb);
`endif
  `CHK(cn_l1 != null, "C-175 conditional operator with a derived specialization operand")
  if (cn_l1 != null) begin
    `CHK(cn_l1.get() === 7, $sformatf("C-175b cn_l1.get() exp 7 got %0d", cn_l1.get()))
  end
  cn_l1 = mk_cn2();
  `CHK(cn_l1 != null, "C-176 function whose declared return type is the base specialization, returning the 1-level derived one")
  if (cn_l1 != null) begin
    `CHK(cn_l1.get() === 7, $sformatf("C-176b mk_cn2().get() exp 7 got %0d", cn_l1.get()))
  end


  // C-177..C-205: further cousins of the same defect, on infrastructure
  //               unique to this file (Fixed2/pk4/MBox/canonicalization
  //               spellings not exercised above).
  // default-argument canonicalization: Cn_default_t (defaults T=Leaf,N=1)
  // vs the explicitly written Cn #(Leaf, 1)
  cd2 = null;
`ifndef _DISABLE_XEZIM_BUG_
  cd2 = cd;
`else
  cast_ok = $cast(cd2, cd);
`endif
  `CHK(cd2 != null, "C-177 typedef-of-defaults vs explicit Cn#(Leaf,1) denote the same type")
  if (cd2 != null) begin
    `CHK(cd2.vtag() === 11, $sformatf("C-178 cd2.vtag() exp 11 got %0d", cd2.vtag()))
  end

  // plain upcast of a specialization handle to the non-generic root
`ifndef _DISABLE_XEZIM_BUG_
  lf = ca;
`else
  cast_ok = $cast(lf, ca);
`endif
  `CHK(lf != null, "C-179 upcast Cn#(Leaf,2) -> Leaf gave null")
  if (lf != null) begin
    `CHK(lf.get() === 7, $sformatf("C-180 lf.get() exp 7 got %0d", lf.get()))
    `CHK(lf.vtag() === 12, $sformatf("C-181 lf.vtag() virtual through the root handle exp 12 got %0d", lf.vtag()))
  end

  // dynamic array of specialization handles
  cn_dyn = new[2];
  cn_dyn[0] = ca;
`ifndef _DISABLE_XEZIM_BUG_
  cn_dyn[1] = cc;
`else
  cast_ok = $cast(cn_l1, cc);
  cn_dyn[1] = cn_l1;
`endif
  `CHK(cn_dyn[0].get() === 7, $sformatf("C-182 dyn-array[0].get() exp 7 got %0d", cn_dyn[0].get()))
  `CHK(cn_dyn[1].get() === 7, $sformatf("C-183 dyn-array[1].get() exp 7 got %0d", cn_dyn[1].get()))

  // formal argument declared with a class-scope typedef of the
  // specialization (8.25.1)
  `CHK(take_self(ca) === 7, $sformatf("C-184 class-scope-typedef formal exp 7 got %0d", take_self(ca)))

  // three more canonicalization spellings
  canon_named_t = new;
  canon_reord_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_reord_t = canon_named_t;
`else
  cast_ok = $cast(canon_reord_t, canon_named_t);
`endif
  `CHK(canon_reord_t != null, "C-185 named arguments written in a different order denote the same type")
  canon_elide_full_t = new;
  canon_elide_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_elide_t = canon_elide_full_t;
`else
  cast_ok = $cast(canon_elide_t, canon_elide_full_t);
`endif
  `CHK(canon_elide_t != null, "C-186 named argument list eliding the middle (defaulted) argument")
  canon_pos_t = new;
  canon_lpw_t = null;
`ifndef _DISABLE_XEZIM_BUG_
  canon_lpw_t = canon_pos_t;
`else
  cast_ok = $cast(canon_lpw_t, canon_pos_t);
`endif
  `CHK(canon_lpw_t != null, "C-187 module localparam LW vs literal 2 as a value argument")


  // a class that extends a specialization through a *typedef* of it
  // (Fixed2 extends u_ca_t = Cn#(Leaf,2)); super. must resolve into the
  // Cn#(Leaf,2) level (8.15, 8.25)
  f2 = new;
  `CHK(f2.vtag() === 12, $sformatf("C-188 Fixed2.vtag() inherited from Cn#(Leaf,2) exp 12 got %0d", f2.vtag()))
  `CHK(f2.sup_vtag() === 12, $sformatf("C-189 super.vtag() through the typedef base exp 12 got %0d", f2.sup_vtag()))
  `CHK(f2.sup_get() === 7, $sformatf("C-190 super.get() through the typedef base exp 7 got %0d", f2.sup_get()))
  `CHK(f2.ext_id() === f2.id + 7, $sformatf("C-191 extern method inherited through the typedef base exp %0d got %0d", f2.id + 7, f2.ext_id()))
  `CHK(Fixed2::stat() === 102, $sformatf("C-192 Fixed2::stat() exp 102 got %0d", Fixed2::stat()))
  `CHK(Fixed2::ext_stat() === 4, $sformatf("C-193 Fixed2::ext_stat() exp 4 got %0d", Fixed2::ext_stat()))
  `CHK(Fixed2::A_BITS === 7, $sformatf("C-194 Fixed2::A_BITS exp 7 got %0d", Fixed2::A_BITS))
`ifndef _DISABLE_XEZIM_BUG_
  ca = f2;
`else
  cast_ok = $cast(ca, f2);
`endif
  `CHK(ca != null, "C-195 upcast Fixed2 -> Cn#(Leaf,2) through the typedef base gave null")
  if (ca != null) begin
    `CHK(ca.get() === 7, $sformatf("C-196 ca.get() after Fixed2 upcast exp 7 got %0d", ca.get()))
    `CHK(ca.vtag() === 12, $sformatf("C-197 ca.vtag() after Fixed2 upcast exp 12 got %0d", ca.vtag()))
  end
`ifndef _DISABLE_XEZIM_BUG_
  croot = f2;
`else
  cast_ok = $cast(croot, f2);
`endif
  `CHK(croot != null, "C-198 upcast Fixed2 -> Leaf gave null")
  if (croot != null) begin
    `CHK(croot.get() === 7, $sformatf("C-199 croot.get() after Fixed2 upcast exp 7 got %0d", croot.get()))
  end

  // statics of a generic class declared in a package, reached through a
  // package-scope typedef of the specialization and a typedef of that
  // typedef (6.21, 8.25)
  pbb  = new;
  pbb2 = new;
  pbb3 = new;
  `CHK(pk4::box #(byte)::made === 3, $sformatf("C-200 all three spellings of pk4::box#(byte) must share one static slot exp 3 got %0d", pk4::box #(byte)::made))
  `CHK(pk4::box #(int)::made === 0, $sformatf("C-201 pk4::box#(int) must have its own static slot exp 0 got %0d", pk4::box #(int)::made))
  pbb2 = pbb;
  `CHK(pbb2 != null, "C-202 assignment between a package typedef of the specialization and the inline spelling")

  // module-scope (non-generic) class with a specialization-typed property
  mb = new;
  mb.p = ca;
  `CHK(mb.pg() === 7, $sformatf("C-203 MBox.pg() through the specialization-typed property exp 7 got %0d", mb.pg()))
`ifndef _DISABLE_XEZIM_BUG_
  mb.p = cc;
`else
  cast_ok = $cast(cn_l1, cc);
  mb.p = cn_l1;
`endif
  `CHK(mb.pg() === 7, $sformatf("C-204 MBox property holding the derived specialization exp 7 got %0d", mb.pg()))

  // $cast to an interface-class handle (8.26, 8.16)
  ivv = null;
  `CHK($cast(ivv, im) == 1, "C-205 $cast of an implementing specialization object to the interface-class handle")

  `PASSFAIL
  $finish;
  end
endmodule
