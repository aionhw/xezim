// §8.14: which copy of a redeclared collection each way of naming it reaches.
// The base's copy always holds 5s, the derived one 7s.
class big_dummy; int z; endclass
class item; int id; function new(int i); id = i; endfunction endclass

class base_c;
  int       q[$];
  int       aa[string];
  int       fa[3];
  int       da[];
  int       nd[2][2];
  int       aq[string][$];
  int       qq[$][$];
  item      hq[$];
  item      ha[string];
  string    sq[$];
  int       iq[$] = '{5, 5, 5};
  int       ia[string] = '{"x": 5};
  int       ifa[2] = '{5, 5};
  int       only_base[$];
  function void fill();
    item t = new(5);
    q.push_back(5); aa["b"] = 5; foreach (fa[i]) fa[i] = 5; da = new[2]; da[1] = 5;
    nd[1][1] = 5; aq["b"].push_back(5); qq.push_back('{5, 5}); hq.push_back(t); ha["b"] = t;
    sq.push_back("base"); only_base.push_back(5);
  endfunction
  function int each(); each = 0; foreach (q[i]) each += q[i]; foreach (aa[k]) each += aa[k]; endfunction
  function int this_q(); return this.q.size() * 10 + this.q[0]; endfunction
  function int sum(); return q.sum(); endfunction
  function int find5(); int r[$]; r = q.find(x) with (x == 5); return r.size(); endfunction
  function void set_whole(); q = '{5, 5, 5, 5}; endfunction
  function int pop(); return q.pop_front(); endfunction
  function int hid(); return hq[0].id * 100 + ha["b"].id; endfunction
  function string s0(); return sq[0]; endfunction
  function int nest(); return aq["b"].size() * 100 + qq[0].size() * 10 + nd[1][1]; endfunction
  function int first_key(); string k; if (aa.first(k)) return k == "b" ? 5 : -1; return -2; endfunction
endclass

class mid_c extends base_c;
  // Declares none of them: its methods see base_c's.
  function int mid_q(); return q.size() * 10 + q[0]; endfunction
endclass

class derv_c extends mid_c;
  int       aa[$];
  int       q[string];
  int       fa[$];
  int       da[string];
  int       nd[$];
  int       aq[$];
  int       qq[string];
  big_dummy hq[string];
  item      ha[$];
  int       sq[$];
  int       iq[string] = '{"y": 7};
  int       ia[$] = '{7, 7};
  int       ifa[$] = '{7, 7, 7};
  function void dfill();
    item t = new(7);
    q["d"] = 7; aa.push_back(7); fa.push_back(7); da["d"] = 7; nd.push_back(7);
    aq.push_back(7); qq["d"] = 7; ha.push_back(t); sq.push_back(7);
  endfunction
  function int super_q(); return super.q.size() * 10 + super.q[0]; endfunction
  function int super_aa(); return super.aa["b"]; endfunction
  function void super_push(); super.q.push_back(5); endfunction
  function int own(); return q.num() * 1000 + q["d"] * 100 + aa.size() * 10 + aa[0]; endfunction
  function int deach(); deach = 0; foreach (q[k]) deach += q[k]; foreach (aa[i]) deach += aa[i]; endfunction
  function int dhid(); return ha[0].id; endfunction
endclass


class holder; base_c b; derv_c d; base_c bq[$]; endclass

module top;
  int errs = 0;
  `define CK(N, GOT, WANT) begin if ((GOT) !== (WANT)) begin errs++; \
    $display("FAIL %s got %0d want %0d", N, GOT, WANT); end else $display("PASS %s", N); end
  function automatic int qsum(ref int a[$]); qsum = 0; foreach (a[i]) qsum += a[i]; endfunction
  function automatic int qsumv(int a[$]); qsumv = 0; foreach (a[i]) qsumv += a[i]; endfunction
  function automatic int asum(ref int a[string]); asum = 0; foreach (a[k]) asum += a[k]; endfunction
  derv_c d; base_c b, bc, pure_b; holder h; string s; int lq[$]; int n;
  initial begin
    d = new; b = d;
    `CK("init base queue", b.iq.size() * 10 + b.iq[2], 35)
    `CK("init base assoc", b.ia["x"], 5)
    `CK("init base fixed", b.ifa[1], 5)
    `CK("init derived assoc", d.iq["y"], 7)
    `CK("init derived queue", d.ia.size() * 10 + d.ia[1], 27)
    `CK("init derived queue over fixed", d.ifa.size() * 10 + d.ifa[2], 37)
    d.fill(); d.dfill();
    `CK("own", d.own(), 1717)
    `CK("foreach base", d.each(), 10)
    `CK("foreach derived", d.deach(), 14)
    `CK("this.q", d.this_q(), 15)
    `CK("mid class", d.mid_q(), 15)
    `CK("super queue", d.super_q(), 15)
    `CK("super assoc", d.super_aa(), 5)
    `CK("base handle queue", b.q.size() * 10 + b.q[0], 15)
    `CK("base handle assoc", b.aa["b"], 5)
    `CK("base handle fixed", b.fa[2], 5)
    `CK("base handle dyn", b.da.size() * 10 + b.da[1], 25)
    `CK("base handle nd", b.nd[1][1], 5)
    `CK("base handle assoc of queue", b.aq["b"][0], 5)
    `CK("base handle queue of queue", b.qq[0][1], 5)
    `CK("derived handle assoc", d.q["d"], 7)
    `CK("derived handle queue", d.aa[0], 7)
    `CK("derived handle fixed name", d.fa.size() * 10 + d.fa[0], 17)
    `CK("handle elements", d.hid(), 505)
    `CK("derived handle elements", d.dhid(), 7)
    `CK("base handle to handle element", b.hq[0].id, 5)
    `CK("base handle to handle assoc element", b.ha["b"].id, 5)
    s = d.s0(); `CK("string queue", s == "base", 1'b1)
    `CK("nested", d.nest(), 125)
    `CK("first", d.first_key(), 5)
    `CK("sum", d.sum(), 5)
    `CK("find", d.find5(), 1)
    b.q.push_back(5); `CK("push through base handle", d.this_q(), 25)
    d.super_push(); `CK("push through super", d.this_q(), 35)
    b.aa["c"] = 5; `CK("write through base handle", d.each(), 25)
    n = 0; foreach (b.q[i]) n += b.q[i]; `CK("foreach base handle", n, 15)
    n = 0; foreach (b.aa[k]) n += b.aa[k]; `CK("foreach base handle assoc", n, 10)
    n = 0; foreach (d.q[k]) n += d.q[k]; `CK("foreach derived handle", n, 7)
    `CK("ref actual", qsum(b.q), 15)
    `CK("value actual", qsumv(b.q), 15)
    `CK("derived ref actual", asum(d.q), 7)
    `CK("base assoc ref actual", asum(b.aa), 10)
    lq = b.q; `CK("copy out", lq.size() * 10 + lq[2], 35)
    lq = '{5, 5}; b.q = lq; `CK("copy in", d.this_q(), 25)
    d.set_whole(); `CK("whole assign", b.q.size(), 4)
    n = d.pop(); `CK("pop", n * 10 + b.q.size(), 53)
    s = $sformatf("%p", b.q); `CK("%p base", s == "'{5, 5, 5}", 1'b1)
    h = new; h.b = d; h.d = d; h.bq.push_back(d);
    `CK("chain", h.b.q.size() * 10 + h.b.q[0], 35)
    `CK("chain derived", h.d.q["d"], 7)
    `CK("chain through element", h.bq[0].q.size() * 10 + h.bq[0].q[0], 35)
    bc = new b; bc.q.push_back(5);
    `CK("shallow copy", bc.q.size() * 10 + b.q.size(), 43)
    bc.aa["z"] = 5;
    `CK("shallow copy assoc", bc.aa.num() * 10 + b.aa.num(), 32)
    b.q.delete(); `CK("delete", b.q.size() * 10 + d.q.num(), 1)
    d.q.delete("d"); `CK("derived delete", d.q.num() * 10 + b.aa.num(), 2)
    pure_b = new; pure_b.fill();
    `CK("plain base object", pure_b.this_q() * 1000 + pure_b.hid(), 15505)
    `CK("plain base object handle", pure_b.q[0] * 10 + pure_b.aa["b"], 55)
    `CK("unhidden member", b.only_base[0], 5)
    if (errs == 0) $display("ALL PASS"); else $display("%0d FAILED", errs);
  end
endmodule
