// §7.2.2, §7.10.2, §11.4.11: an element of a class property's collection of
// unpacked structs (fixed, 2-D, queue, dynamic, associative) pushed into a
// struct queue, selected by a conditional, and a nested struct member of one
// copied as a whole. Expected values are the reference simulator's.
typedef struct { int a; int b; } in_t;
typedef struct { int x; in_t inner; string s; int v[2]; } item_t;

class box;
  item_t arr[4];
  item_t arr2[4];
  item_t m2[2][2];
  item_t q[$];
  item_t dyn[];
  item_t aa[string];
  item_t one;
  item_t d;
  item_t pb[$], pf[$], ins[$], fq[$], fd[$], fa[$], cp[$];
  in_t iq[$];

  function new();
    for (int i = 0; i < 4; i++) begin
      arr[i].x = 10 + i; arr[i].inner.a = 20 + i; arr[i].inner.b = 30 + i;
      arr[i].s = $sformatf("a%0d", i); arr[i].v[1] = 40 + i;
      arr2[i].x = 110 + i; arr2[i].inner.a = 120 + i; arr2[i].s = $sformatf("b%0d", i);
    end
    m2[1][0].x = 77; m2[1][0].inner.b = 78;
    q.push_back(one); q.push_back(one); q.push_back(one); q.push_back(one);
    for (int i = 0; i < 4; i++) begin
      q[i].x = 210 + i; q[i].inner.a = 220 + i; q[i].inner.b = 230 + i; q[i].s = $sformatf("q%0d", i);
    end
    dyn = new[3];
    dyn[1].x = 311; dyn[1].v[1] = 331; dyn[2].x = 312; dyn[2].s = "d2";
    aa["k"].x = 410; aa["k"].inner.b = 420; aa["j"].x = 411; aa["j"].s = "j";
  endfunction

  function void do_push(int k);
    pb.push_back(arr[1]);
    pb.push_back(arr[k]);
    pb.push_back(this.arr[3]);
    pb.push_back(m2[1][0]);
    pf.push_front(arr[3]);
    pf.push_front(arr[1]);
    ins.push_back(arr[0]);
    ins.insert(0, arr[2]);
    fq.push_back(q[0]);
    fq.push_back(q[$]);
    fd.push_back(dyn[1]);
    fa.push_back(aa["k"]);
    iq.push_back(arr[1].inner);
    iq.push_back(aa["k"].inner);
    cp.push_back(k == 2 ? arr[2] : arr[3]);
    cp.push_back((k != 2 ? q[1] : dyn[2]));
  endfunction

  function void do_cond(bit t, bit f, int k);
    arr[1]  = t ? q[2] : q[3];
    arr[2]  = f ? q[2] : q[3];
    arr[k]  = t ? dyn[1] : dyn[2];
    q[0]    = t ? aa["k"] : aa["j"];
    dyn[0]  = f ? arr2[0] : arr2[3];
    aa["k"] = t ? arr2[1] : arr2[2];
    d       = t ? q[1] : arr2[1];
    arr2[0] = t ? this.arr2[1] : this.q[1];
  endfunction

  function void do_nested(bit t);
    arr2[3].inner = arr[0].inner;
    one.inner = q[3].inner;
    arr2[2].inner = t ? arr[0].inner : q[3].inner;
  endfunction
endclass

module top;
  box b;
  item_t mq[$];
  initial begin
    b = new();
    b.do_push(2);
    $display("T|push_back %0d %0d %s %0d / %0d %0d / %0d %0d / %0d %0d", b.pb[0].x, b.pb[0].inner.b, b.pb[0].s, b.pb[0].v[1],
             b.pb[1].x, b.pb[1].inner.a, b.pb[2].x, b.pb[2].v[1], b.pb[3].x, b.pb[3].inner.b);
    $display("T|push_front %0d %0d insert %0d %0d", b.pf[0].x, b.pf[1].x, b.ins[0].x, b.ins[1].x);
    $display("T|queue %0d %s / %0d %s", b.fq[0].x, b.fq[0].s, b.fq[1].x, b.fq[1].s);
    $display("T|dynamic %0d %0d assoc %0d %0d", b.fd[0].x, b.fd[0].v[1], b.fa[0].x, b.fa[0].inner.b);
    $display("T|member %0d %0d / %0d %0d", b.iq[0].a, b.iq[0].b, b.iq[1].a, b.iq[1].b);
    $display("T|cond_push %0d %s / %0d %s", b.cp[0].x, b.cp[0].s, b.cp[1].x, b.cp[1].s);
    mq.push_back(b.arr[2]);
    $display("T|module_push %0d %s", mq[0].x, mq[0].s);
    b.do_cond(1'b1, 1'b0, 3);
    $display("T|cond %0d %s / %0d %s / %0d %0d", b.arr[1].x, b.arr[1].s, b.arr[2].x, b.arr[2].s, b.arr[3].x, b.arr[3].v[1]);
    $display("T|cond %0d %0d / %0d %s / %0d %s", b.q[0].x, b.q[0].inner.b, b.dyn[0].x, b.dyn[0].s, b.aa["k"].x, b.aa["k"].s);
    $display("T|cond %0d %0s / %0d %s", b.d.x, b.d.s, b.arr2[0].x, b.arr2[0].s);
    b.arr[0] = 1'b1 ? b.q[2] : b.q[1];
    $display("T|module_cond %0d %s", b.arr[0].x, b.arr[0].s);
    b.do_nested(1'b0);
    $display("T|nested %0d %0d / %0d %0d / %0d %0d", b.arr2[3].inner.a, b.arr2[3].inner.b,
             b.one.inner.a, b.one.inner.b, b.arr2[2].inner.a, b.arr2[2].inner.b);
    $finish;
  end
endmodule
