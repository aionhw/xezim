//! Module data declared later in the same scope is visible to earlier
//! reads and writes, including expressions inside calls, timing controls
//! and assertions, as the reference simulator accepts (#819 reversed).
//! Scoped and hierarchical names and names declared in inner scopes keep
//! their own binding; a genuinely undeclared name still errors, a later
//! declaration does not become an implicit net (§6.10), and a forward
//! reference to a let remains illegal (§23.11.1). The old
//! --relax-use-before-decl flag is a no-op kept for compatibility, tested
//! in child processes because the parser's policy switches are
//! process-global.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

const ISSUE: &str = include_str!("../issue_cases/read_before_decl_819.sv");
const RELAXED: &str = include_str!("../issue_cases/read_before_decl_819_relaxed.sv");
const CLASS_SCOPES: &str = include_str!("../issue_cases/read_before_decl_819_scopes.sv");
const RELAX_ENV: &str = "XEZIM_RELAX_USE_BEFORE_DECL";

fn accepts(case: &str, source: &str) {
    if let Err(error) = xezim::simulate(source, 20) {
        panic!("{case}: later-declared module data rejected: {error}");
    }
}

fn accepts_body(case: &str, body: &str) {
    accepts(
        case,
        &format!(
            "module t; logic [31:0] result = 0; logic clk = 0;\n\
             typedef int word_t; int q[$];\n\
             function automatic int identity(input int value); return value; endfunction\n\
             task automatic take(input int value); result = value; endtask\n\
             {body}\nint later = 1; endmodule"
        ),
    );
}

fn passes(source: &str, expected: &str) {
    let result = xezim::simulate(source, 20).expect("legal scope must elaborate and run");
    let messages: Vec<_> = result
        .output
        .iter()
        .map(|line| line.message.as_str())
        .collect();
    assert!(
        messages.contains(&expected),
        "expected {expected:?}: {messages:?}"
    );
    assert!(
        !messages.iter().any(|line| line.contains("FAIL")),
        "legal scope resolved to the wrong declaration: {messages:?}"
    );
}

#[test]
fn expression_and_statement_reads_bind_later_declarations() {
    for (case, body) in [
        ("continuous", "wire observed_c; assign observed_c = later;"),
        ("net_initializer", "wire observed = later;"),
        ("variable_initializer", "int observed = later;"),
        ("always_comb", "always_comb result = later;"),
        ("always_ff", "always_ff @(posedge clk) result <= later;"),
        ("always_star", "always @* result = later;"),
        ("blocking", "initial result = later;"),
        ("nonblocking", "initial result <= later;"),
        ("nested_block", "initial begin : blk result = later; end"),
        ("fork", "initial fork result = later; join"),
        ("task_body", "task read_it; result = later; endtask"),
        (
            "function_body",
            "function int read_it(); return later; endfunction",
        ),
        ("lvalue_index", "initial result[later] = 1;"),
        ("part_select", "initial result[later +: 2] = 1;"),
        ("concatenation", "initial result = {later, 1'b0};"),
        ("replication", "initial result = {2{later}};"),
        ("ternary", "initial result = later ? 1 : 0;"),
        ("if_condition", "initial if (later) result = 1;"),
        ("while_condition", "initial while (later) break;"),
        ("do_condition", "initial do result++; while (later > 1);"),
        ("repeat_count", "initial repeat (later) result++;"),
        ("wait_condition", "initial wait (later) result = 1;"),
        (
            "case_expression",
            "initial case (later) 1: result = 1; endcase",
        ),
        (
            "case_item",
            "initial case (result) later: result = 1; endcase",
        ),
        (
            "randcase_weight",
            "initial randcase later: result = 1; endcase",
        ),
        (
            "for_initializer",
            "initial for (int i = later; i < 2; i++) ;",
        ),
        ("for_condition", "initial for (int i = 0; i < later; i++) ;"),
        ("for_step", "initial for (int i = 0; i < 2; i += later) ;"),
        (
            "generate_read",
            "if (1) begin : g wire observed_g; assign observed_g = later; end",
        ),
        ("generate_write", "if (1) begin : g initial later = 2; end"),
        (
            "generate_wrapper",
            "wire observed_w; generate assign observed_w = later; endgenerate",
        ),
        (
            "for_scope_ends",
            "initial begin for (int later = 0; later < 1; later++) ; result = later; end",
        ),
        (
            "foreach_scope_ends",
            "initial begin foreach (q[later]) ; result = later; end",
        ),
    ] {
        accepts_body(case, body);
    }
}

/// Argument expressions bind later declarations too, matching the
/// reference simulator.
#[test]
fn calls_casts_and_assertions_bind_later_declarations() {
    for (case, body) in [
        ("function_argument", "initial result = identity(later);"),
        (
            "named_argument",
            "initial result = identity(.value(later));",
        ),
        ("task_argument", "initial take(later);"),
        ("method_argument", "initial q.push_back(later);"),
        ("system_task_argument", "initial $display(\"%0d\", later);"),
        (
            "system_function_argument",
            "initial result = $clog2(later);",
        ),
        ("bits_argument", "initial result = $bits(later);"),
        (
            "sformatf_argument",
            "initial $display(\"%s\", $sformatf(\"%0d\", later));",
        ),
        ("type_cast", "initial result = int'(later);"),
        ("size_cast", "initial result = 8'(later);"),
        ("named_cast", "initial result = word_t'(later);"),
        ("assert_condition", "initial assert (later) result = 1;"),
        ("assume_condition", "initial assume (later) result = 1;"),
        ("cover_condition", "initial cover (later) result = 1;"),
        ("assert_action", "initial assert (1) result = later;"),
        ("assert_else", "initial assert (0) ; else result = later;"),
        (
            "concurrent_assert",
            "assert property (@(posedge clk) later);",
        ),
        (
            "concurrent_disable",
            "assert property (@(posedge clk) disable iff (later) 1);",
        ),
    ] {
        accepts_body(case, body);
    }
}

#[test]
fn timing_controls_bind_later_declarations() {
    for (case, body) in [
        ("posedge", "initial @(posedge later) result = 1;"),
        ("negedge", "initial @(negedge later) result = 1;"),
        ("bare_event", "initial @later result = 1;"),
        ("event_expression", "initial @(later) result = 1;"),
        ("event_list", "initial @(later or clk) result = 1;"),
        ("event_index", "initial @(later[0]) result = 1;"),
        ("event_iff", "initial @(posedge clk iff later) result = 1;"),
        ("delay", "initial #later result = 1;"),
        ("nba_delay", "initial result <= #later 1;"),
    ] {
        accepts_body(case, body);
    }
    accepts(
        "event_trigger",
        "module t; initial ->later; event later; endmodule",
    );
}

#[test]
fn parameters_dimensions_and_declarator_order_bind_later_declarations() {
    for (case, body) in [
        ("localparam", "localparam int WIDTH = $bits(later);"),
        ("parameter", "parameter int WIDTH = $bits(later);"),
        ("packed_dimension", "logic [$bits(later)-1:0] observed;"),
        ("unpacked_dimension", "logic observed[$bits(later)];"),
        (
            "typedef_dimension",
            "typedef logic [$bits(later)-1:0] observed_t;",
        ),
        (
            "local_dimension",
            "initial begin logic [$bits(later)-1:0] observed; end",
        ),
        (
            "locator_filter_capture",
            "initial q = q.find(item) with (item > later);",
        ),
    ] {
        accepts_body(case, body);
    }
    accepts(
        "same_declaration",
        "module t; int observed = later, later = 1; endmodule",
    );
    accepts(
        "foreach_array_not_iterator",
        "module t; initial foreach (later[later]) ; int later[1]; endmodule",
    );
    accepts(
        "header_port_dimension",
        "module t(input logic [$bits(later)-1:0] observed, input logic later); endmodule",
    );
    accepts(
        "header_parameter",
        "module t #(parameter int WIDTH = $bits(later))(input logic later); endmodule",
    );
    accepts(
        "default_argument_containing_scope",
        "module t; task f(input int later = later); endtask int later = 3; endmodule",
    );
    accepts(
        "named_iterator_does_not_bind_item",
        "module t; int values[1] = '{1}; initial begin int found[$]; found = values.find(x) with (x > item); end int item = 0; endmodule",
    );
    accepts(
        "local_scope_bypasses_object_member",
        "module t; class RandItem; rand int later; endclass RandItem obj; initial begin int ok; obj = new; ok = obj.randomize() with { later == local::later; }; end int later = 3; endmodule",
    );
}

#[test]
fn instance_ports_and_gate_terminals_bind_later_declarations() {
    for (case, connection) in [
        ("ordered_port", "leaf u(later);"),
        ("named_port", "leaf u(.value(later));"),
        ("gate_terminal", "buf b(result, later);"),
    ] {
        accepts(
            case,
            &format!(
                "module leaf(input value); endmodule\n\
                 module t; wire result; {connection} logic later = 1; endmodule"
            ),
        );
    }
    accepts(
        "implicit_named_port",
        "module leaf(input later); endmodule module t; leaf u(.later); logic later = 1; endmodule",
    );
}

#[test]
fn instantiated_children_and_each_real_top_bind_later_declarations() {
    for (case, source) in [
        (
            "instantiated_child",
            r#"module child(output wire observed);
  assign observed = later;
  logic later = 1;
endmodule
module t;
  wire observed;
  child u(observed);
  initial #1 $finish;
endmodule"#,
        ),
        (
            "second_real_top",
            r#"module a;
  initial $finish;
endmodule
module z;
  wire observed;
  assign observed = later;
  logic later = 1;
endmodule"#,
        ),
    ] {
        accepts(case, source);
    }
}

#[test]
fn data_receivers_bind_later_declarations_even_when_dotted() {
    for (case, source) in [
        (
            "queue_receiver",
            "module t; initial later.push_back(7); int later[$]; endmodule",
        ),
        (
            "queue_size_receiver",
            "module t; int observed; initial observed = later.size(); int later[$]; endmodule",
        ),
        (
            "struct_member",
            "module t; typedef struct packed { int value; } pair_t; int observed; initial observed = later.value; pair_t later; endmodule",
        ),
        (
            "virtual_interface_member",
            "interface bus_if; int value; endinterface module t; int observed; initial observed = later.value; virtual bus_if later; endmodule",
        ),
        (
            "class_method_outer_module_read",
            "module t; class Reader; function int get(); return later; endfunction endclass int later = 7; endmodule",
        ),
        (
            "class_constraint_outer_module_read",
            "module t; class Reader; rand int value; constraint limit { value < later; } endclass int later = 7; endmodule",
        ),
        (
            "class_handle_port_constraint_capture",
            "class C; rand int value; endclass module t(input C c); task check; void'(c.randomize() with { value < later; }); endtask int later = 7; initial $finish; endmodule",
        ),
    ] {
        accepts(case, source);
    }
}

#[test]
fn retained_constraint_and_checker_bodies_bind_outer_module_data() {
    for (case, source) in [
        (
            "out_of_class_constraint",
            r#"module t;
  class C;
    rand int value;
    extern constraint k;
  endclass
  constraint C::k { value < later; }
  int later = 7;
  initial $finish;
endmodule"#,
        ),
        (
            "checker_body",
            r#"module t;
  checker monitor;
    a: assert property(later);
  endchecker
  int later = 7;
  initial $finish;
endmodule"#,
        ),
    ] {
        accepts(case, source);
    }
}

#[test]
fn retained_constraint_and_checker_names_keep_their_own_scope() {
    passes(
        r#"module t;
  class C;
    rand int value;
    int later = 7;
    extern constraint k;
  endclass
  constraint C::k { value < later; }
  checker monitor(input logic later);
    a: assert property(later);
  endchecker
  int later = 99;
  initial begin $display("PASS retained declaration scopes"); $finish; end
endmodule"#,
        "PASS retained declaration scopes",
    );
}

#[test]
fn class_handle_port_constraints_use_the_objects_class_scope() {
    passes(
        r#"class C;
  rand int later;
endclass
module t(input C c);
  task check;
    void'(c.randomize() with { later == 5; });
  endtask
  int later = 99;
  initial begin $display("PASS class handle port scope"); $finish; end
endmodule"#,
        "PASS class handle port scope",
    );
}

#[test]
fn locals_formals_and_foreach_iterators_shadow_later_module_data() {
    passes(
        r#"module t;
  int total = 0;
  int values[3] = '{2, 3, 4};
  task automatic copy(input int later, output int value);
    value = later + 1;
  endtask
  function automatic int calc(input int later); return later + 2; endfunction
  initial begin : blk
    int later;
    int value;
    later = 5;
    copy(later, value);
    for (int later = 0; later < 3; later++) total += later;
    foreach (values[later]) total += values[later];
    if (value != 6 || calc(3) != 5 || total != 12) $display("FAIL lexical scopes");
    else $display("PASS lexical scopes");
    $finish;
  end
  int later = 99;
endmodule"#,
        "PASS lexical scopes",
    );
}

#[test]
fn generate_genvar_and_local_data_shadow_later_module_data() {
    passes(
        r#"module t;
  wire [3:0] observed;
  wire [3:0] local_observed;
  for (genvar later = 0; later < 1; later++) begin : g
    assign observed = later + 5;
  end
  if (1) begin : h
    int later = 4;
    assign local_observed = later;
  end
  int later = 99;
  initial begin
    #1;
    if (observed !== 5 || local_observed !== 4) $display("FAIL generate scopes");
    else $display("PASS generate scopes");
    $finish;
  end
endmodule"#,
        "PASS generate scopes",
    );
}

#[test]
fn class_members_are_visible_throughout_their_class() {
    passes(
        r#"module t;
  class Reader;
    function int get(); return later; endfunction
    int later = 7;
  endclass
  int later = 99;
  initial begin
    Reader reader;
    reader = new;
    if (reader.get() != 7) $display("FAIL class scope");
    else $display("PASS class scope");
    $finish;
  end
endmodule"#,
        "PASS class scope",
    );
}

#[test]
fn enum_and_randomized_object_members_keep_their_own_scope() {
    passes(CLASS_SCOPES, "PASS object constraint scope");
}

#[test]
fn default_arguments_use_the_declared_containing_scope() {
    passes(
        r#"module t;
  int result;
  int later = 3;
  task automatic store(input int later = later); result = later; endtask
  initial begin
    store();
    if (result != 3) $display("FAIL default argument scope");
    else $display("PASS default argument scope");
    $finish;
  end
endmodule"#,
        "PASS default argument scope",
    );
}

#[test]
fn inherited_and_enclosing_class_members_shadow_later_module_data() {
    passes(
        r#"module t;
  class Base;
    protected int later = 5;
  endclass
  class Derived extends Base;
    function int get(); return later; endfunction
  endclass
  class Outer;
    static int later = 7;
    class Inner;
      function int get(); return later; endfunction
    endclass
  endclass
  int later = 99;
  initial begin
    Derived derived;
    Outer::Inner nested;
    derived = new;
    nested = new;
    if (derived.get() != 5 || nested.get() != 7) $display("FAIL inherited scopes");
    else $display("PASS inherited scopes");
    $finish;
  end
endmodule"#,
        "PASS inherited scopes",
    );
}

#[test]
fn foreach_and_locator_iterators_shadow_only_within_their_body() {
    passes(
        r#"module t;
  int values[3] = '{2, 3, 4};
  int found[$];
  int total = 0;
  initial begin
    foreach (values[later]) total += values[later];
    found = values.find(later) with (later > 2);
    if (total != 9 || found.size() != 2 || found[0] != 3 || found[1] != 4)
      $display("FAIL iterator scopes");
    else $display("PASS iterator scopes");
    $finish;
  end
  int later = 99;
endmodule"#,
        "PASS iterator scopes",
    );
}

#[test]
fn qualified_and_hierarchical_references_keep_their_own_scope() {
    passes(
        r#"int later = 7;
package pk;
  int later = 11;
endpackage
module t;
  int from_hierarchy, from_unit, from_package;
  initial begin
    from_hierarchy = t.later;
    from_unit = $unit::later;
    from_package = pk::later;
  end
  int later = 19;
  initial begin
    #1;
    if (from_hierarchy != 19 || from_unit != 7 || from_package != 11)
      $display("FAIL qualified scopes");
    else $display("PASS qualified scopes");
    $finish;
  end
endmodule"#,
        "PASS qualified scopes",
    );
}

struct CliCase {
    dir: PathBuf,
}

impl CliCase {
    fn new(source: &str) -> Self {
        static SEQUENCE: AtomicU32 = AtomicU32::new(0);
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "read_before_decl_819_{}_{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create test directory");
        std::fs::write(dir.join("t.sv"), source).expect("write test source");
        Self { dir }
    }

    fn run(&self, args: &[&str], relax_env: Option<&str>, cache: bool) -> (i32, String, String) {
        self.run_files(&["t.sv"], args, relax_env, cache)
    }

    fn run_files(
        &self,
        files: &[&str],
        args: &[&str],
        relax_env: Option<&str>,
        cache: bool,
    ) -> (i32, String, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xezim"));
        command
            .current_dir(&self.dir)
            .args(["-s", "t", "--max-time", "20"])
            .env_remove(RELAX_ENV)
            .env_remove("XEZIM_NO_CACHE");
        if !args.contains(&"--compile") {
            command.arg("--simulate");
        }
        if cache {
            command.args(["--verbose", "--cache-dir", "cache"]);
        } else {
            command.arg("--no-cache");
        }
        if let Some(value) = relax_env {
            command.env(RELAX_ENV, value);
        }
        let output = command.args(args).args(files).output().expect("run xezim");
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }
}

impl Drop for CliCase {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn check_accepted(output: &(i32, String, String)) {
    let (code, stdout, stderr) = output;
    assert_eq!(*code, 0, "later-declared data rejected:\n{stdout}{stderr}");
    assert!(
        stdout.contains("T|read before declaration accepted, y1 = 1 y2 = 1"),
        "simulation changed:\n{stdout}{stderr}"
    );
    assert!(
        !stderr.contains("used before its declaration"),
        "default acceptance must not warn:\n{stderr}"
    );
}

#[test]
fn issue_accepted_by_default_and_flag_still_documented() {
    let case = CliCase::new(ISSUE);
    check_accepted(&case.run(&[], None, false));
    let (code, stdout, stderr) = case.run(&["--compile", "-o", "accepted.xezim"], None, false);
    assert_eq!(code, 0, "compile rejected:\n{stdout}{stderr}");
    assert!(
        case.dir.join("accepted.xezim").exists(),
        "accepted design produced no artifact"
    );
    for (arg, expected) in [
        ("--help", "--relax-use-before-decl"),
        ("--show-env-avail", RELAX_ENV),
    ] {
        let (code, stdout, stderr) = case.run(&[arg], None, false);
        assert_eq!(code, 0, "{arg} failed:\n{stdout}{stderr}");
        assert!(
            stdout.contains(expected) || stderr.contains(expected),
            "{arg} omitted {expected}:\n{stdout}{stderr}"
        );
    }
}

#[test]
fn flag_and_environment_are_no_ops() {
    let case = CliCase::new(ISSUE);
    check_accepted(&case.run(&["--relax-use-before-decl"], None, false));
    check_accepted(&case.run(&[], Some("1"), false));
    check_accepted(&case.run(&[], Some("0"), false));
    check_accepted(&case.run(&[], None, false));
}

#[test]
fn unit_data_and_net_initializers_keep_their_origin_across_files() {
    let case = CliCase::new(
        r#"module t;
  initial begin
    #1;
    if (follow === 0) $display("PASS unit files");
    else $display("FAIL unit files");
    $finish;
  end
endmodule"#,
    );
    std::fs::write(
        case.dir.join("unit.sv"),
        "int drive = 0;\nwire follow = drive;\n",
    )
    .expect("write compilation-unit declarations");
    for files in [["unit.sv", "t.sv"], ["t.sv", "unit.sv"]] {
        let (code, stdout, stderr) = case.run_files(&files, &[], None, false);
        assert_eq!(
            code, 0,
            "{files:?}: legal unit data rejected:\n{stdout}{stderr}"
        );
        assert!(
            stdout.contains("PASS unit files") && !stdout.contains("FAIL"),
            "{files:?}: unit net lost its initializer:\n{stdout}{stderr}"
        );
        assert!(
            !stderr.contains("used before its declaration"),
            "{files:?}: unit initializer attributed to the module:\n{stderr}"
        );
    }
}

#[test]
fn unit_parameters_and_initializers_keep_their_scope_across_files() {
    let case = CliCase::new(
        r#"module t;
  int observed_width;
  logic [3:0] observed_follow, observed_unit;
  initial begin
    observed_width = WIDTH;
    observed_follow = follow;
    observed_unit = $unit::source;
  end
  logic [7:0] source = 99;
  initial begin
    #1;
    // The early WIDTH read binds the unit parameter. Check the data
    // namespaces without asserting unrelated parameter-width evaluation.
    if (observed_follow === 7 && observed_unit === 7 && source === 99)
      $display("PASS unit parameter files");
    else $display("FAIL unit parameter files");
    $finish;
  end
endmodule"#,
    );
    std::fs::write(
        case.dir.join("unit.sv"),
        "logic [3:0] source = 7;\nlocalparam int WIDTH = $bits(source);\nwire [3:0] follow = source;\n",
    )
    .expect("write compilation-unit declarations");
    for files in [["unit.sv", "t.sv"], ["t.sv", "unit.sv"]] {
        let (code, stdout, stderr) = case.run_files(&files, &[], None, false);
        assert_eq!(
            code, 0,
            "{files:?}: legal unit parameter rejected:\n{stdout}{stderr}"
        );
        assert!(
            stdout.contains("PASS unit parameter files") && !stdout.contains("FAIL"),
            "{files:?}: unit parameter or initializer captured module data:\n{stdout}{stderr}"
        );
        assert!(
            !stderr.contains("used before its declaration"),
            "{files:?}: unit expression attributed to the module:\n{stderr}"
        );
    }
}

#[test]
fn unit_data_in_another_file_does_not_shadow_module_data() {
    // The early read binds the module's own later declaration (source = 1),
    // not the compilation-unit declaration of the same name (source = 7).
    let case = CliCase::new(
        r#"module t;
  wire observed;
  assign observed = source;
  int source = 1;
  initial begin
    #1;
    if (observed === 1) $display("PASS module source");
    else $display("FAIL module source %b", observed);
    $finish;
  end
endmodule"#,
    );
    std::fs::write(
        case.dir.join("unit.sv"),
        "logic [3:0] source = 7;\nlocalparam int WIDTH = $bits(source);\nwire [3:0] follow = source;\n",
    )
    .expect("write compilation-unit declarations");
    for files in [["unit.sv", "t.sv"], ["t.sv", "unit.sv"]] {
        let (code, stdout, stderr) = case.run_files(&files, &[], None, false);
        assert_eq!(
            code, 0,
            "{files:?}: forward module data rejected:\n{stdout}{stderr}"
        );
        assert!(
            stdout.contains("PASS module source") && !stdout.contains("FAIL"),
            "{files:?}: early read took the unit declaration:\n{stdout}{stderr}"
        );
    }
}

#[test]
#[test]
fn repeated_child_instances_bind_later_declarations_without_warning() {
    let source = r#"module child(output wire observed);
  assign observed = later;
  logic later = 1;
endmodule
module t;
  wire left_value, right_value;
  child u_left(left_value), u_right(right_value);
  initial begin
    #1;
    $display("T|children %b %b", left_value, right_value);
    $finish;
  end
endmodule"#;
    let case = CliCase::new(source);
    for (args, relax_env) in [
        (&[][..], None),
        (&["--relax-use-before-decl"][..], None),
        (&[][..], Some("1")),
    ] {
        let (code, stdout, stderr) = case.run(args, relax_env, false);
        assert_eq!(code, 0, "child rejected:\n{stdout}{stderr}");
        assert!(
            stdout.contains("T|children 1 1"),
            "child connections changed:\n{stdout}{stderr}"
        );
        assert!(
            !stderr.contains("used before its declaration"),
            "default acceptance must not warn:\n{stderr}"
        );
    }
}

#[test]
#[test]
fn combined_trace_matches_the_reference_by_default() {
    accepts("combined", RELAXED);
    let (code, stdout, stderr) = CliCase::new(RELAXED).run(&[], None, false);
    assert_eq!(code, 0, "source rejected:\n{stdout}{stderr}");
    let trace: Vec<_> = stdout
        .lines()
        .filter(|line| line.starts_with("T|"))
        .collect();
    assert_eq!(
        trace,
        [
            "T|local 8",
            "T|call 1 7 1 4",
            "T|assert pass",
            "T|formal 42",
            "T|hier 1 events 1",
        ],
        "reference trace changed:\n{stdout}{stderr}"
    );
}

#[test]
fn warm_cache_accepts_with_and_without_the_no_op_flag() {
    let case = CliCase::new(ISSUE);
    let cold = case.run(&[], None, true);
    check_accepted(&cold);
    assert!(
        cold.2.contains("CACHE] miss"),
        "cold run did not miss:\n{}",
        cold.2
    );

    let warm = case.run(&[], None, true);
    check_accepted(&warm);
    assert!(
        warm.2.contains("CACHE] hit"),
        "warm run did not hit:\n{}",
        warm.2
    );

    // The no-op flag may key a separate cache entry, but the accepted
    // design and output are identical either way.
    check_accepted(&case.run(&["--relax-use-before-decl"], None, true));
    check_accepted(&case.run(&[], Some("1"), true));
    check_accepted(&case.run(&[], Some("0"), true));
}
#[test]
fn lexical_class_bases_shadow_later_module_data() {
    for (case, source) in [
        (
            "imported_base",
            r#"package p1; class Base; int other; endclass endpackage
package p2; class Base; int later; endclass endpackage
module t; import p2::Base; class Derived extends Base;
function int get(); return later; endfunction endclass
int later = 9; initial begin $display("PASS imported base"); $finish; end endmodule"#,
        ),
        (
            "imported_base_wildcard",
            r#"package p1; class Base; int other; endclass endpackage
package p2; class Base; int later; endclass endpackage
module t; import p2::*; class Derived extends Base;
function int get(); return later; endfunction endclass
int later = 9; initial begin $display("PASS wildcard base"); $finish; end endmodule"#,
        ),
        (
            "nested_base",
            r#"module t; class Outer;
class Base; int later; endclass
class Derived extends Base; function int get(); return later; endfunction endclass
endclass int later = 9;
initial begin $display("PASS nested base"); $finish; end endmodule"#,
        ),
        (
            "local_base",
            r#"class Base; int other; endclass
module t; class Base; int later; endclass
class Derived extends Base; function int get(); return later; endfunction endclass
int later = 9; initial begin $display("PASS local base"); $finish; end endmodule"#,
        ),
    ] {
        let expected = match case {
            "imported_base" => "PASS imported base",
            "imported_base_wildcard" => "PASS wildcard base",
            "nested_base" => "PASS nested base",
            "local_base" => "PASS local base",
            _ => unreachable!(),
        };
        passes(source, expected);
    }
}

#[test]
fn unrelated_class_bases_do_not_hide_later_module_data() {
    for (case, source) in [
        (
            "imported_base_capture",
            r#"package p1; class Base; int later; endclass endpackage
package p2; class Base; int other; endclass endpackage
module t; import p2::Base; class Derived extends Base;
function int get(); return later; endfunction endclass
int later = 9; initial $finish; endmodule"#,
        ),
        (
            "local_base_capture",
            r#"class Base; int later; endclass
module t; class Base; int other; endclass
class Derived extends Base; function int get(); return later; endfunction endclass
int later = 9; initial $finish; endmodule"#,
        ),
    ] {
        accepts(case, source);
    }
}

#[test]
fn conditional_pattern_bindings_shadow_later_module_data() {
    for (case, source) in [
        (
            "pattern_ternary",
            r#"module t; function int get(input int value);
return (value matches .later) ? later : 0; endfunction
int later = 9; initial begin $display("PASS ternary binding"); $finish; end endmodule"#,
        ),
        (
            "pattern_paren",
            r#"module t; function int get(input int value);
if ((value matches .later)) return later; return 0; endfunction
int later = 9; initial begin $display("PASS parenthesized binding"); $finish; end endmodule"#,
        ),
        (
            "pattern_and",
            r#"module t; function int get(input int value);
if (value matches .later &&& later == 7) return later; return 0; endfunction
int later = 9; initial begin $display("PASS conditional binding"); $finish; end endmodule"#,
        ),
    ] {
        let expected = match case {
            "pattern_ternary" => "PASS ternary binding",
            "pattern_paren" => "PASS parenthesized binding",
            "pattern_and" => "PASS conditional binding",
            _ => unreachable!(),
        };
        passes(source, expected);
    }
}

#[test]
fn property_and_sequence_locals_shadow_later_module_data() {
    for (case, source) in [
        (
            "property_local",
            r#"module t; bit clk;
property p; int later; @(posedge clk) (1,later=3) |-> later==3; endproperty
ap: assert property(p); int later;
initial begin #1; $display("PASS property local"); $finish; end endmodule"#,
        ),
        (
            "sequence_local",
            r#"module t; bit clk;
sequence s; int later; @(posedge clk) (1,later=3) ##1 later==3; endsequence
ap: assert property(s); int later;
initial begin #1; $display("PASS sequence local"); $finish; end endmodule"#,
        ),
    ] {
        let expected = match case {
            "property_local" => "PASS property local",
            "sequence_local" => "PASS sequence local",
            _ => unreachable!(),
        };
        passes(source, expected);
    }
}

#[test]
fn object_randomize_arguments_name_class_properties() {
    for (case, source) in [
        (
            "object_randomize_argument",
            r#"module t; class Item; rand int later; endclass Item obj = new;
initial begin int ok; ok = obj.randomize(later);
if (ok) $display("PASS randomize argument"); else $display("FAIL randomize argument");
$finish; end int later = 9; endmodule"#,
        ),
        (
            "object_randomize_with_argument",
            r#"module t; class Item; rand int later; endclass Item obj = new;
initial begin int ok; ok = obj.randomize(later) with {later == 5;};
if (ok && obj.later == 5) $display("PASS constrained randomize argument"); else $display("FAIL constrained randomize argument");
$finish; end int later = 9; endmodule"#,
        ),
    ] {
        let expected = match case {
            "object_randomize_argument" => "PASS randomize argument",
            "object_randomize_with_argument" => "PASS constrained randomize argument",
            _ => unreachable!(),
        };
        passes(source, expected);
    }
    accepts(
        "scope_randomize_capture",
        r#"module t; initial begin int ok; ok = std::randomize(later); end
int later = 9; endmodule"#,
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
    let error = match xezim::simulate(
        "module top; initial $display(\"%0d\", nosuchvar); endmodule",
        20,
    ) {
        Ok(result) => panic!("undeclared identifier accepted: {:?}", result.output),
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
    let error = match xezim::simulate(
        "module top; initial $display(\"%0d\", myl(1)); let myl(x) = x + 1; endmodule",
        20,
    ) {
        Ok(result) => panic!("let forward reference accepted: {:?}", result.output),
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
        assert!(xezim::simulate(src, 10).is_err(), "{case} must be rejected");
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
        xezim::simulate(
            "module top; initial y = f(1); let f(a) = a + 1; int y; endmodule",
            10
        )
        .is_err(),
        "forward reference to a module-scope let is illegal (§23.11.1)"
    );
    assert!(
        xezim::simulate(
            "module top; if (1) begin : g initial y = f(1); let f(a) = a + 1; \
             int y; end endmodule",
            10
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
        assert!(xezim::simulate(src, 10).is_err(), "{case} must be rejected");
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
        assert!(xezim::simulate(&src, 10).is_err(), "{case} must be rejected");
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
        assert!(xezim::simulate(src, 10).is_err(), "{case} must be rejected");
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
        assert!(xezim::simulate(src, 10).is_err(), "{case} must be rejected");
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
