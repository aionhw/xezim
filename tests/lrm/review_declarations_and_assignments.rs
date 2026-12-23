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

/// §5.7.1, §11.5.1: a sized signed literal keeps its sign in a driver and an event control.
#[test]
fn signed_literal_selects_use_the_declared_label() {
    assert_eq!(
        output(
            r#"
module top;
  wire [3:-1] a1;
  wire [3:-1] a2;
  logic s;
  int n;
  assign a1[2'sb11] = s;
  assign a2[3'sb111 +: 2] = {s, s};
  always @(posedge a1[2'sb11]) n++;
  initial begin
    s = 0;
    #1 s = 1;
    #1 $display("a1=%b a2=%b n=%0d", a1, a2, n);
  end
endmodule
"#
        ),
        ["a1=zzzz1 a2=zzz11 n=1"]
    );
}

/// §10.6.2: release restores the net driver for the selected bits while the remaining bits stay forced.
#[test]
fn partial_release_preserves_the_other_bits_of_a_whole_force() {
    assert_eq!(
        output(
            r#"
module top;
  typedef struct packed {
    logic [3:0] hi;
    logic [3:0] lo;
  } pair_t;
  logic [3:0] a = 4'd3, b = 4'd9;
  logic [7:0] force_value = 8'hc4;
  wire pair_t sn;
  wire [7:0] v;
  assign sn = {a, b};
  assign v = {a, b};
  initial begin
    #1 force sn = 8'hc4; force v = force_value;
    #1 $display("forced:          sn=%h v=%h", sn, v);
    release sn.lo; release v[3:0];
    #1 $display("low part freed:  sn=%h v=%h", sn, v);
    b = 4'd6; force_value = 8'he4;
    #1 $display("driver changed:  sn=%h v=%h", sn, v);
    release sn; release v;
    #1 $display("all released:    sn=%h v=%h", sn, v);
    $finish;
  end
endmodule
"#
        ),
        [
            "forced:          sn=c4 v=c4",
            "low part freed:  sn=c9 v=c9",
            "driver changed:  sn=c6 v=e6",
            "all released:    sn=36 v=36"
        ]
    );
}

/// §11.5.1: a wide out-of-range index reads X and does not update an element of an unpacked array.
#[test]
fn wide_bit_indices_do_not_alias_low_bits() {
    assert_eq!(
        output(
            r#"
module top;
  logic [7:0] m [0:2];
  logic [7:0] v = 8'hff;
  logic [39:0] near = 40'd9, wide = 40'h1_0000_0003;
  logic [95:0] wider = 96'h1_0000_0000_0000_0003;
  initial begin
    m[0] = 8'hff;
    $display("read:  v[near]=%b v[wide]=%b m[0][near]=%b m[0][wide]=%b",
             v[near], v[wide], m[0][near], m[0][wide]);
    m[0] = 8'h00; m[0][near] = 1'b1; $display("write: near m[0]=%h", m[0]);
    m[0] = 8'h00; m[0][wide] = 1'b1; $display("write: wide m[0]=%h", m[0]);
    m[0][wider] = 1'b1;
    $display("over 64 bits: read=%b write=%h", v[wider], m[0]);
  end
endmodule
"#
        ),
        [
            "read:  v[near]=x v[wide]=x m[0][near]=x m[0][wide]=x",
            "write: near m[0]=00",
            "write: wide m[0]=00",
            "over 64 bits: read=x write=00"
        ]
    );
}

/// §7.4.5, §23.6: use the full hierarchy to find an array from a task or function.
#[test]
fn top_subroutines_access_hierarchical_multidimensional_arrays() {
    assert_eq!(
        output(
            r#"
module child;
  logic [7:0] m1 [0:1];
  logic [7:0] m2 [0:1][0:1];
  initial begin m1[1] = 8'h11; m2[1][0] = 8'h22; m2[0][1] = 8'h00; end
endmodule
module top;
  child u();
  logic [7:0] own [0:1][0:1];
  task rd;
    $display("task read:    m1=%h m2=%h", u.m1[1], u.m2[1][0]);
  endtask
  function logic [7:0] get(int i);
    return u.m2[i][0];
  endfunction
  task wr;
    u.m2[0][1] = 8'h66;
  endtask
  initial begin
    #1;
    $display("initial read: m1=%h m2=%h", u.m1[1], u.m2[1][0]);
    rd;
    $display("function:     m2=%h", get(1));
    wr;
    $display("task write:   m2=%h", u.m2[0][1]);
    $finish;
  end
endmodule
"#
        ),
        [
            "initial read: m1=11 m2=22",
            "task read:    m1=11 m2=22",
            "function:     m2=22",
            "task write:   m2=66"
        ]
    );
}

/// §8.7: the class handle assigned in an event-controlled always block must be constructed.
#[test]
fn event_controlled_always_constructs_the_target_class() {
    assert_eq!(
        output(
            r#"
class A;
  int x;
  function new(int v); x = v; endfunction
endclass
class N;
  int x = 5;
endclass
module top;
  bit clk;
  A a1, a2, a3, a4;
  N n1;
  function automatic A make(int v); A t = new(v); return t; endfunction
  always @(posedge clk) a1 = new(7);
  always begin @(posedge clk); a2 = new(7); end
  always @(posedge clk) a3 = make(7);
  initial begin @(posedge clk); a4 = new(7); end
  always @(posedge clk) n1 = new;
  initial begin
    #1 clk = 1;
    #1;
    $display("always, new(7):     null=%b", a1 == null);
    $display("always @ inside:    null=%b", a2 == null);
    $display("always, function:   null=%b", a3 == null);
    $display("initial, new(7):    null=%b", a4 == null);
    $display("always, new:        null=%b", n1 == null);
    $display("always, new: x=%0d", n1.x);
    $finish;
  end
endmodule
"#
        ),
        [
            "always, new(7):     null=0",
            "always @ inside:    null=0",
            "always, function:   null=0",
            "initial, new(7):    null=0",
            "always, new:        null=0",
            "always, new: x=5"
        ]
    );
}

/// §9.3.2, §9.4.3: a parent activation's write wakes a fork child that shares the local.
#[test]
fn parent_frame_writes_wake_detached_fork_waiters() {
    assert_eq!(
        output(
            r#"
class C;
  task automatic with_join_none();
    int y = 0;
    fork
      begin wait (y == 7); $display("join_none: woke at %0t", $time); end
    join_none
    #5 y = 7;
    #10;
  endtask
  task automatic with_join();
    int y = 0;
    fork
      begin wait (y == 7); $display("join:      woke at %0t", $time); end
      #5 y = 7;
    join
  endtask
endclass
module top;
  C c = new;
  task automatic with_event();
    int y = 0;
    fork
      begin
        @(y); $display("event:     woke at %0t value %0d", $time, y);
        @y; $display("bare:      woke at %0t value %0d", $time, y);
      end
    join_none
    #5 y = 7;
    #5 y = 9;
    #5;
  endtask
  initial begin
    c.with_join_none();     // y written at 5
    $display("back at %0t", $time);
    c.with_join();          // y written at 20
    #20 $display("done at %0t", $time);
    with_event();
    $finish;
  end
endmodule
"#
        ),
        [
            "join_none: woke at 5",
            "back at 15",
            "join:      woke at 20",
            "done at 40",
            "event:     woke at 45 value 7",
            "bare:      woke at 50 value 9",
        ]
    );
}

/// §9.4.3, §13.5.2: a ref write changes the caller's automatic at the time of the write.
#[test]
fn ref_write_wakes_waiters_before_the_task_returns() {
    assert_eq!(
        output(
            r#"
class C;
  task automatic clear_and_return(ref bit r);
    #5 r = 0;
  endtask
  task automatic clear_and_stay(ref bit r);
    #5 r = 0;
    #20;
  endtask
  task automatic returns();
    bit p = 1;
    fork
      clear_and_return(p);
      begin wait (p == 0); $display("writer returns:       woke at %0t", $time); end
    join
  endtask
  task automatic stays();
    bit p = 1;
    fork
      clear_and_stay(p);
      begin wait (p == 0); $display("writer stays running: woke at %0t", $time); end
    join
  endtask
endclass
module top;
  C c = new;
  task automatic clear_and_stay_m(ref bit r);
    #5 r = 0;
    #20;
  endtask
  task automatic stays_m();
    bit p = 1;
    fork
      clear_and_stay_m(p);
      begin wait (p == 0); $display("module task, stays:   woke at %0t", $time); end
    join
  endtask
  initial begin
    c.returns();        // written at 5
    stays_m();          // written at 10
    #30;
    c.stays();          // written at 65
    $display("done at %0t", $time);
    $finish;
  end
endmodule
"#
        ),
        [
            "writer returns:       woke at 5",
            "module task, stays:   woke at 10",
            "writer stays running: woke at 65",
            "done at 85"
        ]
    );
}

/// §6.16, §13.5.2: a write through a string ref may change its length.
#[test]
fn ref_write_preserves_the_full_value_of_an_automatic_string() {
    assert_eq!(
        output(
            r#"
module top;
  task automatic update(ref string name);
    name = "long";
    #5;
  endtask
  task automatic outer;
    string s = "x";
    update(s);
    $display("name=%s len=%0d", s, s.len());
  endtask
  initial begin
    outer();
    $finish;
  end
endmodule
"#
        ),
        ["name=long len=4"]
    );
}

/// §7.5.1, §7.5.3, §7.10: replacement and deletion both empty the previous rows.
#[test]
fn reallocating_sequence_rows_drops_their_previous_contents() {
    assert_eq!(
        output(
            r#"
module top;
  int dq [][$], dd [][], qq [$][$], da [][int];
  int u [$] = '{1, 2, 3};
  initial begin
    dq = new[2]; dq[0] = u;
    dq.delete(); dq = new[2];
    $display("[][$]   delete, new: row 0 has %0d", dq[0].size());
    dq[0] = u; dq = new[2];
    $display("[][$]   new again:   row 0 has %0d", dq[0].size());
    dd = new[2]; dd[0] = new[3];
    dd.delete(); dd = new[2];
    $display("[][]    delete, new: row 0 has %0d", dd[0].size());
    dd[0] = new[3]; dd = new[2];
    $display("[][]    new again:   row 0 has %0d", dd[0].size());
    da = new[2]; da[0][5] = 1;
    da.delete(); da = new[2];
    $display("[][int] delete, new: row 0 has %0d", da[0].num());
    qq.push_back(u); qq.delete();
    $display("[$][$]  delete:      %0d rows", qq.size());
  end
endmodule
"#
        ),
        [
            "[][$]   delete, new: row 0 has 0",
            "[][$]   new again:   row 0 has 0",
            "[][]    delete, new: row 0 has 0",
            "[][]    new again:   row 0 has 0",
            "[][int] delete, new: row 0 has 0",
            "[$][$]  delete:      0 rows"
        ]
    );
}

/// §26.3: an imported function uses the package's storage in every caller.
#[test]
fn imported_function_keeps_its_package_scope() {
    assert_eq!(output(r#"
package p;
  int x = 5;
  function int read_value(); return x + 1; endfunction
endpackage
module top;
  import p::read_value;
  int x = 100, a;
  always_comb a = read_value();
  initial #1 $display("%0d %0d %0d", a, read_value(), p::x);
endmodule
"#), ["6 6 5"]);
}

/// §9.4.2: event expressions over object properties follow writes even if
/// the handle receives its object after the listener initially arms.
#[test]
fn property_event_follows_a_handle_initialized_after_the_wait() {
    assert_eq!(output(r#"
module top;
  class C; logic [7:0] v; endclass
  C c;
  int changes = 0, edges = 0;
  always @(c.v) changes++;
  always @(posedge c.v) edges++;
  initial begin
    c = new;
    #1 c.v = 1;
    #1 c.v = 2;
    #1 $display("%0d %0d", changes, edges);
    $finish;
  end
endmodule
"#), ["2 1"]);
}

/// §7.8.5, §8.25: the receiver's specialization selects the key type.
#[test]
fn associative_struct_key_uses_the_receivers_type_parameter() {
    assert_eq!(output(r#"
module top;
  typedef struct { int a; int b; } key_t;
  class C #(type K = int);
    int m [K];
    function void set(K key, int v); m[key] = v; endfunction
  endclass
  C #(key_t) c = new;
  C #(int) d = new;
  key_t first = '{1, 2}, second = '{1, 3};
  initial begin
    c.set(first, 5);
    c.m[second] = 6;
    d.m[1] = 7;
    $display("%0d %0d %0d %0d", c.m[first], c.m[second], c.m.num(), d.m[1]);
  end
endmodule
"#), ["5 6 2 7"]);
}

/// §11.4.11: an unknown condition selects null or the empty string for
/// differing values, including in compiled combinational expressions.
#[test]
fn combinational_conditionals_merge_strings_and_class_handles() {
    assert_eq!(output(r#"
module top;
  class C; int value; endclass
  C left = new, right = new, continuous_handle, comb_handle;
  string left_text = "left", right_text = "right";
  string continuous_string, comb_string;
  logic control;
  assign continuous_handle = control ? left : right;
  assign continuous_string = control ? left_text : right_text;
  always_comb begin
    comb_handle = control ? left : right;
    comb_string = control ? left_text : right_text;
  end
  initial begin
    #1 $display("%b %b '%s' '%s'", continuous_handle == null, comb_handle == null,
                continuous_string, comb_string);
    control = 0;
    #1 $display("%b %b '%s' '%s'", continuous_handle == right, comb_handle == right,
                continuous_string, comb_string);
  end
endmodule
"#), ["1 1 '' ''", "1 1 'right' 'right'"]);
}

/// §8.9, §9.2.2.2, §10.3: a static class array is a live operand.
#[test]
fn static_array_writes_wake_combinational_readers() {
    assert_eq!(output(r#"
module top;
  class C; static logic [7:0] data [2]; endclass
  wire [7:0] continuous_read;
  logic [7:0] comb_read;
  assign continuous_read = C::data[1];
  always_comb comb_read = C::data[1] + 1;
  initial begin
    #1 C::data[1] = 8'h34;
    #1 $display("%h %h", continuous_read, comb_read);
    C::data[1] = 8'h56;
    #1 $display("%h %h", continuous_read, comb_read);
  end
endmodule
"#), ["34 35", "56 57"]);
}

/// §7.8.5, §7.10.1: selecting a handle from a collection preserves the
/// destination property's key and element declarations.
#[test]
fn collection_of_handles_can_write_struct_keys_and_queue_elements() {
    assert_eq!(output(r#"
module top;
  typedef struct { int x; int y; } pair_t;
  class C;
    int values [pair_t];
    pair_t pairs [$];
  endclass
  C c = new;
  C items [int];
  pair_t key = '{1, 2};
  initial begin
    items[9] = c;
    items[9].values[key] = 8;
    items[9].pairs[0] = '{2, 3};
    items[9].pairs[2] = '{4, 5};
    $display("%0d %0d %0d %0d", c.values[key], c.pairs.size(),
              c.pairs[0].x, c.pairs[0].y);
  end
endmodule
"#), ["8 1 2 3"]);
}

/// §9.2.2.2, §20.7: a hierarchical size query tracks changes to the row.
#[test]
fn hierarchical_size_query_tracks_resized_collections() {
    assert_eq!(output(r#"
module child;
  int values [];
  int items [$];
endmodule
module top;
  child u();
  int a, b;
  assign a = $size(u.values);
  always_comb b = $size(u.items);
  initial begin
    #1 u.values = new[4];
    u.items = '{1, 2};
    #1 $display("%0d %0d", a, b);
    u.values = new[7];
    u.items.push_back(3);
    #1 $display("%0d %0d", a, b);
  end
endmodule
"#), ["4 2", "7 3"]);
}

/// §7.2.2, §11.5.1: a bit of an unpacked struct field is written to the
/// same member storage as a whole field or a part-select.
#[test]
fn bit_select_writes_reach_struct_fields_in_class_collections() {
    assert_eq!(output(r#"
module top;
  typedef struct { logic [6:3] field; int other; } item_t;
  class C;
    item_t fixed_items [2];
    item_t queued [$];
    item_t indexed [int];
  endclass
  C c = new;
  item_t zero = '{0, 42};
  int index = 4;
  initial begin
    c.fixed_items[1] = zero;
    c.queued.push_back(zero);
    c.indexed[7] = zero;
    c.fixed_items[1].field[index] = 1;
    c.queued[0].field[index] = 1;
    c.indexed[7].field[index] = 1;
    $display("%h %h %h %0d", c.fixed_items[1].field,
              c.queued[0].field, c.indexed[7].field, c.indexed[7].other);
  end
endmodule
"#), ["2 2 2 42"]);
}

/// §6.16, §7.4.5: an inner dimension selects a whole string; a further
/// index selects one character.
#[test]
fn nested_collection_selects_preserve_string_type_and_contents() {
    assert_eq!(output(r#"
module top;
  class C;
    string items [int][$];
  endclass
  C c = new;
  string rows [][2];
  initial begin
    rows = new[2];
    rows[1][0] = "ab";
    c.items[3].push_back("ab");
    $display("%b %b %0d %0d", rows[1][0] == "ab", c.items[3][0] == "ab",
              rows[1][0].len(), c.items[3][0].len());
    rows[1][0][1] = "c";
    $display("%s", rows[1][0]);
  end
endmodule
"#), ["1 1 2 2", "ac"]);
}

/// §11.6.1: the return width cannot widen the packed fields in a comparison.
#[test]
fn packed_formal_field_comparison_uses_the_operand_width() {
    assert_eq!(output(r#"
module top;
  typedef struct packed { logic [7:0] field; logic flag; } item_t;
  item_t [1:0] values = {9'h0, 8'hff, 1'b1};
  function automatic logic [15:0] compare(item_t [1:0] arg, int index);
    $display("compare");
    return arg[index].field < (arg[0].field << 1);
  endfunction
  initial $display("%0d", compare(values, 0));
endmodule
"#), ["compare", "0"]);
}

/// §7.8.6, §10.9.2: a fully indexed associative element takes the packed
/// structure's pattern and records the key in its row.
#[test]
fn packed_pattern_writes_a_three_dimensional_associative_element() {
    assert_eq!(output(r#"
module top;
  typedef struct packed { logic [7:0] x; logic [7:0] y; } pair_t;
  class C;
    pair_t items [int][int][int];
  endclass
  C c = new;
  initial begin
    c.items[2][1][3] = '{1, 2};
    $display("%0d %0d %0d", c.items[2][1].num(),
             c.items[2][1][3].x, c.items[2][1][3].y);
  end
endmodule
"#), ["1 1 2"]);
}

/// §8.25: the class parameter owns the packed width, including stores
/// through a method and to elements of a fixed-size property array.
#[test]
fn class_parameter_width_survives_a_same_named_module_parameter() {
    assert_eq!(output(r#"
module top;
  localparam int W = 32;
  class C #(int W = 8);
    logic [W-1:0] value;
    logic [W-1:0] items [2];
    function void set(logic [15:0] data); value = data; endfunction
  endclass
  C #(12) c = new;
  initial begin
    c.value = 12'habc;
    c.items[1] = 12'hdef;
    $display("%h %0d %h", c.value, $bits(c.value), c.items[1]);
    c.set(12'h123);
    $display("%h", c.value);
  end
endmodule
"#), ["abc 12 def", "123"]);
}

/// §7.8.6, §8.9, §8.25: a static property has one store per specialization,
/// with the same nested keys when reached through a class or a handle.
#[test]
fn static_collection_patterns_share_rows_with_handle_access() {
    assert_eq!(output(r#"
module top;
  typedef struct { int x; int y; } pair_t;
  class C #(int N = 2);
    static pair_t fixed_rows [2][int];
    static pair_t assoc_rows [int][int];
  endclass
  C #(2) first = new;
  C #(3) second = new;
  initial begin
    C#(2)::fixed_rows[1][2] = '{3, 7};
    C#(2)::assoc_rows[1][2] = '{4, 8};
    C#(3)::assoc_rows[1][2] = '{5, 9};
    $display("%0d %0d %0d %0d", first.fixed_rows[1].num(),
              first.fixed_rows[1][2].x, first.assoc_rows[1][2].x,
              second.assoc_rows[1][2].x);
  end
endmodule
"#), ["1 3 4 5"]);
}
