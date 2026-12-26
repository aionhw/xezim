// IEEE 1800-2023 §35.5.6.1, §7.2: an array member of a struct that a class
// property, an array element or a queue holds is an open-array actual.
module top;
  import "DPI-C" function int oa_struct_total(input int a[]);
  import "DPI-C" function int oa_struct_corner(input int a[][]);
  import "DPI-C" function void oa_struct_fill(output int a[]);
  typedef struct {int a[3]; int d[]; int m[2][3]; int n[2:1];} s_t;
  class C; s_t st; s_t arr[2]; function int own(); return oa_struct_total(st.a); endfunction endclass
  C c = new; s_t q[$], sa[2]; int bad = 0;
  function void check(string what, int got, int want);
    if (got != want) begin bad++; $display("FAIL %s: %0d, not %0d", what, got, want); end
  endfunction
  initial begin
    c.st.a = '{3, 3, 3}; c.st.d = '{1, 2, 3, 4}; c.st.m = '{'{1, 2, 3}, '{4, 5, 6}}; c.st.n = '{7, 8};
    c.arr[1].a = '{1, 1, 5}; sa[1].a = '{2, 2, 2}; q.push_back(sa[1]);
    check("property", oa_struct_total(c.st.a), 309);
    check("method", c.own(), 309);
    check("dynamic", oa_struct_total(c.st.d), 410);
    check("descending", oa_struct_total(c.st.n), 215);
    check("two dimensions", oa_struct_corner(c.st.m), 623);
    check("property element", oa_struct_total(c.arr[1].a), 307);
    check("array element", oa_struct_total(sa[1].a), 306);
    check("queue element", oa_struct_total(q[0].a), 306);
    oa_struct_fill(c.st.d);
    check("dynamic output", oa_struct_total(c.st.d), 446);
    oa_struct_fill(c.st.a);
    check("output", c.st.a[0] * 10000 + c.st.a[1] * 100 + c.st.a[2], 101112);
    oa_struct_fill(sa[0].a);
    check("output element", sa[0].a[0] * 10000 + sa[0].a[1] * 100 + sa[0].a[2], 101112);
    $display("%s", bad == 0 ? "TEST_PASS" : "TEST_FAIL");
  end
endmodule
