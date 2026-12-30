//! §6.21, §13.3.1: a struct formal or local of a task that waits is its own
//! variable. Other processes see the module variable of the same name, and
//! other activations of the task have their own.
use xezim::simulate;

fn check(src: &str, expected: &[&str]) {
    let sim = simulate(src, 1_000).expect("simulate failed");
    let msgs: Vec<String> = sim.output.iter().map(|o| o.message.clone()).collect();
    assert_eq!(msgs, expected);
}

#[test]
fn module_variable_of_the_same_name() {
    check(
        r#"module t;
  typedef struct { int d[$]; int a[string]; int g[$][$]; } st;
  st v, w; int size, seen; event go;
  always_comb size = v.d.size();
  class C;
    task read(st v); #2 seen = v.d.size(); endtask
    task grow(st v); v.d.push_back(8); #2 v.d.push_back(9); #2 $display("grow %p", v.d); endtask
    task back(inout st v); #2 v.d.push_back(5); v.a["z"] = 1; #2; endtask
    task own(); st v; v.d.push_back(77); #2 $display("own %p", v.d); endtask
    task event_wait(st v); @go $display("event %p", v.d); endtask
    task size_wait(st v);
      fork #2 v.d.push_back(1); join_none
      wait (v.d.size() == 2) $display("wait %0t %p", $time, v.d);
    endtask
    task outer(st v); v.d.push_back(1); grow(v); $display("outer %p", v.d); endtask
  endclass
  task automatic mread(st v); #2 seen = v.d.size(); endtask
  C c;
  task init();
    v.d = '{1,2}; v.a.delete(); v.a["m"] = 1; v.g = '{'{1},'{2,3}};
    w.d = '{7}; w.a.delete(); w.g = '{'{4}}; seen = 0;
  endtask
  task other(string what);
    #1 $display("%s sees %p %0d", what, v, size);
    v.d.push_back(3);
  endtask
  initial begin
    c = new;
    init(); fork c.read(w); other("read"); join $display("%p %0d %0d", v.d, size, seen);
    init(); fork mread(w); other("mread"); join $display("%p %0d %0d", v.d, size, seen);
    init(); fork c.grow(w); other("grow"); join $display("%p %0d", v.d, size);
    init(); fork c.back(w); other("back"); join $display("%p %p %p", v.d, w.d, w.a);
    init(); fork c.own(); other("own"); join $display("%p", v.d);
    init(); fork c.event_wait(w); begin other("event"); ->go; end join $display("%p", v.d);
    init(); fork c.size_wait(w); other("wait"); join $display("%p", v.d);
    init(); fork c.outer(w); other("outer"); join $display("%p", v.d);
  end
endmodule"#,
        &[
            "read sees '{d:'{1, 2}, a:'{\"m\":1}, g:'{'{1}, '{2, 3}}} 2",
            "'{1, 2, 3} 3 1",
            "mread sees '{d:'{1, 2}, a:'{\"m\":1}, g:'{'{1}, '{2, 3}}} 2",
            "'{1, 2, 3} 3 1",
            "grow sees '{d:'{1, 2}, a:'{\"m\":1}, g:'{'{1}, '{2, 3}}} 2",
            "grow '{7, 8, 9}",
            "'{1, 2, 3} 3",
            "back sees '{d:'{1, 2}, a:'{\"m\":1}, g:'{'{1}, '{2, 3}}} 2",
            "'{1, 2, 3} '{7, 5} '{\"z\":1}",
            "own sees '{d:'{1, 2}, a:'{\"m\":1}, g:'{'{1}, '{2, 3}}} 2",
            "own '{77}",
            "'{1, 2, 3}",
            "event sees '{d:'{1, 2}, a:'{\"m\":1}, g:'{'{1}, '{2, 3}}} 2",
            "event '{7}",
            "'{1, 2, 3}",
            "wait sees '{d:'{1, 2}, a:'{\"m\":1}, g:'{'{1}, '{2, 3}}} 2",
            "wait 17 '{7, 1}",
            "'{1, 2, 3}",
            "outer sees '{d:'{1, 2}, a:'{\"m\":1}, g:'{'{1}, '{2, 3}}} 2",
            "grow '{7, 1, 8, 9}",
            "outer '{7, 1}",
            "'{1, 2, 3}",
        ],
    );
}

#[test]
fn concurrent_activations_and_fork_children() {
    check(
        r#"module t;
  typedef struct { int d[$]; } st;
  st u, w;
  class C;
    task two(st p, int n); p.d.push_back(n); #2 p.d.push_back(n+1); #2 $display("two %p", p.d); endtask
    task joined(st p);
      fork #2 p.d.push_back(10); begin #4 p.d.push_back(20); $display("child %p", p.d); end join
      $display("joined %p", p.d);
    endtask
    task left(st p);
      fork begin #3 p.d.push_back(30); #3 $display("left child %p", p.d); end join_none
      #1 p.d.push_back(31); $display("left parent %p", p.d);
    endtask
  endclass
  task automatic mtwo(st p, int n); p.d.push_back(n); #2 $display("mtwo %p", p.d); endtask
  C c;
  initial begin
    c = new; w.d = '{7}; u.d = '{9};
    fork c.two(w, 100); #1 c.two(u, 200); join
    fork mtwo(w, 1); mtwo(u, 2); join
    fork c.joined(w); c.joined(u); join
    c.left(w); c.left(u); #10;
    $display("actuals %p %p", w.d, u.d);
  end
endmodule"#,
        &[
            "two '{7, 100, 101}",
            "two '{9, 200, 201}",
            "mtwo '{7, 1}",
            "mtwo '{9, 2}",
            "child '{7, 10, 20}",
            "child '{9, 10, 20}",
            "joined '{7, 10, 20}",
            "joined '{9, 10, 20}",
            "left parent '{7, 31}",
            "left parent '{9, 31}",
            "left child '{7, 31, 30}",
            "left child '{9, 31, 30}",
            "actuals '{7} '{9}",
        ],
    );
}
