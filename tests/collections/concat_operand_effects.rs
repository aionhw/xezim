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
