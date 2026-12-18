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

/// §7.10.1, §10.10, §11.3.2: an operand that reads a member through a select
/// with a side effect (`objs[$ - next_off()].v`, `objs[k++].v`) evaluates the
/// select once, with `$` the last index of the queue it selects from. The
/// lookups that try the operand as an array had each evaluated the select
/// again, so the call ran twice and `objs[k++].v` read the next element.
/// Expected values checked on Verilator 5.046.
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
