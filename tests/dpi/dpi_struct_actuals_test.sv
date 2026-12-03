// IEEE 1800-2023 35.5.6, 35.6.1, 35.6.2, H.7.8 (#1688): an unpacked-struct
// DPI formal takes every form of actual: an element of an unpacked, dynamic,
// queue or 2-D array, a member of an element, a pattern, a struct-returning
// call, a conditional, a class property, a package or generate variable.
// An output or inout formal is copied back to the selected element. Each
// copy evaluates the actual's selectors once; the copy-out is an assignment
// after the call returns, so it evaluates them again. Expected values are
// the reference simulator's except where noted.
package dsa_pkg;
  typedef struct { real r; shortreal sr; int k; } rec_t;
  rec_t ps;
endpackage
module dpi_struct_actuals;
  import dsa_pkg::rec_t;
  typedef struct { rec_t inner; real scale; } outer_t;
  typedef struct { rec_t recs[2]; int tag; } holder_t;
  import "DPI-C" function real dsa_read(input rec_t p);
  import "DPI-C" function void dsa_inout(inout rec_t p);
  import "DPI-C" function void dsa_out(output rec_t p);
  import "DPI-C" function real dsa_sum2(input rec_t a[2]);
  import "DPI-C" function void dsa_inc2(inout rec_t a[2]);
  import "DPI-C" function int dsa_holder(input holder_t h);
  import "DPI-C" function void dsa_holder_io(inout holder_t h);
  import "DPI-C" context function void dsa_inout_ctx(inout rec_t p);
  export "DPI-C" function sv_clear_j;
  class C;
    rec_t rec;
    rec_t arr[2];
    function real rd(); return dsa_read(rec); endfunction
    function real rd_arr(int i); return dsa_read(arr[i]); endfunction
    function void io_arr(int i); dsa_inout(arr[i]); endfunction
    function real rd_lit(); return dsa_read('{r: 1.0, sr: 1.0, k: 1}); endfunction
  endclass
  for (genvar g = 0; g < 2; g++) begin : gen
    rec_t rec;
    initial rec = '{r: 1.0, sr: 0.5, k: 10 + g};
  end
  int f = 0;
  `define CK(e, m) if (!(e)) begin f++; $display("FAIL %s", m); end
  rec_t s_arr[2], s_a2[2][2], d[], q[$], s0, s1;
  outer_t o_arr[2];
  holder_t h, ha[2];
  int i, j, calls;
  logic c;
  C obj;
  function void sv_clear_j(); j = 0; endfunction
  function automatic rec_t make_rec(real r);
    rec_t t; t.r = r; t.sr = 1.0; t.k = 2; return t;
  endfunction
  function automatic outer_t make_outer(int v);
    outer_t o; o.inner = '{r: 0.5, sr: 0.25, k: v}; o.scale = 3.0; return o;
  endfunction
  function automatic int idx(); calls++; return 1; endfunction
  task automatic local_task();
    rec_t la[2];
    int k = 1;
    la[1] = '{r: 1.0, sr: 1.0, k: 1};
    `CK(dsa_read(la[k]) == 3.0, "automatic array element")
    dsa_inout(la[k]);
    `CK(la[1].r == 2.5 && la[1].sr == 1.5 && la[1].k == 11, "automatic array element inout")
  endtask

  initial begin
    #1;
    s_arr[0] = '{r: 1.0, sr: 1.0, k: 1};
    s_arr[1] = '{r: 4.5, sr: 2.5, k: 5};
    s0 = '{r: 1.0, sr: 0.5, k: 1};
    s1 = '{r: 2.0, sr: 0.5, k: 2};
    i = 1;
    `CK(dsa_read(s_arr[i]) == 12.0, "array element")
    `CK(dsa_read(rec_t'{r: 2.5, sr: 3.0, k: 5}) == 10.5, "typed pattern")
    `CK(dsa_read('{r: 2.5, sr: 3.0, k: 5}) == 10.5, "pattern")
    `CK(dsa_read('{default: 0}) == 0.0, "default pattern")
    `CK(dsa_read(make_rec(3.5)) == 6.5, "call")
    `CK(dsa_read(make_outer(7).inner) == 7.75, "member of a call")
    c = 1;
    `CK(dsa_read(c ? s0 : s1) == 2.5, "conditional")
    c = 0;
    `CK(dsa_read(c ? s_arr[1] : s_arr[0]) == 3.0, "conditional of elements")
    c = 1'bx;
    `CK(dsa_read(c ? s0 : s0) == 2.5, "ambiguous conditional, equal")
    // 11.4.11: differing unpacked structs give the type's default as a
    // whole (the reference simulator merges them member by member, 0.5).
    `CK(dsa_read(c ? s0 : s1) == 0.0, "ambiguous conditional, differing")
    `CK(dsa_read(c ? rec_t'{r: 1.0, sr: 1.0, k: 1} : rec_t'{r: 1.0, sr: 1.0, k: 1}) == 3.0,
        "ambiguous conditional of typed patterns")
    `CK(dsa_read(c ? $root.dpi_struct_actuals.gen[1].rec : $root.dpi_struct_actuals.gen[1].rec) == 12.5,
        "ambiguous conditional of generate paths")
    `CK(dsa_read(c ? make_outer(2).inner : make_outer(2).inner) == 2.75,
        "ambiguous conditional of call members")
    d = new[3]; d[2] = '{r: 0.25, sr: 0.25, k: 3};
    `CK(dsa_read(d[2]) == 3.5, "dynamic array element")
    q.push_back('{r: 0.5, sr: 0.5, k: 4}); q.push_back('{r: 0.5, sr: 0.5, k: 6});
    `CK(dsa_read(q[i]) == 7.0, "queue element")
    `CK(dsa_read(q[$]) == 7.0 && dsa_read(q[$-1]) == 5.0, "queue element at $")
    s_a2[1][0] = '{r: 1.0, sr: 1.0, k: 9};
    `CK(dsa_read(s_a2[1][0]) == 11.0, "2-D element")
    o_arr[1].inner = '{r: 2.0, sr: 2.0, k: 2};
    `CK(dsa_read(o_arr[i].inner) == 6.0, "member of an element")
    h.recs[1] = '{r: 3.0, sr: 3.0, k: 3};
    `CK(dsa_read(h.recs[i]) == 9.0, "element of a member")
    `CK(dsa_read($root.dpi_struct_actuals.gen[1].rec) == 12.5, "generate path")
    dsa_pkg::ps = '{r: 2.0, sr: 2.0, k: 2};
    `CK(dsa_read(dsa_pkg::ps) == 6.0, "package variable")

    dsa_inout(s_arr[i]);
    `CK(s_arr[1].r == 6.0 && s_arr[1].sr == 3.0 && s_arr[1].k == 15, "inout element")
    calls = 0;
    dsa_inout(s_arr[idx()]);
    `CK(s_arr[1].r == 7.5 && s_arr[1].sr == 3.5 && s_arr[1].k == 25 && calls == 2,
        "inout element, selector once per copy")
    s_arr[0].k = 1; j = 1;
    dsa_inout_ctx(s_arr[j]);
    `CK(s_arr[1].k == 25 && s_arr[0].k == 125 && s_arr[0].r == 7.5, "copy-out selects after the call")
    dsa_out(s_arr[0]);
    `CK(s_arr[0].r == 7.25 && s_arr[0].sr == 0.75 && s_arr[0].k == 42, "output element")
    dsa_inout(d[2]);
    `CK(d[2].r == 1.75 && d[2].sr == 0.75 && d[2].k == 13, "inout dynamic array element")
    dsa_inout(q[$]);
    `CK(q[1].r == 2.0 && q[1].sr == 1.0 && q[1].k == 16, "inout queue element at $")
    dsa_inout(s_a2[1][0]);
    `CK(s_a2[1][0].r == 2.5 && s_a2[1][0].sr == 1.5 && s_a2[1][0].k == 19, "inout 2-D element")
    dsa_inout(o_arr[i].inner);
    `CK(o_arr[1].inner.r == 3.5 && o_arr[1].inner.sr == 2.5 && o_arr[1].inner.k == 12,
        "inout member of an element")
    dsa_out(h.recs[i]);
    `CK(h.recs[1].r == 7.25 && h.recs[1].sr == 0.75 && h.recs[1].k == 42, "output element of a member")
    dsa_inout(dsa_pkg::ps);
    `CK(dsa_pkg::ps.r == 3.5 && dsa_pkg::ps.sr == 2.5 && dsa_pkg::ps.k == 12, "inout package variable")
    dsa_inout(gen[0].rec);
    `CK(gen[0].rec.r == 2.5 && gen[0].rec.sr == 1.0 && gen[0].rec.k == 20, "inout generate variable")
    local_task();

    obj = new; obj.rec = '{r: 1.0, sr: 1.0, k: 1}; obj.arr[1] = '{r: 2.0, sr: 2.0, k: 2};
    `CK(obj.rd() == 3.0, "class property in a method")
    `CK(obj.rd_arr(1) == 6.0, "class array element in a method")
    obj.io_arr(1);
    `CK(obj.arr[1].r == 3.5 && obj.arr[1].sr == 2.5 && obj.arr[1].k == 12, "class array element inout")
    `CK(obj.rd_lit() == 3.0, "pattern in a method")
    `CK(dsa_read(obj.rec) == 3.0, "class property")
    dsa_inout(obj.arr[0]);
    `CK(obj.arr[0].r == 1.5 && obj.arr[0].sr == 0.5 && obj.arr[0].k == 10, "class array element inout")

    s_arr[0] = '{r: 1.0, sr: 1.0, k: 1}; s_arr[1] = '{r: 2.0, sr: 2.0, k: 2};
    `CK(dsa_sum2(s_arr) == 306.0, "struct array formal")
    `CK(dsa_sum2('{'{r: 1.0, sr: 1.0, k: 1}, '{r: 2.0, sr: 2.0, k: 2}}) == 306.0,
        "struct array formal, pattern")
    s_a2[1][0] = '{r: 1.0, sr: 1.0, k: 1}; s_a2[1][1] = '{r: 2.0, sr: 2.0, k: 2};
    `CK(dsa_sum2(s_a2[i]) == 306.0, "struct array formal, row")
    dsa_inc2(s_a2[i]);
    `CK(s_a2[1][0].k == 2 && s_a2[1][1].k == 4, "struct array formal, row inout")
    h.recs[0].k = 1; h.recs[1].k = 2; h.tag = 3;
    `CK(dsa_holder(h) == 123, "struct with a struct array member")
    ha[1] = h;
    `CK(dsa_holder(ha[i]) == 123, "element, struct with a struct array member")
    dsa_holder_io(ha[i]);
    `CK(ha[1].recs[1].k == 7 && ha[1].tag == 4, "element inout, struct with a struct array member")

    if (f == 0) $display("TEST_PASS"); else $display("TEST_FAIL count=%0d", f);
    $finish;
  end
endmodule
