//! §12.7.1, §12.7.3: a loop variable is a new variable of its own type. The
//! index of a `foreach` is an `int` (an associative array's index type)
//! whatever the elements are, so `a[k] = new(k)` constructs; taking `k` for a
//! handle made it a shallow copy (§8.12) of an unrelated object.

use xezim::simulate;

const DESIGN: &str = r#"
module top;
  class item;
    int n; item next;
    function new(int n); this.n = n; endfunction
  endclass
  item fixed[3]; item q[$]; item da[]; item by_int[int]; item by_item[item]; item md[2][2];
  class box;
    item s[3];
    function void fill; foreach (s[k]) s[k] = new(k); endfunction
    task slow; foreach (s[k]) begin #1 s[k] = new(k); end endtask
    function void hidden;
      item k, c; k = new(9);
      foreach (s[k]) s[k] = new(k);
      c = new k; show(c.n);
    endfunction
    task hidden_slow;
      item k, c; k = new(9);
      foreach (s[k]) begin #1 s[k] = new(k); end
      c = new k; show(c.n);
    endtask
    function void in_for;
      item k, c; k = new(9);
      for (int k = 0; k < 3; k++) s[k] = new(k);
      c = new k; show(c.n);
    endfunction
    task in_for_slow;
      item k, c; k = new(9);
      for (int k = 0; k < 3; k++) begin #1 s[k] = new(k); end
      c = new k; show(c.n);
    endtask
    function void show(int k); $display("T|%0d: %0d %0d %0d", k, s[0].n, s[1].n, s[2].n); endfunction
  endclass
  box b;
  initial begin
    b = new;
    BODY
  end
endmodule
"#;

fn lines(body: &str) -> Vec<String> {
    simulate(&DESIGN.replace("BODY", body), 1000)
        .expect("simulate failed")
        .output
        .iter()
        .map(|o| o.message.clone())
        .filter(|l| l.starts_with("T|"))
        .collect()
}

#[test]
fn every_collection_kind_constructs() {
    for (fill, a, b, want) in [
        (
            "foreach (fixed[k]) fixed[k] = new(k);",
            "fixed[1]",
            "fixed[2]",
            "T|1 2",
        ),
        (
            "da = new[3]; foreach (da[k]) da[k] = new(k);",
            "da[1]",
            "da[2]",
            "T|1 2",
        ),
        (
            "repeat (3) q.push_back(null); foreach (q[k]) q[k] = new(k);",
            "q[1]",
            "q[2]",
            "T|1 2",
        ),
        (
            "by_int[1] = null; by_int[2] = null; foreach (by_int[k]) by_int[k] = new(k);",
            "by_int[1]",
            "by_int[2]",
            "T|1 2",
        ),
        (
            "foreach (md[i, j]) md[i][j] = new(j);",
            "md[0][1]",
            "md[1][0]",
            "T|1 0",
        ),
        (
            "foreach (md[i]) foreach (md[i][j]) md[i][j] = new(j);",
            "md[0][1]",
            "md[1][1]",
            "T|1 1",
        ),
    ] {
        let body = format!(r#"{fill} $display("T|%0d %0d", {a}.n, {b}.n);"#);
        assert_eq!(lines(&body), [want], "{body}");
    }
}

#[test]
fn a_hidden_handle_keeps_its_type_and_value() {
    for call in ["hidden", "hidden_slow", "in_for", "in_for_slow"] {
        assert_eq!(lines(&format!("b.{call}();")), ["T|9: 0 1 2"], "{call}");
    }
    for call in ["fill", "slow"] {
        assert_eq!(
            lines(&format!("b.{call}(); b.show(0);")),
            ["T|0: 0 1 2"],
            "{call}"
        );
    }
    for wait in ["", "#1"] {
        for head in ["foreach (fixed[k])", "for (int k = 0; k < 3; k++)"] {
            let out = lines(&format!(
                r#"begin
                  automatic item k = new(9);
                  {head} begin {wait} fixed[k] = new(k); end
                  $display("T|%0d %0d %0d %0d", k.n, fixed[0].n, fixed[1].n, fixed[2].n);
                end"#
            ));
            assert_eq!(out, ["T|9 0 1 2"], "{head} {wait}");
        }
    }
}

/// A class index (§7.8.3) and a class-typed `for` variable (§12.7.1).
#[test]
fn a_loop_variable_that_is_a_handle_stays_one() {
    let out = lines(
        r#"begin
          automatic item hk = new(5);
          automatic item c;
          by_item[hk] = new(6);
          foreach (by_item[k]) begin c = new k; k.n = 8; $display("T|%0d %0d %0d", c.n, hk.n, by_item[k].n); end
          foreach (by_item[k]) begin #1 k.n = 7; c = new k; $display("T|%0d %0d", c.n, hk.n); end
          hk.next = new(1);
          for (item it = hk; it != null; it = it.next) begin c = new it; $display("T|%0d", c.n); end
          for (item it = hk; it != null; it = it.next) begin #1 c = new it; $display("T|%0d", c.n); end
        end"#,
    );
    assert_eq!(out, ["T|5 8 6", "T|7 7", "T|7", "T|1", "T|7", "T|1"]);
}

#[test]
fn a_suspended_loop_leaves_another_process_alone() {
    let out = lines(
        r#"fork
          begin
            automatic item k = new(9);
            foreach (fixed[k]) begin #2 fixed[k] = new(k); end
            $display("T|%0d %0d", k.n, fixed[2].n);
          end
          begin
            automatic item k = new(4);
            #3 k.n++;
            $display("T|%0d", k.n);
          end
        join"#,
    );
    assert_eq!(out, ["T|5", "T|9 2"]);
}
