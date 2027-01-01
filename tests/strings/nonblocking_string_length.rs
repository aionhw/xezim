//! §6.16, §10.4.2: a nonblocking assignment to a `string` takes the length of
//! the new text. A class property, a static property or a local kept the
//! length of its present text, so `s <= "hello"` on an empty property stored
//! `ello`.
fn check(src: &str, expected: &[&str]) {
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| !m.starts_with("Simulation"))
        .collect();
    assert_eq!(lines, expected);
}

#[test]
fn properties_keep_the_whole_text() {
    check(
        r#"module t;
  class P;
    string s; static string ss; string a[2];
    task go();
      s <= "hello"; ss <= "world"; this.a[1] <= "element";
      #1 $display("%s %s %s", s, ss, a[1]);
      this.s <= "a longer piece of text"; P::ss <= "scoped";
      #1 $display("%s|%0d|%s", s, s.len(), ss);
      s <= "hi"; ss <= "";
      #1 $display("%s|%0d|%0d", s, s.len(), ss.len());
    endtask
  endclass
  class Q; P p[2]; function new(); p[0] = new; p[1] = new; endfunction endclass
  initial begin
    Q q = new;
    q.p[0].go();
    q.p[1].s <= "outside"; q.p[1].s <= #3 "delayed";
    #1 $display("%s", q.p[1].s);
    #3 $display("%s", q.p[1].s);
  end
endmodule"#,
        &[
            "hello world element",
            "a longer piece of text|22|scoped",
            "hi|2|0",
            "outside",
            "delayed",
        ],
    );
}

#[test]
fn locals_keep_the_whole_text() {
    check(
        r#"module t;
  task automatic go(); string l; l <= "in a task"; #1 $display("%s", l); endtask
  initial begin
    string l;
    l = "x";
    l <= "in a block";
    #1 $display("%s", l);
    go();
  end
endmodule"#,
        &["in a block", "in a task"],
    );
}
