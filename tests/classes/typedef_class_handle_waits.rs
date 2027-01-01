//! IEEE 1800-2023 §6.18, §9.4.2: a handle declared through a typedef of a
//! class is waited on like one declared with the class's name. A block whose
//! wait was compiled watched the handle and not the member, and never woke.
use super::check_output::check;

#[test]
fn a_member_of_a_typedef_handle_wakes_the_wait() {
    check(
        r#"module t;
  class P; event m, f[2]; int x, y; endclass
  typedef P pe;
  typedef pe pe2;
  pe p = new, q = new;
  pe2 r = new;
  initial begin @(p.m); $display("event %0t", $time); end
  initial begin @(p.f[1]); $display("element %0t", $time); end
  initial begin @(p.x); $display("value %0t", $time); end
  initial begin @(posedge p.y); $display("edge %0t", $time); end
  initial begin @(q.x or r.x); $display("either %0t", $time); end
  initial begin @(r.m); $display("typedef of a typedef %0t", $time); end
  initial begin
    #1 ->p.m;
    #1 ->p.f[1];
    #1 p.x = 5;
    #1 p.y = 1;
    #1 r.x = 5;
    #1 ->r.m;
  end
endmodule"#,
        &[
            "event 1",
            "element 2",
            "value 3",
            "edge 4",
            "either 5",
            "typedef of a typedef 6",
        ],
    );
}

#[test]
fn a_static_member_named_through_a_typedef_wakes_the_wait() {
    check(
        r#"module t;
  class P; static event s; static int sx; endclass
  typedef P pe;
  initial begin @(pe::s); $display("static event %0t", $time); end
  initial begin @(pe::sx); $display("static value %0t", $time); end
  initial begin
    #1 ->P::s;
    #1 P::sx = 3;
  end
endmodule"#,
        &["static event 1", "static value 2"],
    );
}
