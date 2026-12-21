//! §15.4.2, §6.16 — a `mailbox #(string)` message delivered into a
//! `string` variable.
//!
//! Delivery resized the queued value to the destination's inferred width.
//! A `string` is dynamically sized, so that width is not the variable's
//! capacity: for a subroutine local it was the width of the local's
//! CURRENT contents (an empty local resized the message to one bit and
//! silently delivered `""`), for a class property a 32-bit default (only
//! the last four characters survived), and for a module variable the
//! fixed signal width. The message must arrive whole in every case.

use xezim::simulate;

fn lines(src: &str) -> Vec<String> {
    let sim = simulate(src, 1000).expect("sim");
    sim.output
        .iter()
        .filter(|o| o.message.starts_with("T "))
        .map(|o| o.message.clone())
        .collect()
}

/// The reported case: `put` from one class task, blocking `get` into an
/// empty task-local `string` in another, across a delay.
#[test]
fn get_into_an_empty_task_local_string() {
    let src = "\
typedef mailbox #(string) s_mbox;\n\
class comp1; s_mbox names;\n\
  task send(); string s = $sformatf(\"name_%0d\", 0); #1 names.put(s); endtask\n\
endclass\n\
class comp2; s_mbox list;\n\
  task receive();\n\
    string s;\n\
    list.get(s);\n\
    $display(\"T got=[%s] len=%0d\", s, s.len());\n\
  endtask\n\
endclass\n\
module t; s_mbox m = new(); comp1 c1 = new(); comp2 c2 = new();\n\
  initial begin c1.names = m; c2.list = m; fork c1.send(); c2.receive(); join end\n\
endmodule";
    assert_eq!(lines(src), vec!["T got=[name_0] len=6"]);
}

/// The destination's current contents must not bound the message: a local
/// holding a shorter string, a class property, a handle-qualified
/// property, and a module variable all take a long message whole, through
/// `peek`, `try_get` and `get` alike.
#[test]
fn a_long_message_arrives_whole_in_every_string_destination() {
    let src = "\
class holder; string s; endclass\n\
class comp2;\n\
  mailbox #(string) list;\n\
  string member;\n\
  task receive();\n\
    string s = \"x\";\n\
    list.peek(s);\n\
    $display(\"T peek=[%s] len=%0d\", s, s.len());\n\
    s = \"\";\n\
    void'(list.try_peek(s));\n\
    $display(\"T trypeek=[%s] len=%0d\", s, s.len());\n\
    s = \"\";\n\
    void'(list.try_get(s));\n\
    $display(\"T try=[%s] len=%0d num=%0d\", s, s.len(), list.num());\n\
    list.put(\"a_very_long_string_message_here_0123456789\");\n\
    list.get(member);\n\
    $display(\"T member=[%s] len=%0d\", member, member.len());\n\
  endtask\n\
endclass\n\
module t;\n\
  mailbox #(string) m = new();\n\
  comp2 c2 = new();\n\
  holder h = new();\n\
  string modvar;\n\
  string big;\n\
  initial begin\n\
    c2.list = m;\n\
    m.put(\"a_very_long_string_message_here_0123456789\");\n\
    c2.receive();\n\
    m.put(\"a_very_long_string_message_here_0123456789\");\n\
    m.get(h.s);\n\
    $display(\"T prop=[%s] len=%0d\", h.s, h.s.len());\n\
    big = \"\";\n\
    for (int i = 0; i < 50; i++) big = {big, \"abcd\"};\n\
    m.put(big);\n\
    m.get(modvar);\n\
    $display(\"T module len=%0d eq=%0d\", modvar.len(), modvar == big);\n\
  end\n\
endmodule";
    assert_eq!(
        lines(src),
        vec![
            "T peek=[a_very_long_string_message_here_0123456789] len=42",
            "T trypeek=[a_very_long_string_message_here_0123456789] len=42",
            "T try=[a_very_long_string_message_here_0123456789] len=42 num=0",
            "T member=[a_very_long_string_message_here_0123456789] len=42",
            "T prop=[a_very_long_string_message_here_0123456789] len=42",
            "T module len=200 eq=1",
        ]
    );
}

/// A typedef'd `string`, a type parameter bound to `string`, and an
/// untyped mailbox all deliver into an empty local whole.
#[test]
fn typedef_type_parameter_and_untyped_destinations() {
    let src = "\
typedef string str_t;\n\
class box #(type T = string);\n\
  mailbox #(T) m = new();\n\
  task receive();\n\
    T s;\n\
    m.get(s);\n\
    $display(\"T param=[%s] len=%0d\", s, s.len());\n\
  endtask\n\
endclass\n\
module t;\n\
  mailbox #(str_t) mt = new();\n\
  mailbox mu = new();\n\
  box #(string) b = new();\n\
  initial begin\n\
    str_t a;\n\
    string c;\n\
    mt.put(\"name_0\"); mt.get(a);\n\
    $display(\"T typedef=[%s] len=%0d\", a, a.len());\n\
    mu.put(\"name_0\"); mu.get(c);\n\
    $display(\"T untyped=[%s] len=%0d\", c, c.len());\n\
    b.m.put(\"name_0\"); b.receive();\n\
  end\n\
endmodule";
    assert_eq!(
        lines(src),
        vec![
            "T typedef=[name_0] len=6",
            "T untyped=[name_0] len=6",
            "T param=[name_0] len=6",
        ]
    );
}

/// CONTROL: integral destinations still truncate/extend per assignment
/// semantics, and an integral message into a `string` still drops its
/// leading NUL bytes (§6.16).
#[test]
fn integral_destinations_still_resize() {
    let src = "\
module t;\n\
  mailbox m = new();\n\
  bit [15:0] narrow;\n\
  bit [63:0] wide;\n\
  string s;\n\
  initial begin\n\
    m.put(\"name_0\"); m.get(narrow);\n\
    $display(\"T narrow=%h\", narrow);\n\
    m.put(\"name_0\"); m.get(wide);\n\
    $display(\"T wide=%h\", wide);\n\
    m.put(32'h00414243); m.get(s);\n\
    $display(\"T fromint=[%s] len=%0d\", s, s.len());\n\
  end\n\
endmodule";
    assert_eq!(
        lines(src),
        vec![
            "T narrow=5f30",
            "T wide=00006e616d655f30",
            "T fromint=[ABC] len=3"
        ]
    );
}

/// A longer current contents must not survive a shorter or empty
/// message: delivery replaces the whole string (§6.16, §15.4.2).
#[test]
fn a_shorter_or_empty_message_replaces_a_longer_string() {
    let src = "\
module t;\n\
  mailbox #(string) m = new();\n\
  string s;\n\
  initial begin\n\
    s = \"a_very_long_current_value_0123456789\";\n\
    m.put(\"\"); m.get(s);\n\
    $display(\"T empty=[%s] len=%0d\", s, s.len());\n\
    s = \"a_very_long_current_value_0123456789\";\n\
    m.put(\"hi\"); m.peek(s);\n\
    $display(\"T short=[%s] len=%0d num=%0d\", s, s.len(), m.num());\n\
    s = \"a_very_long_current_value_0123456789\";\n\
    void'(m.try_get(s));\n\
    $display(\"T tryshort=[%s] len=%0d num=%0d\", s, s.len(), m.num());\n\
  end\n\
endmodule";
    assert_eq!(
        lines(src),
        vec![
            "T empty=[] len=0",
            "T short=[hi] len=2 num=1",
            "T tryshort=[hi] len=2 num=0",
        ]
    );
}

/// A blocked `peek` (empty box, message arrives after a delay) delivers
/// whole and leaves the message queued for the following `get`.
#[test]
fn blocked_peek_across_a_delay() {
    let src = "\
class comp;\n\
  mailbox #(string) list;\n\
  task receive();\n\
    string s;\n\
    list.peek(s);\n\
    $display(\"T peek=[%s] len=%0d num=%0d\", s, s.len(), list.num());\n\
    s = \"\";\n\
    list.get(s);\n\
    $display(\"T get=[%s] len=%0d num=%0d\", s, s.len(), list.num());\n\
  endtask\n\
endclass\n\
module t; mailbox #(string) m = new(); comp c = new();\n\
  initial begin\n\
    c.list = m;\n\
    fork\n\
      c.receive();\n\
      begin #5 m.put(\"name_0\"); end\n\
    join\n\
  end\n\
endmodule";
    assert_eq!(
        lines(src),
        vec!["T peek=[name_0] len=6 num=1", "T get=[name_0] len=6 num=0"]
    );
}

/// Delivery into a string queue element, fixed-array element, associative
/// element, and struct member.
#[test]
fn delivery_into_string_elements_and_struct_member() {
    let src = "\
typedef struct { string s; int n; } rec_t;\n\
module t;\n\
  mailbox #(string) m = new();\n\
  string q[$];\n\
  string arr[2];\n\
  string aa[string];\n\
  rec_t st;\n\
  initial begin\n\
    q.push_back(\"x\");\n\
    m.put(\"a_very_long_string_message_here_0123456789\"); m.get(q[0]);\n\
    $display(\"T q=[%s] len=%0d\", q[0], q[0].len());\n\
    m.put(\"name_0\"); m.get(arr[1]);\n\
    $display(\"T arr=[%s] len=%0d\", arr[1], arr[1].len());\n\
    m.put(\"name_1\"); m.get(aa[\"k\"]);\n\
    $display(\"T aa=[%s] len=%0d\", aa[\"k\"], aa[\"k\"].len());\n\
    st.n = 7;\n\
    m.put(\"name_2\"); m.get(st.s);\n\
    $display(\"T st=[%s] len=%0d n=%0d\", st.s, st.s.len(), st.n);\n\
  end\n\
endmodule";
    assert_eq!(
        lines(src),
        vec![
            "T q=[a_very_long_string_message_here_0123456789] len=42",
            "T arr=[name_0] len=6",
            "T aa=[name_1] len=6",
            "T st=[name_2] len=6 n=7",
        ]
    );
}

/// §6.16: an integral message delivered into a `string` drops every NUL
/// byte — embedded and trailing, not only leading — exactly as
/// `s = 32'h41004243` does. A message put as a `string` keeps its NULs:
/// they are content.
#[test]
fn integral_message_nuls_are_stripped_string_message_nuls_kept() {
    let src = "\
module t;\n\
  mailbox m = new();\n\
  string s;\n\
  string direct;\n\
  initial begin\n\
    direct = 32'h41004243;\n\
    m.put(32'h41004243); m.get(s);\n\
    $display(\"T embedded=[%s] len=%0d eq=%0d\", s, s.len(), s == direct);\n\
    m.put(32'h41424300); m.get(s);\n\
    $display(\"T trailing=[%s] len=%0d\", s, s.len());\n\
    m.put(32'h00414243); m.peek(s);\n\
    $display(\"T leading=[%s] len=%0d num=%0d\", s, s.len(), m.num());\n\
    m.get(s);\n\
    m.put($sformatf(\"A%uB\", 32'h0)); m.get(s);\n\
    $display(\"T kept len=%0d b0=%0d b1=%0d b5=%0d\", s.len(), s[0], s[1], s[5]);\n\
  end\n\
endmodule";
    assert_eq!(
        lines(src),
        vec![
            "T embedded=[ABC] len=3 eq=1",
            "T trailing=[ABC] len=3",
            "T leading=[ABC] len=3 num=1",
            "T kept len=6 b0=65 b1=0 b5=66",
        ]
    );
}
