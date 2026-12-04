// Elements of a class property's collection of unpacked structs: pushed into a
// queue, and selected by a conditional operator. Self-checking; every expected
// value is written out by hand. Prints PASS or FAIL per check and a total.
//
// Every method below is straight-line code (no loop), so the checks are about
// the statement forms and not about a compiled loop.
typedef struct {
  int x;
  int y;
  int v[2];
} item_t;

class box;
  item_t arr[4];      // fixed array property
  item_t arr2[4];     // second fixed array property
  item_t q[$];        // queue property
  item_t dyn[];       // dynamic array property
  item_t aa[string];  // associative array property
  item_t one;         // plain struct property (control)
  item_t d;           // plain struct property (target)
  item_t pb[$], pf[$], ins[$], fq[$], fd[$], fa[$], f1[$];

  // arr[i]  = {10+i, 20+i, v[1] = 30+i}     arr2[i] = {110+i, 120+i, v[1] = 130+i}
  // q[i]    = {210+i, 220+i, v[1] = 230+i}  dyn[i]  = {310+i, 320+i, v[1] = 330+i}
  // aa["k"] = {410, 420, 430}               aa["j"] = {411, 421, 431}
  function new();
    arr[0].x = 10; arr[0].y = 20; arr[0].v[1] = 30;
    arr[1].x = 11; arr[1].y = 21; arr[1].v[1] = 31;
    arr[2].x = 12; arr[2].y = 22; arr[2].v[1] = 32;
    arr[3].x = 13; arr[3].y = 23; arr[3].v[1] = 33;
    arr2[0].x = 110; arr2[0].y = 120; arr2[0].v[1] = 130;
    arr2[1].x = 111; arr2[1].y = 121; arr2[1].v[1] = 131;
    arr2[2].x = 112; arr2[2].y = 122; arr2[2].v[1] = 132;
    arr2[3].x = 113; arr2[3].y = 123; arr2[3].v[1] = 133;
    // fill the queue with plain pushes of a plain struct property
    q.push_back(one); q.push_back(one); q.push_back(one); q.push_back(one);
    q[0].x = 210; q[0].y = 220; q[0].v[1] = 230;
    q[1].x = 211; q[1].y = 221; q[1].v[1] = 231;
    q[2].x = 212; q[2].y = 222; q[2].v[1] = 232;
    q[3].x = 213; q[3].y = 223; q[3].v[1] = 233;
    dyn = new[3];
    dyn[1].x = 311; dyn[1].y = 321; dyn[1].v[1] = 331;
    dyn[2].x = 312; dyn[2].y = 322; dyn[2].v[1] = 332;
    aa["k"].x = 410; aa["k"].y = 420; aa["k"].v[1] = 430;
    aa["j"].x = 411; aa["j"].y = 421; aa["j"].v[1] = 431;
    one.x = 91; one.y = 92; one.v[1] = 93;
  endfunction

  // push_back, push_front and insert of an element of a class property
  function void do_push();
    int k = 2;
    pb.push_back(arr[1]);
    pb.push_back(arr[k]);
    pb.push_back(this.arr[3]);
    pf.push_front(arr[3]);
    pf.push_front(arr[1]);
    ins.push_back(arr[0]);
    ins.insert(0, arr[2]);
    fq.push_back(q[0]);
    fd.push_back(dyn[1]);
    fa.push_back(aa["k"]);
    f1.push_back(one);
  endfunction

  // a conditional whose operands, or whose target, are elements
  function void do_cond(bit t, bit f, int k);
    arr[1]  = t ? q[2] : q[3];
    arr[2]  = f ? q[2] : q[3];
    arr[k]  = t ? dyn[1] : dyn[2];
    q[0]    = t ? aa["k"] : aa["j"];
    dyn[0]  = f ? arr2[0] : arr2[3];
    aa["k"] = t ? arr2[1] : arr2[2];
    d       = t ? q[1] : arr2[1];
    q[3]    = f ? d : arr2[2];
    arr2[0] = t ? this.arr2[1] : this.q[1];
  endfunction
endclass

module top;
  box b;
  item_t mq[$];
  item_t marr[4];     // module-level collections (controls)
  item_t mpush[$];
  int fails = 0;
  int hits = 0;

  task automatic check(string name, int got, int want);
    if (got === want) $display("PASS %s", name);
    else begin
      $display("FAIL %s: got %0d, expected %0d", name, got, want);
      fails++;
    end
  endtask

  initial begin
    b = new();
    b.do_push();
    // push_back / push_front / insert of an element of a class property
    check("push_back arr[1].x",        b.pb[0].x,    11);
    check("push_back arr[1].y",        b.pb[0].y,    21);
    check("push_back arr[1].v[1]",     b.pb[0].v[1], 31);
    check("push_back arr[k].x",        b.pb[1].x,    12);
    check("push_back this.arr[3].v[1]", b.pb[2].v[1], 33);
    check("push_front arr[1]",         b.pf[0].x,    11);
    check("push_front arr[3]",         b.pf[1].x,    13);
    check("insert arr[2] at 0",        b.ins[0].x,   12);
    check("push_back after insert",    b.ins[1].x,   10);
    check("push_back queue element",   b.fq[0].x,    210);
    check("push_back dynamic element", b.fd[0].v[1], 331);
    check("push_back assoc element",   b.fa[0].y,    420);
    check("push_back plain property",  b.f1[0].v[1], 93);
    mq.push_back(b.arr[2]);
    check("push_back from module scope", mq[0].y, 22);

    // a conditional between elements
    b.do_cond(1'b1, 1'b0, 3);
    check("arr[1] = t ? q[2] : q[3]",           b.arr[1].x,  212);
    check("  (second member)",                  b.arr[1].y,  222);
    check("arr[2] = f ? q[2] : q[3]",           b.arr[2].x,  213);
    check("arr[k] = t ? dyn[1] : dyn[2]",       b.arr[3].x,  311);
    check("q[0] = t ? aa[k] : aa[j]",           b.q[0].y,    420);
    check("dyn[0] = f ? arr2[0] : arr2[3]",     b.dyn[0].v[1], 133);
    check("aa[k] = t ? arr2[1] : arr2[2]",      b.aa["k"].x, 111);
    check("d = t ? q[1] : arr2[1]",             b.d.x,       211);
    check("q[3] = f ? d : arr2[2]",             b.q[3].y,    122);
    check("arr2[0] = t ? this.arr2[1] : this.q[1]", b.arr2[0].x, 111);
    // the same from module scope, through a handle
    b.arr[0] = 1'b1 ? b.q[2] : b.q[1];
    check("module scope, true arm",             b.arr[0].x,  212);
    b.arr[0] = 1'b0 ? b.q[2] : b.q[1];
    check("module scope, false arm",            b.arr[0].y,  221);

    // controls: the same statements on module-level collections
    marr[1].x = 5; marr[1].y = 6; marr[2].x = 7; marr[2].y = 8;
    mpush.push_back(marr[1]);
    check("control: module-level push_back",   mpush[0].y, 6);
    marr[3] = (mpush.size() == 1) ? marr[1] : marr[2];
    check("control: module-level conditional", marr[3].x,  5);
    mpush.push_back(marr[2]);
    marr[0] = (mpush.size() == 1) ? mpush[0] : mpush[1];
    check("control: module-level queue arm",   marr[0].x,  7);

    // the loop shape: arr[i%4] = c ? q[2] : q[3], 100 iterations through a handle
    // q[2] holds x = 212 and q[3] holds x = 112 (it took arr2[2] above); odd i takes
    // q[2], even i takes q[3]
    // 50 * 212 + 50 * 112 = 16200
    for (int i = 0; i < 100; i++) begin
      b.arr[i % 4] = (i[0]) ? b.q[2] : b.q[3];
      hits += b.arr[i % 4].x;
    end
    check("loop through a handle", hits, 16200);

    if (fails == 0) $display("PASS all checks");
    else $display("FAIL %0d checks", fails);
    $finish;
  end
endmodule
