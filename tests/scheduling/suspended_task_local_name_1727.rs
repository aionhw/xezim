//! §6.21, §13.3, §13.5.1, #1727: a process block's local has no call frame,
//! so it is typed by the tables keyed by its bare name. A task (of the
//! module, a package or a class) with a same-named local or formal, sitting
//! suspended in another process, has its own type installed there: writes to
//! the process local, the copy-back of an `output`/`inout` actual included,
//! were fitted to the task local's width, sign and type. Such a process local
//! now gets storage of its own, as one shadowing a module item does.
//! Expected values checked on the reference simulator.

fn lines(src: &str) -> Vec<String> {
    let out = xezim::simulate(src, 1000).expect("simulate");
    out.output.iter().map(|l| l.message.clone()).collect()
}

fn expect(src: &str, want: &[&str]) {
    let got = lines(src);
    for w in want {
        assert!(got.iter().any(|g| g == w), "missing {w:?} in {got:?}");
    }
}

#[test]
fn output_copy_back_while_another_task_holds_the_name() {
    expect(
        r#"
module tb;
  task automatic a(output bit ok, output longint fe);
    longint sp;
    sp = 400;
    fe = sp + 101;
    #5;
    ok = 1;
  endtask
  task automatic b();
    bit pe, fe;
    fe = 0;
    #20;
  endtask
  initial begin : mon
    longint fe;
    bit ok;
    fork b(); join_none
    #1;
    a(ok, fe);
    $display("fe = %0d (expected 501)", fe);
    $finish;
  end
endmodule
"#,
        &["fe = 501 (expected 501)"],
    );
}

#[test]
fn copy_back_shapes_while_another_task_holds_the_names() {
    expect(
        r#"
typedef struct packed { longint m; } s_t;
module tb;
  task automatic hold();
    bit fe, x, s, q, r;
    fe = 0; x = 0; s = 0; q = 0; r = 0;
    #100;
  endtask
  task automatic put(output longint o);
    #1;
    o = 64'h1_0000_0005;
  endtask
  task automatic inc(inout longint fe);
    #1;
    fe = fe + 64'h1_0000_0000;
  endtask
  function automatic void fput(output longint fe);
    fe = 64'h1_0000_0006;
  endfunction
  task automatic rec(input int n, output longint fe);
    longint t;
    if (n == 0) begin #1; fe = 64'h1_0000_0000; end
    else begin rec(n - 1, t); fe = t + 1; end
  endtask
  initial begin
    longint fe, r;
    longint x[3];
    s_t s;
    longint q[$];
    q.push_back(0);
    fork hold(); join_none
    #1;
    put(fe);   $display("output fe=%h", fe);
    fe = 64'h2_0000_0000;
    inc(fe);   $display("inout fe=%h", fe);
    fput(r);   $display("function output r=%h", r);
    put(x[1]); $display("element x[1]=%h", x[1]);
    put(s.m);  $display("member s.m=%h", s.m);
    put(q[0]); $display("queue q[0]=%h", q[0]);
    rec(3, fe); $display("recursion fe=%h", fe);
    $finish;
  end
endmodule
"#,
        &[
            "output fe=0000000100000005",
            "inout fe=0000000300000000",
            "function output r=0000000100000006",
            "element x[1]=0000000100000005",
            "member s.m=0000000100000005",
            "queue q[0]=0000000100000005",
            "recursion fe=0000000100000003",
        ],
    );
}

#[test]
fn process_locals_keep_their_types_while_a_task_is_suspended() {
    expect(
        r#"
module tb;
  typedef struct packed { byte a; byte b; } ab_t;
  task automatic hold();
    bit v, i, r, s, p, q, x;
    v = 0; i = 0; r = 0; s = 0; p = 0; q = 0; x = 0;
    #50;
  endtask
  initial begin : mon
    longint v;
    int i;
    real r;
    string s;
    ab_t p;
    int q[$];
    int x;
    fork hold(); join_none
    #1;
    v = 501;
    v += 1;
    i = -5;
    i = i - 300;
    r = 2.5;
    s = "hello world";
    p.a = 8'h12;
    p.b = 8'h34;
    q.push_back(300);
    q.push_back(4);
    void'(std::randomize(x) with { x inside {[100:105]}; });
    $display("v=%0d i=%0d r=%0.2f s=%s", v, i, r, s);
    $display("p=%h q=%p size=%0d x_in_range=%0d", p, q, q.size(), x >= 100 && x <= 105);
    $finish;
  end
endmodule
"#,
        &[
            "v=502 i=-305 r=2.50 s=hello world",
            "p=1234 q='{300, 4} size=2 x_in_range=1",
        ],
    );
}

#[test]
fn unnamed_always_class_task_and_package_task_frames() {
    expect(
        r#"
class K;
  task run();
    bit c;
    c = 0;
    #50;
  endtask
endclass
package pk;
  task automatic run();
    bit d;
    d = 0;
    #50;
  endtask
endpackage
module tb;
  bit tick;
  task hold();
    bit a, b;
    a = 0; b = 0;
    #50;
  endtask
  initial begin
    longint a;
    fork hold(); join_none
    #1;
    a = 64'h1_0000_0003;
    $display("unnamed a=%h", a);
  end
  always @(posedge tick) begin
    longint b;
    b = 64'h1_0000_0004;
    $display("always b=%h", b);
  end
  initial begin : withclass
    K k;
    longint c;
    k = new;
    fork k.run(); join_none
    #2;
    c = 64'h1_0000_0005;
    $display("class task c=%h", c);
  end
  initial begin : withpkg
    longint d;
    fork pk::run(); join_none
    #3;
    d = 64'h1_0000_0006;
    $display("package task d=%h", d);
    tick = 1;
    #1 $finish;
  end
endmodule
"#,
        &[
            "unnamed a=0000000100000003",
            "class task c=0000000100000005",
            "package task d=0000000100000006",
            "always b=0000000100000004",
        ],
    );
}

#[test]
fn instance_process_local_under_its_own_task() {
    expect(
        r#"
module sub;
  task automatic hold();
    bit fe;
    fe = 0;
    #50;
  endtask
  initial begin : mon
    longint fe;
    fork hold(); join_none
    #1;
    fe = 501;
    $display("%m fe=%0d", fe);
  end
endmodule
module tb;
  sub u1();
  initial #5 $finish;
endmodule
"#,
        &["tb.u1.mon fe=501"],
    );
}

/// §24.3: two initial blocks of a program are processes of their own, so a
/// same-named local is one variable each, and a program task's local does
/// not type them either.
#[test]
fn program_block_locals() {
    expect(
        r#"
program pg;
  task b();
    bit fe;
    fe = 0;
    #20;
  endtask
  initial begin : a
    bit [3:0] v;
    v = 4'hf;
    #2;
    $display("program a v = %0d", v);
  end
  initial begin : c
    longint v;
    longint fe;
    fork b(); join_none
    #1;
    v = 501;
    fe = 64'h1_0000_0007;
    $display("program c v = %0d fe = %h", v, fe);
  end
endprogram
module tb;
  pg p();
  initial #10 $finish;
endmodule
"#,
        &[
            "program c v = 501 fe = 0000000100000007",
            "program a v = 15",
        ],
    );
}
