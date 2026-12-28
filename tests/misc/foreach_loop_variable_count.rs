//! §12.7.3: a foreach loop names at most one loop variable per dimension of
//! the array, counting its packed dimensions (an `int` element counts as one).
//! The reference simulator rejects the extra variables and runs the legal
//! loops with the same output.

use xezim::simulate;

#[test]
fn more_loop_variables_than_dimensions() {
    for body in [
        "logic a[10];\n  initial foreach (a[i, j]) $display(\"%0d\", i);",
        "logic [7:0] a[2];\n  initial foreach (a[i, j, k]) $display(\"%0d\", i);",
        "int b[2];\n  initial foreach (b[i, j, k]) $display(\"%0d\", i);",
    ] {
        let src = format!("module test;\n  {body}\nendmodule\n");
        assert!(simulate(&src, 10).is_err(), "accepted:\n{src}");
    }
}

#[test]
fn loop_variables_over_packed_dimensions() {
    let src = r#"
module test;
  logic [7:0] a[2];
  int b[2];
  initial begin
    foreach (a[i, j]) if (i == 1 && j == 7) $display("E|a %0d %0d", i, j);
    foreach (b[i, j]) if (i == 0 && j == 31) $display("E|b %0d %0d", i, j);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("one variable per dimension is legal");
    let lines: Vec<&str> = sim
        .output
        .iter()
        .filter_map(|o| o.message.strip_prefix("E|"))
        .collect();
    assert_eq!(lines, ["a 1 7", "b 0 31"], "{:?}", sim.output);
}

/// §12.7.3: an index is local to the loop. A like-named member is
/// selected through the enclosing struct or class handle.
#[test]
fn qualified_array_names_can_match_indices() {
    let src = r#"
module top;
  typedef struct { int values[4]; int counts[string]; } row_t;
  class holder;
    int values[3] = '{10, 20, 30};
  endclass
  initial begin
    row_t row;
    holder h = new;
    int a = 0, b = 0, c = 0;
    row.values = '{1, 2, 3, 4};
    row.counts["a"] = 5;
    row.counts["b"] = 15;
    foreach (row.values[values]) a += row.values[values];
    foreach (row.counts[counts]) b += row.counts[counts];
    foreach (h.values[values]) c += h.values[values];
    $display("sums %0d %0d %0d", a, b, c);
  end
endmodule
"#;
    let sim = simulate(src, 10).expect("qualified members may share an index name");
    assert!(
        sim.output.iter().any(|o| o.message == "sums 10 20 60"),
        "{:?}",
        sim.output
    );
}

/// §12.7.3: all loop indices share one scope. They cannot hide the
/// array or its receiver, repeat a declaration or be assigned.
#[test]
fn foreach_index_scope_errors() {
    for (stmt, diagnostic) in [
        ("foreach (a[a]) ;", "same identifier"),
        ("foreach (s.a[s]) ;", "same identifier"),
        ("foreach (m[i,i]) ;", "duplicate foreach loop variable"),
        ("foreach (s.a[a]) a = 1;", "read-only"),
    ] {
        let src = format!(
            "module top; int a[3]; int m[2][2]; struct {{ int a[2]; }} s; initial {stmt} endmodule"
        );
        let err = simulate(&src, 10).err().expect("invalid loop accepted");
        assert!(err.contains(diagnostic), "{stmt}: {err}");
    }
}
