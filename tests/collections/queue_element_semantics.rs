fn check(src: &str, expected: &[&str]) {
    let result = xezim::simulate(src, 10_000).unwrap();
    let messages: Vec<_> = result.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(messages, expected);
}

/// IEEE 1800 §7.10.1, §10.9.2 (#2777).
#[test]
fn struct_append() {
    check(
        r#"
module top;
  typedef struct { int x; int y; } st;
  st a[$], b[$], v;
  initial begin
    v.x = 1; v.y = 2;
    a[0] = v;         $display("variable %0d", a.size());
    b[0] = '{3, 4};   $display("pattern %0d", b.size());
    a.push_back(v); a[1] = v; $display("second %0d", a.size());
    a[a.size()] = '{5, 6};
    $display("fields %0d %0d %0d %0d %0d %0d %0d", a[0].x, a[0].y,
             b[0].x, b[0].y, a[2].x, a[2].y, a.size());
    $finish;
  end
endmodule
"#,
        &[
            "variable 1",
            "pattern 1",
            "second 2",
            "fields 1 2 3 4 5 6 3",
        ],
    );
}

/// IEEE 1800 §13.5.1, §7.10.1 (#2778).
#[test]
fn copied_queue() {
    check(
        r#"
module top;
  int a[$], b[$], c[$];
  function automatic void idx(inout int q[$]); q[1] = 5; $display("inside %0d", q.size()); endfunction
  function automatic void push(inout int q[$]); q.push_back(5); endfunction
  function automatic int in(input int q[$]); q[1] = 6; return q.size(); endfunction
  initial begin
    a = '{1}; idx(a);  $display("index %0d", a.size());
    b = '{1}; push(b); $display("push_back %0d", b.size());
    c = '{1}; $display("input %0d", in(c));
    $display("caller %0d %0d", c.size(), a[1]);
    $finish;
  end
endmodule
"#,
        &[
            "inside 2",
            "index 2",
            "push_back 2",
            "input 2",
            "caller 1 5",
        ],
    );
}

/// IEEE 1800 §13.5.2 (#2779).
#[test]
fn interface_ref() {
    check(
        r#"
interface ifc; int q[$]; endinterface
module top;
  ifc i0();
  function automatic void none(ref int q[$]); $display("inside %0d", q.size()); endfunction
  function automatic void push(ref int q[$]); q.push_back(6); endfunction
  initial begin
    i0.q = '{1}; none(i0.q); $display("untouched %0d", i0.q.size());
    i0.q = '{1}; push(i0.q); $display("push %0d", i0.q.size());
    $display("values %0d %0d", i0.q[0], i0.q[1]);
    $finish;
  end
endmodule
"#,
        &["inside 1", "untouched 1", "push 2", "values 1 6"],
    );
}

/// IEEE 1800 §7.4.5, §10.7 (#2780).
#[test]
fn nested_width() {
    check(
        r#"
module top;
  int q[$][$], d[][], f[2][2], n, t;
  initial begin
    q = '{'{1, 2}};
    d = new[1]; d[0] = new[2];
    n = $sscanf("7", "%d", q[0][0]); $display("sscanf %0d", q[0][0]);
    {q[0][1], t} = {32'd6, 32'd1};   $display("queue %0d %0d", q[0][1], t);
    {t, q[0][1]} = {32'd5, 32'd6};   $display("queue last %0d %0d", t, q[0][1]);
    {d[0][1], t} = {32'd6, 32'd1};   $display("dynamic array %0d %0d", d[0][1], t);
    {f[0][1], t} = {32'd6, 32'd1};   $display("fixed array %0d %0d", f[0][1], t);
    $finish;
  end
endmodule
"#,
        &[
            "sscanf 7",
            "queue 6 1",
            "queue last 5 6",
            "dynamic array 6 1",
            "fixed array 6 1",
        ],
    );
}

/// §7.10.1, §13.5.1: evaluate the index before growing the copied queue.
#[test]
fn bounded_literal_and_slice() {
    check(
        r#"
module top;
  function automatic int add(input int q[$:1]);
    q[q.size()] = 2;
    q[q.size()] = 3;
    return q.size()*10 + q[1];
  endfunction
  int q[$];
  initial begin
    q = '{1, 4};
    $display("%0d %0d %0d", add('{1}), add(q[0:0]), q[1]);
  end
endmodule
"#,
        &["22 22 4"],
    );
}

/// §7.10.1, §13.5.2: local storage and ref aliases both receive the fields (#2777).
#[test]
fn local_and_ref_struct_append() {
    check(
        r#"
module top;
  typedef struct { int x; int y; } st;
  st a[$];
  function automatic void add(ref st q[$]);
    st v;
    v.x=3; v.y=4;
    q[0]=v;
    $display("ref %0d %0d %0d",q.size(),q[0].x,q[0].y);
  endfunction
  function automatic void local_add();
    st q[$];
    q[0]='{5,6};
    $display("local %0d %0d %0d",q.size(),q[0].x,q[0].y);
  endfunction
  initial begin
    add(a);
    $display("caller %0d %0d %0d",a.size(),a[0].x,a[0].y);
    local_add();
  end
endmodule
"#,
        &["ref 1 3 4", "caller 1 3 4", "local 1 5 6"],
    );
}

/// §13.5: a same-named module array must not supply the size of a class member.
#[test]
fn object_array_formal_uses_its_own_length() {
    check(
        r#"
module top;
  class C; int a[]; endclass
  C obj = new;
  int a[];
  function automatic void inspect(input int a[]);
    $display("%0d %0d", a.size(), a[0]);
  endfunction
  initial begin
    a = '{1, 2, 3};
    obj.a = '{9};
    inspect(a);
    inspect(obj.a);
    inspect(a);
  end
endmodule
"#,
        &["3 1", "1 9", "3 1"],
    );
}
