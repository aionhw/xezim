//! Regression cases from #2334, isolated from strict-mode tests in #819.
//! The flag permits early module data references while preserving scope,
//! driver legality and the declaration point of a let (§23.11.1).
use super::read_before_decl_819::CliCase;

fn run(src: &str) -> Result<String, String> {
    let case = CliCase::new(src);
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
        .current_dir(&case.dir)
        .args([
            "--no-cache",
            "--relax-use-before-decl",
            "--max-time",
            "20",
            "t.sv",
        ])
        .output()
        .expect("run xezim");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    match output.status.code() {
        Some(0) => Ok(stdout.into_owned()),
        Some(1) => Err(stderr.into_owned()),
        code => panic!("unexpected exit {code:?}: {stdout}{stderr}"),
    }
}

fn passes(src: &str, expected: &str) {
    let out = run(src).expect("relaxed elaboration and simulation");
    assert!(
        out.lines().any(|line| line == expected) && !out.contains("FAIL"),
        "{expected}: {out}"
    );
}

/// The reported shape: a procedural block writes and reads a variable whose
/// declaration is a later module item.
#[test]
fn initial_block_binds_later_module_variable() {
    passes(
        r#"module top;
  initial begin
    err_count = err_count + 1;
    $display("PASS err=%0d", err_count);
  end
  int err_count;
endmodule"#,
        "PASS err=1",
    );
}

/// §6.21: a later declaration's initializer is settled before time-0
/// processes read it, and an earlier initializer may read a later one.
#[test]
fn later_declaration_initializers_settle_before_time_zero_reads() {
    passes(
        r#"module top;
  int a = b + 1;
  initial begin
    if (a == 11 && v == 42) $display("PASS initializer order");
    else $display("FAIL initializer order a=%0d v=%0d", a, v);
  end
  int b = 10;
  int v = 42;
endmodule"#,
        "PASS initializer order",
    );
}

/// §6.10: a name declared later in the same scope binds to that declaration,
/// never to an implicit net — even under `default_nettype none`, where an
/// implicit net would be an error. A never-declared name still errors.
#[test]
fn later_declaration_is_not_an_implicit_net() {
    passes(
        r#"`default_nettype none
module top;
  assign y = x;
  initial begin
    #1;
    if (y === 1'b1) $display("PASS declared net");
    else $display("FAIL declared net y=%b", y);
    $finish;
  end
  wire y;
  logic x = 1'b1;
endmodule
`default_nettype wire"#,
        "PASS declared net",
    );
    let error = match run("module top; initial $display(\"%0d\", nosuchvar); endmodule") {
        Ok(result) => panic!("undeclared identifier accepted: {:?}", result),
        Err(error) => error.to_string(),
    };
    assert!(
        error.contains("nosuchvar"),
        "expected an undeclared-identifier diagnostic:\n{error}"
    );
}

/// §23.11.1: unlike module data, a let construct is visible only from its
/// declaration point onward; a forward reference remains an error.
#[test]
fn forward_reference_to_a_let_is_still_illegal() {
    let error =
        match run("module top; initial $display(\"%0d\", myl(1)); let myl(x) = x + 1; endmodule") {
            Ok(result) => panic!("let forward reference accepted: {:?}", result),
            Err(error) => error.to_string(),
        };
    assert!(
        error.contains("myl") && error.contains("23.11.1"),
        "expected the let forward-reference diagnostic:\n{error}"
    );
    passes(
        r#"module top;
  let myl(x) = x + 1;
  initial $display("PASS let %0d", myl(1));
endmodule"#,
        "PASS let 2",
    );
}

/// §6.8: variable declaration initializers execute before any
/// initial/always process, wherever the declaration sits in the module —
/// assert the VALUES an early initial block reads, not just acceptance.
#[test]
fn declaration_initializers_run_before_initial_processes() {
    passes(
        r#"
module top;
  initial $display("PASS x=%0d observed=%0d", x, observed);
  int y = 42;
  int x = y + 1;
  int observed = later;
  int later = 1;
endmodule
"#,
        "PASS x=43 observed=1",
    );
    passes(
        r#"
class holder;
  int v;
  function new(int x); v = x; endfunction
endclass
module top;
  initial $display("PASS a=%0d %0d s=%0d q=%0d h=%0d",
                   a[0], a[1], s.f, q.size(), h.v);
  int a[2] = '{7, 8};
  typedef struct { int f; } st;
  st s = '{f: 9};
  int q[$] = '{1, 2, 3};
  holder h = new(5);
endmodule
"#,
        "PASS a=7 8 s=9 q=3 h=5",
    );
}

/// §10.3/§6.10: a continuous assign written before the declarations it
/// drives and reads binds to those declarations and drives their elements.
#[test]
fn assign_before_declaration_drives_later_declarations() {
    passes(
        r#"
module top;
  assign a = b;
  assign y = s.field;
  logic [7:0] a[0:3], b[0:3];
  typedef struct { logic [7:0] field; } s_t;
  logic [7:0] y;
  s_t s;
  initial begin
    b[0] = 8'h11; b[1] = 8'h22; b[2] = 8'h33; b[3] = 8'h44;
    s.field = 8'h5a;
    #1;
    $display("PASS a=%h %h %h %h y=%h", a[0], a[1], a[2], a[3], y);
  end
endmodule
"#,
        "PASS a=11 22 33 44 y=5a",
    );
    // A queue assign behaves the same in either declaration order.
    passes(
        r#"
module top;
  assign q = r;
  logic [7:0] q[$], r[$];
  initial begin
    r.push_back(9);
    #1;
    $display("PASS q0=%0d", q[0]);
  end
endmodule
"#,
        "PASS q0=9",
    );
}

/// §10.3.4/§10.3.3: the legality checks on a continuous assign see the
/// target's declaration even when it follows the assign — at module scope,
/// in a generate block, and inside an instantiated module.
#[test]
fn assign_legality_checks_see_later_declarations() {
    for (case, src) in [
        (
            "strength on later variable",
            "module top; assign (strong1, strong0) v = 1; logic v; endmodule",
        ),
        (
            "strength on later variable in generate",
            "module top; if (1) begin : g assign (strong1, strong0) v = 1; \
             logic v; end endmodule",
        ),
        (
            "strength on variable in instance",
            "module sub; assign (strong1, strong0) v = 1; logic v; endmodule \
             module top; sub u(); endmodule",
        ),
        (
            "multi-delay on later nettype net",
            "module top; nettype logic [7:0] nt_t; logic [7:0] x; \
             assign #(1, 2) nt = x; nt_t nt; endmodule",
        ),
        (
            "multi-delay on nettype net in generate",
            "module top; nettype logic [7:0] nt_t; if (1) begin : g \
             assign #(1, 2) nt = x; nt_t nt; logic [7:0] x; end endmodule",
        ),
    ] {
        assert!(run(src).is_err(), "{case} must be rejected");
    }
}

/// §23.11.1/§27.6: a let inside a generate block is scoped to that block;
/// it does not make an earlier reference to a same-named module variable a
/// forward reference. A forward reference to a let in the SAME scope is
/// still illegal.
#[test]
fn generate_scoped_let_is_not_a_module_forward_reference() {
    passes(
        r#"
module top;
  initial x = 1;
  if (0) begin : g let x = 2; end
  int x;
  initial #1 $display("PASS x=%0d", x);
endmodule
"#,
        "PASS x=1",
    );
    assert!(
        run("module top; initial y = f(1); let f(a) = a + 1; int y; endmodule").is_err(),
        "forward reference to a module-scope let is illegal (§23.11.1)"
    );
    assert!(
        run(
            "module top; if (1) begin : g initial y = f(1); let f(a) = a + 1; \
             int y; end endmodule"
        )
        .is_err(),
        "forward reference to a generate-scope let is illegal (§23.11.1)"
    );
}

/// §18.3/§23.9: a class constraint names only its enclosing scope's
/// declarations. Another module's signal, a child generate scope's
/// declaration, and an undeclared name in a package class are all errors;
/// the enclosing module's own later declaration, ANSI port and header
/// parameter are legal and read their values.
#[test]
fn class_constraint_names_stay_in_enclosing_scope() {
    for (case, src) in [
        (
            "package class naming a module signal",
            "module dut; logic [7:0] typo; endmodule \
             package p; class pkt; rand int x; \
             constraint c { x == typo; } endclass endpackage \
             module top; initial $display(\"done\"); endmodule",
        ),
        (
            "package class naming nothing declared",
            "package p; class pkt; rand int x; \
             constraint c { x == nosuch; } endclass endpackage \
             module top; initial $display(\"done\"); endmodule",
        ),
        (
            "module class naming another module's signal",
            "module dut; logic [7:0] typo; endmodule \
             module top; dut u(); class pkt; rand int x; \
             constraint c { x == typo; } endclass endmodule",
        ),
        (
            "module class naming a generate scope's declaration",
            "module top; if (1) begin : g logic [7:0] inner; end \
             class pkt; rand int x; constraint c { x == inner; } \
             endclass endmodule",
        ),
        (
            "module class naming a later generate declaration",
            "module top; class pkt; rand int x; \
             constraint c { x == bound; } endclass \
             if (1) begin : g int bound; end endmodule",
        ),
    ] {
        assert!(run(src).is_err(), "{case} must be rejected");
    }
    passes(
        r#"
module top #(parameter int LIM = 7) (input int bound);
  class pkt;
    rand int x;
    constraint c { x == bound + LIM; }
  endclass
  pkt p;
  initial begin
    p = new();
    void'(p.randomize());
    $display("PASS x=%0d", p.x);
  end
endmodule
"#,
        "PASS x=7",
    );
    // A class in a generate block reads that block's and the module's
    // declarations, in any order.
    passes(
        r#"
module top;
  int base;
  if (1) begin : g
    class pkt;
      rand int x;
      constraint c { x == base + extra; }
    endclass
    int extra;
    pkt p;
    initial begin
      base = 3;
      extra = 4;
      p = new();
      void'(p.randomize());
      $display("PASS x=%0d", p.x);
    end
  end
endmodule
"#,
        "PASS x=7",
    );
}

/// §18.3/§23.9: a class in an instantiated module names only that
/// definition's declarations (plus its generate chain). A sibling
/// instance's signal, the parent module's variable, and a sibling
/// generate block's declaration are errors in either instantiation
/// order — acceptance must not depend on which instance inlined first.
#[test]
fn instance_class_constraint_names_stay_in_the_instance() {
    let sibling = |order: &str| {
        format!(
            "module a; int only_in_a; initial only_in_a = 3; endmodule \
             module b; class pkt; rand int x; \
             constraint c {{ x == only_in_a; }} endclass \
             initial begin pkt p = new(); void'(p.randomize()); end endmodule \
             module top; {order} endmodule"
        )
    };
    for (case, src) in [
        ("sibling instantiated first", sibling("a u1(); b u2();")),
        ("sibling instantiated second", sibling("b u2(); a u1();")),
        (
            "parent module variable",
            "module b; class pkt; rand int x; \
             constraint c { x == parent_var; } endclass \
             initial begin pkt p = new(); void'(p.randomize()); end endmodule \
             module top; int parent_var; b u(); endmodule"
                .to_string(),
        ),
        (
            "sibling generate block in instance",
            "module sub; \
             if (1) begin : g class pkt; rand int x; \
             constraint c { x == secret; } endclass \
             initial begin pkt p = new(); void'(p.randomize()); end end \
             if (1) begin : h int secret; end endmodule \
             module top; sub u(); endmodule"
                .to_string(),
        ),
    ] {
        assert!(run(&src).is_err(), "{case} must be rejected");
    }
}

/// §18.3/§27: a class in a nested generate block reads the outer block's
/// declarations, at the top and inside an instance; a generate-for class
/// names its genvar (§27.4); a checker class names the checker's formals
/// (§17.2) and reads the actual's value.
#[test]
fn nested_generate_and_checker_constraint_scopes() {
    // Nested generate at the top.
    passes(
        r#"
module top;
  if (1) begin : g
    int bound;
    initial bound = 5;
    if (1) begin : h
      class pkt; rand int x; constraint c { x == bound; } endclass
      initial begin
        pkt p = new(); void'(p.randomize());
        $display("PASS x=%0d", p.x);
      end
    end
  end
endmodule
"#,
        "PASS x=5",
    );
    // Nested generate inside an instance, and the module's own variable
    // from a generate block of the instance.
    passes(
        r#"
module sub;
  int base;
  initial base = 1;
  if (1) begin : g
    int bound;
    initial bound = 5;
    if (1) begin : h
      class pkt; rand int x; constraint c { x == bound + base; } endclass
      initial begin
        pkt p = new(); void'(p.randomize());
        $display("PASS x=%0d", p.x);
      end
    end
  end
endmodule
module top; sub u(); endmodule
"#,
        "PASS x=6",
    );
    // The genvar is in scope in its block, top and instance.
    for src in [
        "module top; genvar i; \
         for (i = 0; i < 2; i++) begin : g \
         class pkt; rand int x; constraint c { x == i; } endclass \
         initial begin pkt p = new(); \
         if (p.randomize()) $display(\"PASS genvar\"); end end endmodule",
        "module sub; genvar i; \
         for (i = 0; i < 2; i++) begin : g \
         class pkt; rand int x; constraint c { x == i; } endclass \
         initial begin pkt p = new(); \
         if (p.randomize()) $display(\"PASS genvar\"); end end endmodule \
         module top; sub u(); endmodule",
    ] {
        passes(src, "PASS genvar");
    }
    // A checker formal is in scope for a class in the checker body.
    passes(
        r#"
module top;
  checker chk(input int bound);
    class pkt; rand int x; constraint c { x == bound; } endclass
    initial begin
      pkt p = new(); void'(p.randomize());
      $display("PASS x=%0d", p.x);
    end
  endchecker
  int b = 4;
  chk u(b);
endmodule
"#,
        "PASS x=4",
    );
}

/// §18.3: a class in an interface or program definition names that
/// definition's declarations, instantiated or as the top.
#[test]
fn interface_and_program_constraint_scopes() {
    passes(
        r#"
interface iface;
  int bound;
  initial bound = 8;
  class pkt; rand int x; constraint c { x == bound; } endclass
  initial begin
    pkt p = new(); void'(p.randomize());
    $display("PASS x=%0d", p.x);
  end
endinterface
module top; iface i1(); endmodule
"#,
        "PASS x=8",
    );
    passes(
        r#"
program prog;
  int bound;
  initial bound = 8;
  class pkt; rand int x; constraint c { x == bound; } endclass
  initial begin
    pkt p = new(); void'(p.randomize());
    $display("PASS x=%0d", p.x);
  end
endprogram
"#,
        "PASS x=8",
    );
}

/// §10.3: deferring continuous assigns to the end of their item slice
/// does not hide a continuous/procedural driver conflict, and an assign
/// in a generate block binds declarations that follow the block.
#[test]
fn deferred_assign_conflicts_and_nested_slices() {
    for (case, src) in [
        (
            "assign before always_comb",
            "module top; logic q, r; assign q = r; \
             always_comb q = ~r; endmodule",
        ),
        (
            "assign after always_comb, declarations last",
            "module top; always_comb q = ~r; assign q = r; \
             logic q, r; endmodule",
        ),
    ] {
        assert!(run(src).is_err(), "{case} must be rejected");
    }
    passes(
        r#"
module top;
  if (1) begin : g assign a = b; end
  logic [7:0] a[0:3], b[0:3];
  initial begin
    b[0] = 8'h11; b[3] = 8'h44;
    #1 $display("PASS a=%h %h", a[0], a[3]);
  end
endmodule
"#,
        "PASS a=11 44",
    );
}

/// §10.3.4: a drive strength on a variable is rejected through a
/// concatenation or bit-select LHS, at the top and in an instance; the
/// same-named parent declaration is never the one judged.
#[test]
fn strength_on_variable_through_concat_and_select() {
    for (case, src) in [
        (
            "concat of variables at top",
            "module top; logic a, b; \
             assign (strong0, weak1) {a, b} = 2'b11; endmodule",
        ),
        (
            "bit-select of variable at top",
            "module top; logic [1:0] a; \
             assign (strong0, weak1) a[0] = 1'b1; endmodule",
        ),
        (
            "concat of variables in instance, parent net same name",
            "module sub; logic a, b; \
             assign (strong0, weak1) {a, b} = 2'b11; endmodule \
             module top; wire a; sub u(); endmodule",
        ),
    ] {
        assert!(run(src).is_err(), "{case} must be rejected");
    }
    // A strength on an instance net is legal even when the parent has a
    // same-named variable.
    passes(
        r#"
module sub; wire a; assign (strong0, weak1) a = 1'b1; endmodule
module top;
  logic a;
  sub u();
  initial begin #1 $display("PASS u.a=%b", u.a); end
endmodule
"#,
        "PASS u.a=1",
    );
}

/// §6.8: a child instance's declaration initializer runs before any
/// `initial`, the child's own included, wherever it is written.
#[test]
fn child_static_initializer_before_initials() {
    passes(
        r#"
module sub;
  initial $display("PASS a=%0d", a);
  int a = 5;
endmodule
module top; sub u(); initial $display("top"); endmodule
"#,
        "PASS a=5",
    );
}
