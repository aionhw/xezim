fn output(source: &str) -> Vec<String> {
    xezim::simulate(source, 100)
        .expect("simulate")
        .output
        .iter()
        .map(|line| line.message.trim().to_owned())
        .collect()
}

/// §11.12, §23.9: a block-local declaration hides a later module let.
#[test]
fn local_variable_shadows_a_later_let() {
    assert_eq!(output(r#"
module top;
  initial begin
    int x;
    x = 1;
    $display("value=%0d", x);
  end
  let x = 2;
endmodule
"#), ["value=1"]);
}

/// §14.14, §23.4: each syntactically nested module owns its clocking block.
#[test]
fn nested_global_clocks_have_separate_scopes() {
    assert_eq!(output(r#"
module top;
  bit outer_clk;
  module inner;
    bit inner_clk;
    global clocking inner_g @(posedge inner_clk); endclocking
    initial begin
      #1 inner_clk = 1;
    end
    initial begin
      @($global_clock);
      $display("inner at %0t", $time);
    end
  endmodule
  inner i();
  global clocking outer_g @(posedge outer_clk); endclocking
  initial begin
    #2 outer_clk = 1;
  end
  initial begin
    @($global_clock);
    $display("outer at %0t", $time);
  end
endmodule
"#), ["inner at 1", "outer at 2"]);
}

/// §9.3.2 and §13.5.2: diagnose detached ref use and identify the first
/// formal of a static task in declaration order.
#[test]
fn ref_checks_visit_parentheses_and_report_the_first_static_formal() {
    for expr in ["(value)", "int'(value)", "{value, value}"] {
        let source = format!(r#"
module top;
  task automatic t(ref int value);
    fork $display({expr}); join_none
  endtask
  int v;
  initial t(v);
endmodule
"#);
        let error = xezim::simulate(&source, 10).err().expect("detached ref use");
        assert!(error.contains("ref formal 'value'"), "{error}");
    }
    let error = xezim::simulate(r#"
module top;
  task t(ref int alpha, ref int beta, ref int gamma, ref int delta);
  endtask
endmodule
"#, 10).err().expect("static ref task");
    assert!(error.contains("ref argument 'alpha'"), "{error}");
}

/// §6.5 and §23.2.2.4: a default input actual applies only when unconnected.
#[test]
fn input_defaults_are_connection_defaults() {
    assert_eq!(output(r#"
module child(input logic a = 0, output logic y);
  assign a = 1'b1;
  assign y = a;
endmodule
module top;
  logic y1, y2;
  child u1(.a(1'b1), .y(y1));
  child u2(.y(y2));
  initial #1 $display("bound=%b default=%b", y1, y2);
endmodule
"#), ["bound=1 default=0"]);
}

/// §10.3.3, §10.3.4, §28.12: the concatenation captures one RHS and delay
/// for the whole assignment while the leaves retain their drive strength.
#[test]
fn strength_concatenation_evaluates_once_and_keeps_dynamic_delay() {
    assert_eq!(output(r#"
module top;
  wire [1:0] a;
  wire hi, lo;
  int ticks = 5, calls = 0;
  logic [3:0] v = 0;
  function automatic logic [3:0] f(input logic [3:0] x);
    calls++;
    return x + calls;
  endfunction
  assign (weak0, weak1) #(ticks) {a,{hi,lo}} = f(v);
  always @(a or hi or lo) $display("at %0t: %0d %0d %v", $time, a, {hi,lo}, lo);
  initial begin
    #10 v = 3;
    #10 $display("calls=%0d", calls);
  end
endmodule
"#), ["at 5: 0 1 We1", "at 15: 1 1 We1", "calls=2"]);
}

/// §6.22.1, §8.20: a typedef's unpacked bounds participate in matching.
#[test]
fn virtual_signatures_match_array_bounds() {
    for (base_type, formal, accepted) in [
        ("int", "p::row_t value", false),
        ("int", "row_t value", false),
        ("p::row_t", "long_row_t value", false),
        ("p::row_t", "int value[1:0]", false),
        ("p::row_t", "int value[0:1]", true),
        ("p::row_t", "p::row_t value", true),
        ("p::row_t", "alias_t value", true),
    ] {
        let source = format!(r#"
package p;
  typedef int row_t[2];
  typedef int long_row_t[3];
  typedef row_t alias_t;
endpackage
import p::*;
class base;
  virtual function void f({base_type} value); endfunction
endclass
class derived extends base;
  virtual function void f({formal}); endfunction
endclass
module top;
  derived d;
endmodule
"#);
        let error = xezim::simulate(&source, 1).err();
        if accepted {
            assert!(error.is_none(), "{formal}: {error:?}");
        } else {
            assert!(error.is_some_and(|e| e.contains("argument 'value' type is incompatible")),
                    "{base_type} vs {formal}");
        }
    }
}

/// §10.4.2, §10.9: an NBA captures the values and index before its update.
#[test]
fn positional_pattern_nbas_write_the_captured_leaves() {
    assert_eq!(output(r#"
module top;
  int arr[2] = '{1, 2};
  int a[2], b, idx = 0;
  bit clk;
  initial begin
    '{a[idx++], b} <= #2 arr;
    arr = '{3, 4};
    #1 $display("before %0d %0d idx=%0d", a[0], b, idx);
    #2 $display("delayed %0d %0d", a[0], b);
    '{a[idx], b} <= @(posedge clk) arr;
    idx = 0;
    arr = '{5, 6};
    #1 clk = 1;
    #1 $display("event %0d %0d %0d", a[0], a[1], b);
  end
endmodule
"#), ["before 0 0 idx=1", "delayed 1 2", "event 1 3 4"]);
}

/// §4.7: the opt-in settle preserves the serial observer pass for a
/// level-sensitive block that reads a cyclic combinational cone.
#[test]
fn bsp_settles_cyclic_drivers_before_read_only_always_blocks() {
    let dir = std::env::temp_dir().join(format!("xezim_bsp_observer_{}", std::process::id()));
    std::fs::create_dir(&dir).expect("temporary design directory");
    let path = dir.join("design.sv");
    std::fs::write(&path, r#"
module top;
  logic s = 0;
  logic [3:0] a = 0;
  wire [3:0] u, v;
  assign u = s ? v : a;
  assign v = s ? a : u + 4'd1;
  always @(*) if (v !== u + 4'd1) $display("early observer");
  initial begin
    #1 a = 3;
    #1 a = 7;
    #1 $display("done");
    $finish;
  end
endmodule
"#).expect("write design");
    let outcomes: Vec<_> = ["XEZIM_BSP_SETTLE", "XEZIM_BSP_SHADOW"]
        .into_iter()
        .map(|mode| std::process::Command::new(env!("CARGO_BIN_EXE_xezim"))
            .current_dir(&dir)
            .env_remove("XEZIM_BSP_SETTLE")
            .env_remove("XEZIM_BSP_SHADOW")
            .env(mode, "1")
            .args(["--no-cache", "--simulate"])
            .arg(&path)
            .output()
            .expect("run levelized settle"))
        .collect();
    std::fs::remove_dir_all(dir).expect("remove temporary design directory");
    for out in outcomes {
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(stdout.lines().any(|line| line.trim() == "done"), "{stdout}");
        assert!(!stdout.contains("early observer"), "{stdout}");
    }
}

/// §14.14: the nested interface owns its clock, independently of its module.
#[test]
fn nested_interface_global_clock_is_lexically_scoped() {
    assert_eq!(output(r#"
module top;
  bit outer_clk;
  interface nested;
    bit inner_clk;
    global clocking inner_g @(posedge inner_clk); endclocking
    initial #1 inner_clk = 1;
    initial begin
      @($global_clock);
      $display("inner at %0t", $time);
    end
  endinterface
  nested n();
  global clocking outer_g @(posedge outer_clk); endclocking
  initial #2 outer_clk = 1;
  initial begin
    @($global_clock);
    $display("outer at %0t", $time);
  end
  initial #3 $finish;
endmodule
"#), ["inner at 1", "outer at 2"]);
}

/// §7.2.1, §13.4.3: same-named constant functions can return different packed layouts.
#[test]
fn constant_call_member_uses_the_local_return_type() {
    assert_eq!(output(r#"
module first(output logic [7:0] value);
  typedef struct packed { logic [7:0] field; logic [7:0] pad; } first_result_t;
  function automatic first_result_t make_value();
    return 16'h1234;
  endfunction
  localparam logic [7:0] FIELD = make_value().field;
  assign value = FIELD;
endmodule
module second(output logic [7:0] value);
  typedef struct packed { logic [7:0] pad; logic [7:0] field; } second_result_t;
  function automatic second_result_t make_value();
    return 16'h5678;
  endfunction
  localparam logic [7:0] FIELD = make_value().field;
  assign value = FIELD;
endmodule
module top;
  wire [7:0] a, b;
  first f(a);
  second s(b);
  initial #1 begin
    $display("fields=%h %h", a, b);
    $finish;
  end
endmodule
"#), ["fields=12 78"]);
}

/// §7.6, §10.3, §11.4.11: a continuous assignment drives each destination
/// element. In the ambiguous case a differing element takes its default.
#[test]
fn continuous_array_conditional_drives_whole_elements() {
    assert_eq!(output(r#"
module top;
  logic sel = 0;
  logic [7:0] a[2] = '{1, 2}, b[2] = '{3, 2};
  wire [7:0] result[2];
  assign result = sel ? a : b;
  initial begin
    #1 $display("%h %h", result[0], result[1]);
    sel = 1;
    #1 $display("%h %h", result[0], result[1]);
    sel = 1'bx;
    #1 $display("%h %h", result[0], result[1]);
    $finish;
  end
endmodule
"#), ["03 02", "01 02", "xx 02"]);
}
