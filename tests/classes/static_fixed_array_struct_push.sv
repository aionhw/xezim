// push_back, push_front and insert of an element of a static fixed array of
// structs into a queue of structs (IEEE 1800-2023 7.10.2.2, 7.10.2.6, 7.10.2.7,
// 8.9). Prints PASS or FAIL per check; every expected value is written out by hand.
// No class method here has a loop, so a default run keeps them on the interpreter.
typedef struct { int m0; int m1; int tail[2]; } item_t;

class box;
  static item_t sarr[3];          // the pushed elements
  static item_t souts[$];         // a static queue to push into
  static item_t one;              // a plain static struct
  static item_t dyn[];            // static dynamic array
  static item_t aa[int];          // static associative array
  item_t outq[$];

  function new();
    for (int i = 0; i < 3; i++) put(i, 50 + i, 60 + i, 80 + i, 70 + i);
    one.m0 = 90; one.m1 = 91; one.tail[0] = 92; one.tail[1] = 93;
    dyn = new[2];
    dyn[1].m0 = 95; dyn[1].m1 = 96; dyn[1].tail[0] = 97; dyn[1].tail[1] = 98;
    aa[4].m0 = 5; aa[4].m1 = 6; aa[4].tail[0] = 7; aa[4].tail[1] = 8;
  endfunction
  function void put(int i, int m0, int m1, int t0, int t1);
    sarr[i].m0 = m0; sarr[i].m1 = m1; sarr[i].tail[0] = t0; sarr[i].tail[1] = t1;
  endfunction
  function string so(int k);
    return $sformatf("%0d %0d %0d %0d", outq[k].m0, outq[k].m1, outq[k].tail[0], outq[k].tail[1]);
  endfunction
  function string sst(int k);
    return $sformatf("%0d %0d %0d %0d", souts[k].m0, souts[k].m1, souts[k].tail[0], souts[k].tail[1]);
  endfunction

  function void p_bare();       outq.push_back(sarr[1]); endfunction
  function void p_scoped();     outq.push_back(box::sarr[2]); endfunction
  function void p_this();       outq.push_back(this.sarr[0]); endfunction
  function void p_var(int k);   outq.push_back(sarr[k]); endfunction
  function void p_front();      outq.push_back(sarr[0]); outq.push_front(sarr[1]); endfunction
  function void p_insert();     outq.push_back(sarr[0]); outq.push_back(sarr[0]); outq.insert(1, sarr[2]); endfunction
  function void p_static_q();   souts.delete(); souts.push_back(sarr[1]); endfunction
  function void p_copy();       outq.push_back(sarr[1]); sarr[1].m0 = 999; endfunction
  function void p_one();        outq.push_back(one); endfunction
  function void p_dyn();        outq.push_back(dyn[1]); endfunction
  function void p_aa();         outq.push_back(aa[4]); endfunction
endclass

module top;
  int bad;
  box h;
  item_t marr[2];
  item_t mq[$];
  task automatic expect_s(string what, string got, string want);
    if (got == want) $display("PASS %s", what);
    else begin $display("FAIL %s got [%s] want [%s]", what, got, want); bad++; end
  endtask
  initial begin
    h = new();
    // push_back through each spelling of the element
    h.p_bare();             expect_s("bare name", h.so(0), "51 61 81 71");
    h.outq.delete(); h.p_scoped();   expect_s("class scope", h.so(0), "52 62 82 72");
    h.outq.delete(); h.p_this();     expect_s("this.", h.so(0), "50 60 80 70");
    h.outq.delete(); h.p_var(2);     expect_s("variable index", h.so(0), "52 62 82 72");
    // the other queue methods
    h.outq.delete(); h.p_front();    expect_s("push_front, front", h.so(0), "51 61 81 71");
                                     expect_s("push_front, old front", h.so(1), "50 60 80 70");
    h.outq.delete(); h.p_insert();   expect_s("insert, inserted", h.so(1), "52 62 82 72");
                                     expect_s("insert, neighbour", h.so(2), "50 60 80 70");
    // the target
    h.p_static_q();                  expect_s("static queue as target", h.sst(0), "51 61 81 71");
    // the pushed element is a copy
    h.put(1, 51, 61, 81, 71);
    h.outq.delete(); h.p_copy();     expect_s("pushed element is a copy", h.so(0), "51 61 81 71");
    h.put(1, 51, 61, 81, 71);
    // from module scope
    h.outq.delete();
    h.outq.push_back(box::sarr[2]);  expect_s("module scope, class scope", h.so(0), "52 62 82 72");
    h.outq.push_back(h.sarr[0]);     expect_s("module scope, handle", h.so(1), "50 60 80 70");
    h.outq.delete();
    for (int i = 0; i < 3; i++) h.outq.push_back(h.sarr[i]);
    expect_s("module-scope loop, size", $sformatf("%0d", h.outq.size()), "3");
    expect_s("module-scope loop, element 0", h.so(0), "50 60 80 70");
    expect_s("module-scope loop, element 2", h.so(2), "52 62 82 72");
    // controls: these are right on main
    h.outq.delete(); h.p_one();      expect_s("control: plain static struct", h.so(0), "90 91 92 93");
    h.outq.delete(); h.p_dyn();      expect_s("control: static dynamic array element", h.so(0), "95 96 97 98");
    h.outq.delete(); h.p_aa();       expect_s("control: static associative array element", h.so(0), "5 6 7 8");
    marr[1].m0 = 1; marr[1].m1 = 2; marr[1].tail[0] = 3; marr[1].tail[1] = 4;
    mq.push_back(marr[1]);
    expect_s("control: module-level array element", $sformatf("%0d %0d %0d %0d", mq[0].m0, mq[0].m1, mq[0].tail[0], mq[0].tail[1]), "1 2 3 4");
    if (bad == 0) $display("PASS all checks"); else $display("FAIL %0d checks", bad);
    $finish;
  end
endmodule
