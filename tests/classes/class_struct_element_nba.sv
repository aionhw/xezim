// A nonblocking assignment of a whole struct to an element of a class property's
// fixed array of structs (IEEE 1800-2023 10.4.2, 7.2.2): every member is updated
// in the NBA region, from the value the source had when the statement ran.
// Prints PASS or FAIL per check; every expected value is written out by hand.
// The tasks have a delay, so they stay on the interpreter in a default run; the
// loop form is driven from module scope.
typedef struct { int m0; int m1; int tail[2]; } item_t;
typedef struct { int m0; int m1; } sc_t;
typedef struct { int a; item_t in; int t2[2][2]; } deep_t;

class box;
  static sc_t ssc[2];             // a static array of structs with scalar members
  item_t arr[4];
  item_t q[$];
  item_t d;
  sc_t   sd;
  deep_t darr[2];
  int    now;
  int    calls;

  function void put(int i, int m0, int m1, int t0, int t1);
    arr[i].m0 = m0; arr[i].m1 = m1; arr[i].tail[0] = t0; arr[i].tail[1] = t1;
  endfunction
  function void putq(int i, int m0, int m1, int t0, int t1);
    q[i].m0 = m0; q[i].m1 = m1; q[i].tail[0] = t0; q[i].tail[1] = t1;
  endfunction
  function void reset();
    item_t z;
    put(0, 10, 20, 40, 30); put(1, 11, 21, 41, 31); put(2, 12, 22, 42, 32); put(3, 13, 23, 43, 33);
    if (q.size() == 0) begin q.push_back(z); q.push_back(z); end
    putq(0, 210, 220, 240, 230); putq(1, 211, 221, 241, 231);
    d.m0 = 500; d.m1 = 501; d.tail[0] = 502; d.tail[1] = 503;
    sd.m0 = 77; sd.m1 = 78;
    ssc[0].m0 = 50; ssc[0].m1 = 60; ssc[1].m0 = 51; ssc[1].m1 = 61;
    darr[0].a = 700; darr[0].in.m0 = 701; darr[0].in.m1 = 702; darr[0].in.tail[0] = 703; darr[0].in.tail[1] = 704;
    darr[0].t2[0][0] = 710; darr[0].t2[0][1] = 711; darr[0].t2[1][0] = 712; darr[0].t2[1][1] = 713;
    darr[1].a = 900; darr[1].in.m0 = 901; darr[1].in.m1 = 902; darr[1].in.tail[0] = 903; darr[1].in.tail[1] = 904;
    darr[1].t2[0][0] = 910; darr[1].t2[0][1] = 911; darr[1].t2[1][0] = 912; darr[1].t2[1][1] = 913;
    calls = 0;
  endfunction

  function string sa(int k);
    return $sformatf("%0d %0d %0d %0d", arr[k].m0, arr[k].m1, arr[k].tail[0], arr[k].tail[1]);
  endfunction
  function string sdeep(int k);
    return $sformatf("%0d %0d %0d %0d %0d %0d %0d %0d %0d", darr[k].a, darr[k].in.m0, darr[k].in.m1,
                     darr[k].in.tail[0], darr[k].in.tail[1], darr[k].t2[0][0], darr[k].t2[0][1],
                     darr[k].t2[1][0], darr[k].t2[1][1]);
  endfunction

  function automatic item_t mk(int base);
    item_t r;
    r.m0 = base; r.m1 = base + 1; r.tail[0] = base + 2; r.tail[1] = base + 3;
    calls++;
    return r;
  endfunction

  task n_queue_elem();   arr[3] <= q[0]; now = arr[3].m0; #1; endtask
  task n_array_elem();   arr[2] <= arr[1]; #1; endtask
  task n_prop();         arr[1] <= d; #1; endtask
  task n_local();
    item_t l;
    l.m0 = 1; l.m1 = 2; l.tail[0] = 3; l.tail[1] = 4;
    arr[0] <= l;
    #1;
  endtask
  task n_call();         arr[0] <= mk(7); #1; endtask
  task n_formal(item_t s); arr[2] <= s; #1; endtask
  task n_this();         this.arr[0] <= this.q[1]; #1; endtask
  task n_sampled();      arr[1] <= q[0]; q[0].m0 = 999; #1; q[0].m0 = 210; endtask
  task n_swap();         arr[1] <= arr[2]; arr[2] <= arr[1]; #1; endtask
  task n_index_moves();
    int k;
    k = 1;
    arr[k] <= q[0];
    k = 2;
    #1;
  endtask
  task n_static();       ssc[1] <= sd; #1; endtask
  task n_nested();       darr[1] <= darr[0]; #1; endtask
  task n_member();       arr[1].m0 <= 5; arr[1].tail[1] <= 6; #1; endtask
endclass

module top;
  int bad;
  box h;
  sc_t msc[2];
  item_t loc;
  task automatic expect_s(string what, string got, string want);
    if (got == want) $display("PASS %s", what);
    else begin $display("FAIL %s got [%s] want [%s]", what, got, want); bad++; end
  endtask
  initial begin
    h = new();
    // the source kinds
    h.reset(); h.n_queue_elem();   expect_s("queue element source", h.sa(3), "210 220 240 230");
                                   expect_s("not visible before the NBA region", $sformatf("%0d", h.now), "13");
    h.reset(); h.n_array_elem();   expect_s("array element source", h.sa(2), "11 21 41 31");
    h.reset(); h.n_prop();         expect_s("struct property source", h.sa(1), "500 501 502 503");
    h.reset(); h.n_local();        expect_s("local source", h.sa(0), "1 2 3 4");
    h.reset(); h.n_call();         expect_s("call source", h.sa(0), "7 8 9 10");
                                   expect_s("call runs once", $sformatf("%0d", h.calls), "1");
    loc.m0 = 61; loc.m1 = 62; loc.tail[0] = 63; loc.tail[1] = 64;
    h.reset(); h.n_formal(loc);    expect_s("struct formal source", h.sa(2), "61 62 63 64");
    // the target spellings
    h.reset(); h.n_this();         expect_s("this. on both sides", h.sa(0), "211 221 241 231");
    h.reset(); h.arr[1] <= h.q[1]; #1;
                                   expect_s("module scope, handle", h.sa(1), "211 221 241 231");
    h.reset(); h.arr[2] <= loc; #1;
                                   expect_s("module scope, local", h.sa(2), "61 62 63 64");
    h.reset(); h.n_static();       expect_s("static array of scalar structs", $sformatf("%0d %0d", h.ssc[1].m0, h.ssc[1].m1), "77 78");
    // timing of the read and of the write
    h.reset(); h.n_sampled();      expect_s("source read when the statement ran", h.sa(1), "210 220 240 230");
    h.reset(); h.n_swap();         expect_s("swap, element 1", h.sa(1), "12 22 42 32");
                                   expect_s("swap, element 2", h.sa(2), "11 21 41 31");
    h.reset(); h.n_index_moves();  expect_s("index read when the statement ran, element 1", h.sa(1), "210 220 240 230");
                                   expect_s("index read when the statement ran, element 2", h.sa(2), "12 22 42 32");
    // a loop, from module scope
    h.reset();
    for (int i = 0; i < 2; i++) h.arr[i + 2] <= h.q[i];
    #1;
    expect_s("for loop, element 2", h.sa(2), "210 220 240 230");
    expect_s("for loop, element 3", h.sa(3), "211 221 241 231");
    // other member shapes
    h.reset(); h.n_nested();       expect_s("nested struct, 2-D member", h.sdeep(1), "700 701 702 703 704 710 711 712 713");
    // controls: these are right on main
    h.reset(); h.n_member();       expect_s("control: member nonblocking assignments", h.sa(1), "5 21 41 6");
    msc[0].m0 = 1; msc[0].m1 = 2;
    msc[1] <= msc[0]; #1;
    expect_s("control: module-level array of scalar structs", $sformatf("%0d %0d", msc[1].m0, msc[1].m1), "1 2");
    if (bad == 0) $display("PASS all checks"); else $display("FAIL %0d checks", bad);
    $finish;
  end
endmodule
