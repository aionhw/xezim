//! §8.7: `new` is a special class method — a function with no return type.
//! `function void new()` and `task new()` are illegal and rejected at parse
//! time (the reference simulator rejects them with a syntax error). `static`
//! and `virtual` qualifiers on a constructor are harmless and remain accepted,
//! matching the reference.
#[test]
fn constructor_cannot_be_task() {
    let err = match xezim::simulate(
        r#"
class C;
  task new();
  endtask
endclass
module t;
  initial begin
    C c = new();
    $display("TAG_PASS");
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected a parse-time rejection but `task new` was accepted"),
    };
    assert!(
        err.contains("constructor cannot be a task"),
        "unexpected error: {err}"
    );
}

#[test]
fn constructor_cannot_have_void_return_type() {
    let err = match xezim::simulate(
        r#"
class C;
  function void new();
  endfunction
endclass
module t;
  initial begin
    C c = new();
    $display("TAG_PASS");
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected a parse-time rejection but `function void new` was accepted"),
    };
    assert!(
        err.contains("void return type"),
        "unexpected error: {err}"
    );
}

#[test]
fn constructor_ok_with_no_return_type() {
    // A plain `function new(...)` constructor — the legal form — still works.
    let result = xezim::simulate(
        r#"
class C;
  int x;
  function new(int a = 0);
    x = a;
  endfunction
endclass
module t;
  initial begin
    C c = new(5);
    $display("TAG x=%0d", c.x);
    $finish;
  end
endmodule
"#,
        100_000,
    )
    .unwrap();
    let lines: Vec<_> = result
        .output
        .iter()
        .map(|entry| entry.message.as_str())
        .collect();
    assert_eq!(lines, ["TAG x=5"]);
}

#[test]
fn constructor_cannot_return_a_value() {
    let err = match xezim::simulate(
        r#"
class C;
  function new();
    return 1;
  endfunction
endclass
module t;
  initial begin
    C c = new();
  end
endmodule
"#,
        100_000,
    ) {
        Err(e) => e,
        Ok(_) => panic!("expected rejection for `return 1;` inside constructor"),
    };
    assert!(
        err.contains("constructor cannot return a value"),
        "unexpected error: {err}"
    );
}

#[test]
fn constructor_bare_return_is_legal() {
    let sim = xezim::simulate(
        r#"
class C;
  int x;
  function new(int v = 0);
    x = v;
    if (v == 0) return;
    x = v + 1;
  endfunction
endclass
module t;
  initial begin
    C a = new(0);
    C b = new(2);
    $display("a=%0d b=%0d", a.x, b.x);
    $finish;
  end
endmodule
"#,
        100_000,
    )
    .unwrap();
    let lines: Vec<_> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert_eq!(lines, ["a=0 b=3"]);
}