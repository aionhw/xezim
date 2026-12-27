//! §7.4.6: a write outside the declared range of a fixed-size array that is
//! local to a block or subroutine, or a formal argument, is ignored. The
//! write used to create the missing element, so a later read of the same
//! index returned the value.
use xezim::simulate;

fn messages(body: &str) -> Vec<String> {
    let sim = simulate(&format!("module t;{body}\nendmodule"), 1_000).expect("simulate failed");
    sim.output.iter().map(|o| o.message.clone()).collect()
}

#[test]
fn block_local_array_out_of_range_write_is_ignored() {
    let msgs = messages(
        "
  int k = 3; integer x;
  initial begin
    begin automatic int l[3]; l[k] = 7; l[2] = 4; $display(\"int %0d %0d\", l[k], l[2]); end
    begin static int l[3]; l[k] = 7; $display(\"static %0d\", l[k]); end
    begin automatic string l[3]; l[k] = \"bad\"; l[2] = \"ok\"; $display(\"string [%s] [%s]\", l[k], l[2]); end
    begin automatic int l[2:4]; l[1] = 7; l[5] = 7; l[4] = 3; $display(\"range %0d %0d %0d\", l[1], l[5], l[4]); end
    begin automatic int l[-2:2]; l[-3] = 7; l[3] = 7; l[-2] = 3; $display(\"negative %0d %0d %0d\", l[-3], l[3], l[-2]); end
    begin automatic int l[3]; l[0] = 1; l[x] = 7; $display(\"unknown %0d\", l[0]); end
  end",
    );
    assert_eq!(
        msgs,
        ["int 0 4", "static 0", "string [] [ok]", "range 0 0 3", "negative 0 0 3", "unknown 1"]
    );
}

#[test]
fn subroutine_local_array_out_of_range_write_is_ignored() {
    let msgs = messages(
        "
  class C;
    function int asc(int k); int l[2:4]; l[k] = 7; l[4] = 3; return l[k] * 10 + l[4]; endfunction
    function int desc(int k); int l[7:4]; l[k] = 7; l[7] = 3; return l[k] * 10 + l[7]; endfunction
    function string str(int k); string l[3]; l[k] = \"bad\"; return {l[k], \"!\"}; endfunction
    function int inc(int k); int l[3]; l[k]++; l[k] += 4; return l[k]; endfunction
    function int formal(int a[3], int k); a[k] = 7; return a[k]; endfunction
    task delayed(int k, output int r); int l[3]; l[k] = 7; #1 r = l[k]; endtask
  endclass
  function automatic int fn(int k); int l[3]; l[k] = 7; return l[k]; endfunction
  C c; int r; int a[3];
  initial begin
    c = new;
    $display(\"asc %0d %0d %0d\", c.asc(1), c.asc(5), c.asc(2));
    $display(\"desc %0d %0d %0d\", c.desc(3), c.desc(8), c.desc(4));
    $display(\"str [%s] [%s]\", c.str(3), c.str(2));
    $display(\"inc %0d %0d\", c.inc(3), c.inc(2));
    $display(\"formal %0d %0d\", c.formal(a, 3), c.formal(a, 2));
    c.delayed(3, r); $display(\"task %0d\", r);
    $display(\"function %0d %0d\", fn(3), fn(2));
  end",
    );
    assert_eq!(
        msgs,
        [
            "asc 3 3 73",
            "desc 3 3 73",
            "str [!] [bad!]",
            "inc 0 5",
            "formal 0 7",
            "task 0",
            "function 0 7",
        ]
    );
}
