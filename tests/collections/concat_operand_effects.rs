//! IEEE 1800-2023 §10.10. A scalar evaluation before the collection copy
//! would run each call twice, including destructive queue methods.
#[test]
fn concat_operands_run_once_before_the_destination_changes() {
    let sim = xezim::simulate(
        r#"module top;
            int src[$], dst[$], calls;
            function automatic int next_value();
                calls++;
                return calls;
            endfunction
            initial begin
                dst = {next_value(), next_value()};
                $display("T calls=%0d size=%0d sum=%0d", calls, dst.size(), dst.sum());
                src = '{1, 2, 3, 4};
                dst = {src.pop_front(), src.pop_back()};
                $display("T pops=%0d,%0d left=%0d", dst[0], dst[1], src.size());
                dst = {dst, next_value()};
                $display("T self=%0d,%0d,%0d calls=%0d", dst[0], dst[1], dst[2], calls);
            end
        endmodule"#,
        1000,
    )
    .unwrap();
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|s| s.starts_with("T "))
        .collect();
    assert_eq!(
        lines,
        [
            "T calls=2 size=2 sum=3",
            "T pops=1,4 left=2",
            "T self=1,4,3 calls=3",
        ]
    );
}

/// IEEE 1800-2023 §11.3.2: an operand is evaluated once, so a call that
/// returns the object an operand reads (`get_obj().data`) runs once per
/// operand: for a scalar, queue, packed struct member or part-select, with
/// another class declaring a queue of the same name, through a typedef'd
/// return type, in a nonblocking assignment, and for `pop_front()`. A plain
/// read of a packed struct member or a part-select through the call runs it
/// once too.
#[test]
fn concat_receiver_calls_run_once_per_operand() {
    let sim = xezim::simulate(
        r#"module top;
            typedef struct packed { byte hi; byte lo; } pair_t;
            class C;
                int data;
                int ql[$];
                pair_t s;
                bit [7:0] vec;
            endclass
            class D;
                int data[$];
                int vec[$];
            endclass
            typedef C c_t;
            C obj, pool[$];
            D other;
            int gets;
            int qa[$], rows[2][$];
            byte qs[$], b;
            bit [3:0] qv[$], n;
            function C get_obj();
                gets++;
                return obj;
            endfunction
            function c_t get_t();
                gets++;
                return obj;
            endfunction
            initial begin
                obj = new;
                other = new;
                obj.data = 42;
                obj.ql = {7, 8};
                obj.s = 16'h1234;
                obj.vec = 8'ha5;
                gets = 0;
                qa = {get_obj().data};
                $display("T scalar gets=%0d %p", gets, qa);
                gets = 0;
                qa = {get_obj().data, get_obj().ql, 9};
                $display("T two gets=%0d %p", gets, qa);
                gets = 0;
                qs = {get_obj().s.lo};
                $display("T struct gets=%0d %h", gets, qs[0]);
                gets = 0;
                qv = {get_obj().vec[7:4], get_obj().vec[3:0]};
                $display("T partsel gets=%0d %h %h", gets, qv[0], qv[1]);
                gets = 0;
                rows[1] = {rows[1], get_obj().data, get_obj().ql};
                $display("T row gets=%0d %p", gets, rows[1]);
                gets = 0;
                qa = {get_t().data, get_t().ql};
                $display("T typedef gets=%0d %p", gets, qa);
                gets = 0;
                qa <= {get_obj().data, get_obj().ql};
                #1 $display("T nba gets=%0d %p", gets, qa);
                pool = {obj, obj, obj};
                qa = {pool.pop_front().data, pool.pop_front().data};
                $display("T pop %p left=%0d", qa, pool.size());
                gets = 0;
                b = get_obj().s.lo;
                n = get_obj().vec[7:4];
                $display("T plain gets=%0d %h %h", gets, b, n);
            end
        endmodule"#,
        1000,
    )
    .unwrap();
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|s| s.starts_with("T "))
        .collect();
    assert_eq!(
        lines,
        [
            "T scalar gets=1 '{42}",
            "T two gets=2 '{42, 7, 8, 9}",
            "T struct gets=1 34",
            "T partsel gets=2 a 5",
            "T row gets=2 '{42, 7, 8}",
            "T typedef gets=2 '{42, 7, 8}",
            "T nba gets=2 '{42, 7, 8}",
            "T pop '{42, 42} left=1",
            "T plain gets=2 34 a",
        ]
    );
}

/// §7.10.1, §10.10, §11.3.2: an operand that reads a member through a select
/// with a side effect (`objs[$ - next_off()].v`, `objs[k++].v`) evaluates the
/// select once, with `$` the last index of the queue it selects from. The
/// lookups that try the operand as an array had each evaluated the select
/// again, so the call ran twice and `objs[k++].v` read the next element.
/// Expected values checked on the reference simulator.
#[test]
fn member_read_operand_evaluates_its_select_once() {
    let sim = xezim::simulate(
        r#"module top;
            class C;
                int v;
                function new(int x);
                    v = x;
                endfunction
            endclass
            typedef struct { int a; int b; } pair_t;
            C objs[$];
            C c;
            pair_t pairs[$];
            int dst[$], fixed[2], rows[2][$], calls, k;
            function automatic int next_off();
                calls++;
                return 1;
            endfunction
            function automatic int total(int a[$]);
                return a.sum();
            endfunction
            class H;
                C hq[$];
                function int last_but_one();
                    int d[$];
                    d = {hq[$ - next_off()].v};
                    return d[0];
                endfunction
            endclass
            H h;
            initial begin
                c = new(5);
                objs.push_back(c);
                c = new(7);
                objs.push_back(c);
                pairs.push_back('{1, 2});
                pairs.push_back('{3, 4});
                calls = 0; dst = {objs[$ - next_off()].v};
                $display("T dollar calls=%0d dst=%0d,%0d", calls, dst.size(), dst[0]);
                calls = 0; dst = {objs[next_off()].v, 9};
                $display("T call calls=%0d dst=%0d,%0d,%0d", calls, dst.size(), dst[0], dst[1]);
                k = 0; dst = {objs[k++].v};
                $display("T incr k=%0d dst=%0d,%0d", k, dst.size(), dst[0]);
                calls = 0; dst = {pairs[$ - next_off()].b};
                $display("T struct calls=%0d dst=%0d,%0d", calls, dst.size(), dst[0]);
                calls = 0; fixed = {objs[$ - next_off()].v, 1};
                $display("T fixed calls=%0d fixed=%0d,%0d", calls, fixed[0], fixed[1]);
                calls = 0; rows[1] = {rows[1], objs[$ - next_off()].v};
                $display("T row calls=%0d row=%0d,%0d", calls, rows[1].size(), rows[1][0]);
                calls = 0; k = total({objs[$ - next_off()].v, 1});
                $display("T formal calls=%0d sum=%0d", calls, k);
                h = new;
                h.hq = objs;
                calls = 0; k = h.last_but_one();
                $display("T method calls=%0d v=%0d", calls, k);
            end
        endmodule"#,
        1000,
    )
    .unwrap();
    let lines: Vec<_> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|s| s.starts_with("T "))
        .collect();
    assert_eq!(
        lines,
        [
            "T dollar calls=1 dst=1,5",
            "T call calls=1 dst=2,7,9",
            "T incr k=1 dst=1,5",
            "T struct calls=1 dst=1,2",
            "T fixed calls=1 fixed=5,1",
            "T row calls=1 row=1,5",
            "T formal calls=1 sum=6",
            "T method calls=1 v=5",
        ]
    );
}

/// IEEE 1800-2023 §7.8, §10.10.
#[test]
fn assoc_concat_copies_rows_before_replacing_aliases() {
    let sim = xezim::simulate(r#"
module top;
  int q[$][int];
  int p[$][int];
  int a[int], b[int];
  function automatic void show(string tag, ref int x[$][int]);
    $write("%s size=%0d", tag, x.size());
    foreach (x[i]) begin
      $write(" [%0d]={", i);
      foreach (x[i][k]) $write(" %0d:%0d", k, x[i][k]);
      $write(" }");
    end
    $display("");
  endfunction
  task automatic t(ref int qq[$][int], ref int bb[int], ref int r[int]);
    qq = {bb, r};
  endtask
  initial begin
    a[1] = 10; a[2] = 20;
    b[5] = 50;
    q = {a, b};
    p = {q[1], q[0]};
    show("p={q[1],q[0]}", p);
    q = {q[1], q[0]};
    show("q={q[1],q[0]}", q);
    q = {a, b};
    t(q, b, q[0]);
    show("q={b,r}, r=q[0]", q);
    $finish;
  end
endmodule
"#, 100).expect("evaluate associative operands");
    let actual = sim
        .output
        .iter()
        .flat_map(|entry| entry.message.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ");
    let expected = [
        "p={q[1],q[0]} size=2 [0]={ 5:50 } [1]={ 1:10 2:20 }",
        "q={q[1],q[0]} size=2 [0]={ 5:50 } [1]={ 1:10 2:20 }",
        "q={b,r}, r=q[0] size=2 [0]={ 5:50 } [1]={ 1:10 2:20 }",
    ]
    .join(" ");
    assert_eq!(actual, expected);
}

/// IEEE 1800-2023 §7.6, §10.10.
#[test]
fn assoc_concat_uses_the_declared_outer_direction() {
    let sim = xezim::simulate(r#"
module top;
  int asc[0:1][int];
  int dsc[1:0][int];
  int pat[1:0][int];
  int sc[1:0];
  int a[int], b[int];
  initial begin
    a[1] = 10;
    b[2] = 20;
    asc = {a, b};
    dsc = {a, b};
    pat = '{a, b};
    sc = {7, 8};
    $display("asc[0] has key1=%0d, asc[1] has key2=%0d", asc[0].exists(1), asc[1].exists(2));
    $display("dsc[1] has key1=%0d, dsc[0] has key2=%0d", dsc[1].exists(1), dsc[0].exists(2));
    $display("pat[1] has key1=%0d, pat[0] has key2=%0d", pat[1].exists(1), pat[0].exists(2));
    $display("sc[1]=%0d sc[0]=%0d", sc[1], sc[0]);
    $finish;
  end
endmodule
"#, 100).expect("evaluate associative operands");
    let actual: Vec<_> = sim.output.iter().map(|entry| entry.message.trim()).collect();
    assert_eq!(actual, [
            "asc[0] has key1=1, asc[1] has key2=1",
            "dsc[1] has key1=1, dsc[0] has key2=1",
            "pat[1] has key1=1, pat[0] has key2=1",
            "sc[1]=7 sc[0]=8",
    ]);
}

/// IEEE 1800-2023 §10.10, §13.4.1: a method called through another
/// function contributes all elements of its returned queue.
#[test]
fn concat_reads_queue_returned_through_call_receiver() {
    let sim = xezim::simulate(r#"
// A call returning a queue contributes its elements to an unpacked array
// concatenation (IEEE 1800-2023 §10.10, §13.4.1).
module top;
  typedef int iq_t[$];
  class C;
    int ql[$];
    function iq_t get_q(); return ql; endfunction
  endclass
  C obj;
  int qa[$], errors;
  function C get_obj(); return obj; endfunction

  task automatic check(string name, bit ok, string got);
    if (ok) $display("ok   %s", name);
    else begin $display("FAIL %s: %s", name, got); errors++; end
  endtask

  initial begin
    obj = new; obj.ql = {7, 8};

    qa = {obj.get_q(), 9};
    check("{obj.get_q(), 9} is '{7, 8, 9}",
          qa.size() == 3 && qa[0] == 7 && qa[1] == 8 && qa[2] == 9, $sformatf("%p", qa));

    qa = {get_obj().get_q(), 9};
    check("{get_obj().get_q(), 9} is '{7, 8, 9}",
          qa.size() == 3 && qa[0] == 7 && qa[1] == 8 && qa[2] == 9, $sformatf("%p", qa));

    qa = {get_obj().get_q()};
    check("{get_obj().get_q()} is '{7, 8}",
          qa.size() == 2 && qa[0] == 7 && qa[1] == 8, $sformatf("%p", qa));

    if (errors == 0) $display("PASS"); else $display("FAIL");
    $finish;
  end
endmodule
"#, 100).expect("evaluate queue-returning method");
    let actual: Vec<_> = sim.output.iter().map(|entry| entry.message.trim()).collect();
    assert_eq!(actual.last(), Some(&"PASS"), "{actual:?}");
}
