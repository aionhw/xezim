//! §12.4 and §13.5: condition audits must not repeat a call's copy-out.

use xezim::simulate;

#[test]
fn process_if_calls_with_writable_formals_run_once() {
    let sv = r#"
function automatic int bump(ref int n);
    n++;
    return n;
endfunction
function automatic int copy_increment(input int current, output int next);
    next = current + 1;
    return next;
endfunction
module top;
    int n = 0;
    int hit, iter;
    initial begin
        if (bump(n) == 1) #1 hit = 1; else hit = -1;
        $display("T|ref=%0d branch=%0d", n, hit);
        if (copy_increment(n, n) == 2) hit = 2; else hit = -2;
        $display("T|output=%0d branch=%0d", n, hit);
        for (iter = 0; iter < 6; iter++)
            if (bump(n) != iter + 3) $display("T|unexpected");
        $display("T|loop=%0d", n);
    end
endmodule
"#;
    let result = simulate(sv, 100).unwrap();
    let rows: Vec<_> = result
        .output
        .iter()
        .map(|output| output.message.trim_end())
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(rows, ["T|ref=1 branch=1", "T|output=2 branch=2", "T|loop=8"]);
}
