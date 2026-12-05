// A struct assigned as a whole to an element of a class property's array of
// structs (IEEE 1800-2023 7.2.2, 7.6): members that are unpacked arrays must be
// copied element by element. Prints PASS or FAIL per check; every expected value
// is written out by hand. No class method here has a loop, so a default run keeps
// them on the interpreter; the loop forms are driven from module scope.
typedef struct { int x; int y; int v[2]; } item_t;
typedef struct { int a; item_t in; int t2[2][2]; } deep_t;
typedef struct { int x; int dq[$]; } dq_t;

class box;
  static item_t sarr[3];
  item_t arr[4];
  item_t q[$];
  item_t dyn[];
  item_t aa[int];
  item_t d;
  deep_t darr[2];
  dq_t   dqarr[2];
  int    calls;

  function void put(int i, int x, int y, int v0, int v1);
    arr[i].x = x; arr[i].y = y; arr[i].v[0] = v0; arr[i].v[1] = v1;
  endfunction
  function void putq(int i, int x, int y, int v0, int v1);
    q[i].x = x; q[i].y = y; q[i].v[0] = v0; q[i].v[1] = v1;
  endfunction
  function void puts(int i, int x, int y, int v0, int v1);
    sarr[i].x = x; sarr[i].y = y; sarr[i].v[0] = v0; sarr[i].v[1] = v1;
  endfunction

  // the same starting state before every shape
  function void reset();
    item_t z;
    put(0, 10, 20, 40, 30); put(1, 11, 21, 41, 31); put(2, 12, 22, 42, 32); put(3, 13, 23, 43, 33);
    if (q.size() == 0) begin q.push_back(z); q.push_back(z); end
    putq(0, 210, 220, 240, 230); putq(1, 211, 221, 241, 231);
    d.x = 500; d.y = 501; d.v[0] = 502; d.v[1] = 503;
    puts(0, 50, 60, 80, 70); puts(1, 51, 61, 81, 71); puts(2, 52, 62, 82, 72);
    darr[0].a = 700; darr[0].in.x = 701; darr[0].in.y = 702; darr[0].in.v[0] = 703; darr[0].in.v[1] = 704;
    darr[0].t2[0][0] = 710; darr[0].t2[0][1] = 711; darr[0].t2[1][0] = 712; darr[0].t2[1][1] = 713;
    darr[1].a = 900; darr[1].in.x = 901; darr[1].in.y = 902; darr[1].in.v[0] = 903; darr[1].in.v[1] = 904;
    darr[1].t2[0][0] = 910; darr[1].t2[0][1] = 911; darr[1].t2[1][0] = 912; darr[1].t2[1][1] = 913;
    dqarr[0].x = 800; dqarr[0].dq.delete(); dqarr[0].dq.push_back(801); dqarr[0].dq.push_back(802);
    dqarr[1].x = 810; dqarr[1].dq.delete(); dqarr[1].dq.push_back(811);
    dyn = new[2];
    dyn[1].x = 31; dyn[1].y = 32; dyn[1].v[0] = 33; dyn[1].v[1] = 34;
    aa[3].x = 41; aa[3].y = 42; aa[3].v[0] = 43; aa[3].v[1] = 44;
    calls = 0;
  endfunction

  function string sa(int k);
    return $sformatf("%0d %0d %0d %0d", arr[k].x, arr[k].y, arr[k].v[0], arr[k].v[1]);
  endfunction
  function string sxy(int k);
    return $sformatf("%0d %0d", arr[k].x, arr[k].y);
  endfunction
  function string sq(int k);
    return $sformatf("%0d %0d %0d %0d", q[k].x, q[k].y, q[k].v[0], q[k].v[1]);
  endfunction
  function string ss(int k);
    return $sformatf("%0d %0d %0d %0d", sarr[k].x, sarr[k].y, sarr[k].v[0], sarr[k].v[1]);
  endfunction
  function string sd();
    return $sformatf("%0d %0d %0d %0d", d.x, d.y, d.v[0], d.v[1]);
  endfunction
  function string sdeep(int k);
    return $sformatf("%0d %0d %0d %0d %0d %0d %0d %0d %0d", darr[k].a, darr[k].in.x, darr[k].in.y,
                     darr[k].in.v[0], darr[k].in.v[1], darr[k].t2[0][0], darr[k].t2[0][1],
                     darr[k].t2[1][0], darr[k].t2[1][1]);
  endfunction
  function string sdq(int k);
    return $sformatf("%0d %0d %0d", dqarr[k].x, dqarr[k].dq.size(), dqarr[k].dq[dqarr[k].dq.size() - 1]);
  endfunction

  function automatic item_t mk(int base);
    item_t r;
    r.x = base; r.y = base + 1; r.v[0] = base + 2; r.v[1] = base + 3;
    calls++;
    return r;
  endfunction

  // the shapes, each a method that runs once
  function void m_queue_elem();  arr[1] = q[0]; endfunction
  function void m_array_elem();  arr[2] = arr[3]; endfunction
  function void m_prop();        arr[0] = d; endfunction
  function void m_local();
    item_t l;
    l.x = 1; l.y = 2; l.v[0] = 3; l.v[1] = 4;
    arr[3] = l;
  endfunction
  function void m_call();        arr[1] = mk(100); endfunction
  function void m_this();        this.arr[2] = this.q[1]; endfunction
  function void m_varidx(int k); arr[k] = arr[0]; endfunction
  function void m_formal(item_t s); arr[0] = s; endfunction
  function void m_static_dst();   sarr[2] = sarr[0]; endfunction
  function void m_static_src();   arr[0] = sarr[1]; endfunction
  function void m_queue_dst();    q[1] = arr[1]; endfunction
  function void m_nested();       darr[1] = darr[0]; endfunction
  function void m_dyn_member();   dqarr[1] = dqarr[0]; endfunction
  function void m_swap();
    item_t t;
    t = arr[0]; arr[0] = arr[1]; arr[1] = t;
  endfunction
  function void m_pattern();      arr[1] = '{x: 1, y: 2, v: '{3, 4}}; endfunction
  function void m_plain_prop();   d = q[0]; endfunction
  function void m_dyn_target();   dyn[1] = q[0]; endfunction
  function void m_aa_target();    aa[3] = q[0]; endfunction
  function void m_member_write(); arr[1].v[1] = 5; endfunction
endclass

module top;
  int bad;
  box h;
  item_t marr[3];
  item_t loc;
  task automatic expect_s(string what, string got, string want);
    if (got == want) $display("PASS %s", what);
    else begin $display("FAIL %s got [%s] want [%s]", what, got, want); bad++; end
  endtask
  initial begin
    h = new();
    // 1. the source kinds
    h.reset(); h.m_queue_elem();   expect_s("queue element source", h.sa(1), "210 220 240 230");
    h.reset(); h.m_array_elem();   expect_s("array element source", h.sa(2), "13 23 43 33");
    h.reset(); h.m_prop();         expect_s("struct property source", h.sa(0), "500 501 502 503");
    h.reset(); h.m_local();        expect_s("local source", h.sa(3), "1 2 3 4");
    h.reset(); h.m_call();         expect_s("call source", h.sa(1), "100 101 102 103");
                                   expect_s("call runs once", $sformatf("%0d", h.calls), "1");
    h.reset(); h.m_formal(loc);                  // loc is all zero: members must be overwritten
    loc.x = 61; loc.y = 62; loc.v[0] = 63; loc.v[1] = 64;
    h.reset(); h.m_formal(loc);    expect_s("struct formal source", h.sa(0), "61 62 63 64");
    h.reset(); h.m_static_src();   expect_s("static array element source", h.sa(0), "51 61 81 71");
    // 2. the target spellings
    h.reset(); h.m_this();         expect_s("this. on both sides", h.sa(2), "211 221 241 231");
    h.reset(); h.m_varidx(3);      expect_s("variable index", h.sa(3), "10 20 40 30");
    h.reset(); h.m_static_dst();   expect_s("static array element target", h.ss(2), "50 60 80 70");
    h.reset(); h.m_queue_dst();    expect_s("queue element target", h.sq(1), "11 21 41 31");
    h.reset(); h.arr[1] = h.q[0];  expect_s("module scope, handle", h.sa(1), "210 220 240 230");
    h.reset(); h.arr[2] = loc;     expect_s("module scope, local", h.sa(2), "61 62 63 64");
    h.reset(); h.arr[0] = h.sarr[1]; expect_s("module scope, static source", h.sa(0), "51 61 81 71");
    // 3. loops (driven from module scope)
    h.reset();
    for (int i = 0; i < 2; i++) h.arr[i + 2] = h.q[i];
    expect_s("for loop, element 2", h.sa(2), "210 220 240 230");
    expect_s("for loop, element 3", h.sa(3), "211 221 241 231");
    h.reset();
    foreach (h.arr[i]) h.arr[i] = h.q[1];
    expect_s("foreach, element 0", h.sa(0), "211 221 241 231");
    expect_s("foreach, element 3", h.sa(3), "211 221 241 231");
    // 4. other member shapes
    h.reset(); h.m_nested();       expect_s("nested struct, 2-D member", h.sdeep(1), "700 701 702 703 704 710 711 712 713");
    h.reset(); h.m_dyn_member();   expect_s("queue member", h.sdq(1), "800 2 802");
    h.reset(); h.m_swap();         expect_s("swap, element 0", h.sa(0), "11 21 41 31");
                                   expect_s("swap, element 1", h.sa(1), "10 20 40 30");
    // 5. controls: these shapes are right on main
    h.reset(); h.m_queue_elem();   expect_s("control: scalar members of queue element source", h.sxy(1), "210 220");
    h.reset(); h.m_plain_prop();   expect_s("control: plain struct property target", h.sd(), "210 220 240 230");
    h.reset(); h.m_pattern();      expect_s("control: assignment pattern", h.sa(1), "1 2 3 4");
    h.reset(); h.m_dyn_target();   expect_s("control: dynamic array element target", $sformatf("%0d %0d %0d %0d", h.dyn[1].x, h.dyn[1].y, h.dyn[1].v[0], h.dyn[1].v[1]), "210 220 240 230");
    h.reset(); h.m_aa_target();    expect_s("control: associative array element target", $sformatf("%0d %0d %0d %0d", h.aa[3].x, h.aa[3].y, h.aa[3].v[0], h.aa[3].v[1]), "210 220 240 230");
    h.reset(); h.m_member_write(); expect_s("control: member write", h.sa(1), "11 21 41 5");
    marr[0].x = 1; marr[0].y = 2; marr[0].v[0] = 3; marr[0].v[1] = 4;
    marr[1] = marr[0];
    expect_s("control: module-level array", $sformatf("%0d %0d %0d %0d", marr[1].x, marr[1].y, marr[1].v[0], marr[1].v[1]), "1 2 3 4");
    if (bad == 0) $display("PASS all checks"); else $display("FAIL %0d checks", bad);
    $finish;
  end
endmodule
