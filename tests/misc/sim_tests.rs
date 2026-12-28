//! Simulation tests for the SystemVerilog compiler/simulator.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use xezim::compiler::Value;
use xezim::{simulate, simulate_multi};

fn sim_ok(src: &str) -> xezim::compiler::Simulator {
    match simulate(src, 100_000) {
        Ok(sim) => sim,
        Err(e) => panic!("Simulation failed: {}", e),
    }
}

fn sim_ok_plusargs(src: &str, plusargs: &[&str]) -> xezim::compiler::Simulator {
    let source = src.to_string();
    let plusargs_vec: Vec<String> = plusargs.iter().map(|s| (*s).to_string()).collect();
    match simulate_multi(
        &[source],
        100_000,
        None,
        &[],
        &[],
        None,
        false,
        None,
        None,
        &[],
        &plusargs_vec,
        None,
        &[],
        0,
        u64::MAX,
        None,
        &[],
        None,
        None,
        None,
        None,
        false,
    ) {
        Ok(sim) => sim,
        Err(e) => panic!("Simulation failed: {}", e),
    }
}

fn temp_file_path(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut p = std::env::temp_dir();
    p.push(format!("xezim_{}_{}_{}", tag, std::process::id(), nanos));
    p
}

#[test]
fn test_sim_test_plusargs() {
    let sim = sim_ok_plusargs(
        "
        module test;
            int a, b;
            initial begin
                a = $test$plusargs(\"FOO\");
                b = $test$plusargs(\"BAR\");
                $display(\"a=%0d b=%0d\", a, b);
                $finish;
            end
        endmodule
        ",
        &["+FOO", "+N=42"],
    );
    assert!(sim.output[0].message.contains("a=1 b=0"));
}

#[test]
fn test_sim_value_plusargs() {
    let sim = sim_ok_plusargs(
        "
        module test;
            int n;
            initial begin
                n = 0;
                if ($value$plusargs(\"N=%0d\", n))
                    $display(\"n=%0d\", n);
                else
                    $display(\"n=miss\");
                $finish;
            end
        endmodule
        ",
        &["+N=123"],
    );
    assert!(sim.output[0].message.contains("n=123"));
}

#[test]
fn test_sim_readmemh_loads_array_data() {
    let mem_path = temp_file_path("readmemh.hex");
    let out_path = temp_file_path("readmemh.out");
    fs::write(&mem_path, "01\nab\n0f\n").expect("write mem file");
    let mem_path_sv = mem_path.to_string_lossy().replace('\\', "\\\\");
    let out_path_sv = out_path.to_string_lossy().replace('\\', "\\\\");
    let src = format!(
        "
        module test;
            reg [7:0] mem [0:3];
            integer fd;
            initial begin
                $readmemh(\"{}\", mem);
                fd = $fopen(\"{}\", \"w\");
                $fwrite(fd, \"%02h %02h %02h\\n\", mem[0], mem[1], mem[2]);
                $fclose(fd);
                $finish;
            end
        endmodule
        ",
        mem_path_sv, out_path_sv
    );
    let _sim = sim_ok(&src);
    let contents = fs::read_to_string(&out_path).expect("read readmemh output");
    let _ = fs::remove_file(&mem_path);
    let _ = fs::remove_file(&out_path);
    assert_eq!(contents, "01 ab 0f\n");
}

#[test]
fn test_sim_fopen_fwrite_fclose_writes_file() {
    let out_path = temp_file_path("fwrite.out");
    let out_path_sv = out_path.to_string_lossy().replace('\\', "\\\\");
    let src = format!(
        "
        module test;
            integer fd;
            initial begin
                fd = $fopen(\"{}\", \"w\");
                $fwrite(fd, \"hello %0d\\n\", 42);
                $fclose(fd);
                $finish;
            end
        endmodule
        ",
        out_path_sv
    );
    let _sim = sim_ok(&src);
    let contents = fs::read_to_string(&out_path).expect("read fwrite output");
    let _ = fs::remove_file(&out_path);
    assert_eq!(contents, "hello 42\n");
}

#[test]
fn test_value_arithmetic() {
    let a = Value::from_u64(10, 32);
    let b = Value::from_u64(3, 32);
    assert_eq!(a.add(&b).to_u64(), Some(13));
    assert_eq!(a.sub(&b).to_u64(), Some(7));
    assert_eq!(a.mul(&b).to_u64(), Some(30));
}

#[test]
fn test_value_bitwise() {
    let a = Value::from_u64(0b1100, 4);
    let b = Value::from_u64(0b1010, 4);
    assert_eq!(a.bitwise_and(&b).to_u64(), Some(0b1000));
    assert_eq!(a.bitwise_or(&b).to_u64(), Some(0b1110));
    assert_eq!(a.bitwise_xor(&b).to_u64(), Some(0b0110));
}

#[test]
fn test_sim_assign_and() {
    let sim = sim_ok(
        "
        module test;
            logic a, b, y;
            assign y = a & b;
            initial begin
                a = 1; b = 1; #1;
                $display(\"y = %b\", y);
                a = 1; b = 0; #1;
                $display(\"y = %b\", y);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("y = 1"));
    assert!(sim.output[1].message.contains("y = 0"));
}

#[test]
fn test_sim_assign_or() {
    let sim = sim_ok(
        "
        module test;
            logic a, b, y;
            assign y = a | b;
            initial begin
                a = 0; b = 0; #1; $display(\"%b\", y);
                a = 1; b = 0; #1; $display(\"%b\", y);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("0"));
    assert!(sim.output[1].message.contains("1"));
}

#[test]
fn test_sim_assign_xor() {
    let sim = sim_ok(
        "
        module test;
            logic a, b, y;
            assign y = a ^ b;
            initial begin
                a = 1; b = 1; #1; $display(\"%b\", y);
                a = 1; b = 0; #1; $display(\"%b\", y);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("0"));
    assert!(sim.output[1].message.contains("1"));
}

#[test]
fn test_sim_not() {
    let sim = sim_ok(
        "
        module test;
            logic a, y;
            assign y = ~a;
            initial begin
                a = 0; #1; $display(\"%b\", y);
                a = 1; #1; $display(\"%b\", y);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("1"));
    assert!(sim.output[1].message.contains("0"));
}

#[test]
fn test_sim_multibit_add() {
    let sim = sim_ok(
        "
        module test;
            logic [7:0] a, b, sum;
            assign sum = a + b;
            initial begin
                a = 100; b = 55; #1;
                $display(\"sum=%0d\", sum);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("sum=155"));
}

#[test]
fn test_sim_ternary_mux() {
    let sim = sim_ok(
        "
        module test;
            logic sel;
            logic [7:0] a, b, y;
            assign y = sel ? a : b;
            initial begin
                a = 42; b = 99;
                sel = 0; #1; $display(\"%0d\", y);
                sel = 1; #1; $display(\"%0d\", y);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("99"));
    assert!(sim.output[1].message.contains("42"));
}

#[test]
fn test_sim_concatenation() {
    let sim = sim_ok(
        "
        module test;
            logic [3:0] hi, lo;
            logic [7:0] out;
            assign out = {hi, lo};
            initial begin
                hi = 4'hA; lo = 4'h5; #1;
                $display(\"%h\", out);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("a5"));
}

#[test]
fn test_sim_always_comb_case_mux() {
    let sim = sim_ok(
        "
        module test;
            logic [1:0] sel;
            logic [7:0] a, b, c, d, y;
            always_comb begin
                case (sel)
                    2'b00: y = a;
                    2'b01: y = b;
                    2'b10: y = c;
                    default: y = d;
                endcase
            end
            initial begin
                a = 10; b = 20; c = 30; d = 40;
                sel = 0; #1; $display(\"y=%0d\", y);
                sel = 1; #1; $display(\"y=%0d\", y);
                sel = 2; #1; $display(\"y=%0d\", y);
                sel = 3; #1; $display(\"y=%0d\", y);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("y=10"));
    assert!(sim.output[1].message.contains("y=20"));
    assert!(sim.output[2].message.contains("y=30"));
    assert!(sim.output[3].message.contains("y=40"));
}

#[test]
fn test_sim_always_comb_if_else() {
    let sim = sim_ok(
        "
        module test;
            logic [7:0] a, b, max_val;
            always_comb begin
                if (a > b) max_val = a;
                else max_val = b;
            end
            initial begin
                a = 50; b = 30; #1; $display(\"max=%0d\", max_val);
                a = 10; b = 80; #1; $display(\"max=%0d\", max_val);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("max=50"));
    assert!(sim.output[1].message.contains("max=80"));
}

#[test]
fn test_sim_chained_assign() {
    let sim = sim_ok(
        "
        module test;
            logic [7:0] a, b, c;
            assign b = a + 1;
            assign c = b * 2;
            initial begin
                a = 5; #1;
                $display(\"a=%0d b=%0d c=%0d\", a, b, c);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("a=5"));
    assert!(sim.output[0].message.contains("b=6"));
    assert!(sim.output[0].message.contains("c=12"));
}

#[test]
fn test_sim_full_adder() {
    let sim = sim_ok(
        "
        module test;
            logic a, b, cin, sum, cout;
            assign sum = a ^ b ^ cin;
            assign cout = (a & b) | (cin & (a ^ b));
            initial begin
                a=0; b=0; cin=0; #1; $display(\"%b%b%b -> s=%b c=%b\", a, b, cin, sum, cout);
                a=0; b=1; cin=0; #1; $display(\"%b%b%b -> s=%b c=%b\", a, b, cin, sum, cout);
                a=1; b=1; cin=0; #1; $display(\"%b%b%b -> s=%b c=%b\", a, b, cin, sum, cout);
                a=1; b=1; cin=1; #1; $display(\"%b%b%b -> s=%b c=%b\", a, b, cin, sum, cout);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("s=0") && sim.output[0].message.contains("c=0"));
    assert!(sim.output[1].message.contains("s=1") && sim.output[1].message.contains("c=0"));
    assert!(sim.output[2].message.contains("s=0") && sim.output[2].message.contains("c=1"));
    assert!(sim.output[3].message.contains("s=1") && sim.output[3].message.contains("c=1"));
}

#[test]
fn test_sim_decoder_2to4() {
    let sim = sim_ok(
        "
        module test;
            logic [1:0] in_val;
            logic [3:0] out_val;
            assign out_val = 4'b0001 << in_val;
            initial begin
                in_val = 0; #1; $display(\"in=%0d out=%b\", in_val, out_val);
                in_val = 1; #1; $display(\"in=%0d out=%b\", in_val, out_val);
                in_val = 2; #1; $display(\"in=%0d out=%b\", in_val, out_val);
                in_val = 3; #1; $display(\"in=%0d out=%b\", in_val, out_val);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("out=0001"));
    assert!(sim.output[1].message.contains("out=0010"));
    assert!(sim.output[2].message.contains("out=0100"));
    assert!(sim.output[3].message.contains("out=1000"));
}

#[test]
fn test_sim_comparison_ops() {
    let sim = sim_ok("
        module test;
            logic [7:0] a, b;
            logic eq_r, neq_r, lt_r, gt_r, leq_r, geq_r;
            assign eq_r  = (a == b);
            assign neq_r = (a != b);
            assign lt_r  = (a < b);
            assign gt_r  = (a > b);
            assign leq_r = (a <= b);
            assign geq_r = (a >= b);
            initial begin
                a = 10; b = 20; #1;
                $display(\"eq=%b ne=%b lt=%b gt=%b le=%b ge=%b\", eq_r, neq_r, lt_r, gt_r, leq_r, geq_r);
                a = 20; b = 20; #1;
                $display(\"eq=%b ne=%b lt=%b gt=%b le=%b ge=%b\", eq_r, neq_r, lt_r, gt_r, leq_r, geq_r);
                $finish;
            end
        endmodule
    ");
    // a=10, b=20: eq=0 ne=1 lt=1 gt=0 le=1 ge=0
    assert!(sim.output[0].message.contains("eq=0"));
    assert!(sim.output[0].message.contains("lt=1"));
    // a=20, b=20: eq=1 ne=0
    assert!(sim.output[1].message.contains("eq=1"));
    assert!(sim.output[1].message.contains("ne=0"));
}

#[test]
fn test_sim_for_loop_display() {
    let sim = sim_ok(
        "
        module test;
            initial begin
                for (int i = 0; i < 4; i++) begin
                    $display(\"i=%0d\", i);
                end
                $finish;
            end
        endmodule
    ",
    );
    assert_eq!(sim.output.len(), 4);
    assert!(sim.output[0].message.contains("i=0"));
    assert!(sim.output[3].message.contains("i=3"));
}

#[test]
fn test_sim_shift_operations() {
    let sim = sim_ok(
        "
        module test;
            logic [7:0] a, shl, shr;
            assign shl = a << 2;
            assign shr = a >> 1;
            initial begin
                a = 8'b0000_1100; #1;
                $display(\"shl=%b shr=%b\", shl, shr);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("shl=00110000"));
    assert!(sim.output[0].message.contains("shr=00000110"));
}

#[test]
fn test_sim_alu() {
    let sim = sim_ok(
        "
        module test;
            logic [7:0] a, b, result;
            logic [2:0] op;
            always_comb begin
                case (op)
                    3'd0: result = a + b;
                    3'd1: result = a - b;
                    3'd2: result = a & b;
                    3'd3: result = a | b;
                    3'd4: result = a ^ b;
                    default: result = 0;
                endcase
            end
            initial begin
                a = 15; b = 10;
                op = 0; #1; $display(\"ADD: %0d\", result);
                op = 1; #1; $display(\"SUB: %0d\", result);
                op = 2; #1; $display(\"AND: %0d\", result);
                op = 3; #1; $display(\"OR:  %0d\", result);
                op = 4; #1; $display(\"XOR: %0d\", result);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("ADD: 25"));
    assert!(sim.output[1].message.contains("SUB: 5"));
}

#[test]
fn test_sim_display_hex() {
    let sim = sim_ok(
        "
        module test;
            logic [15:0] val;
            initial begin
                val = 16'hDEAD;
                $display(\"hex=%h dec=%0d bin=%b\", val, val, val);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("hex=dead"));
    assert!(sim.output[0].message.contains("dec=57005"));
}

#[test]
fn test_sim_time_display() {
    let sim = sim_ok(
        "
        module test;
            initial begin
                $display(\"t=%0t\", $time);
                #10;
                $display(\"t=%0t\", $time);
                #20;
                $display(\"t=%0t\", $time);
                $finish;
            end
        endmodule
    ",
    );
    assert_eq!(sim.output.len(), 3);
}

#[test]
fn test_sim_finish_stops() {
    let sim = sim_ok(
        "
        module test;
            initial begin
                $display(\"before\");
                $finish;
                $display(\"after\");
            end
        endmodule
    ",
    );
    assert_eq!(sim.output.len(), 1);
    assert!(sim.output[0].message.contains("before"));
}

// ═══════════════════════════════════════════════════════════════════
// SEQUENTIAL LOGIC TESTS
// ═══════════════════════════════════════════════════════════════════

#[test]
fn test_sim_dff_posedge() {
    let sim = sim_ok(
        "
        module test;
            logic clk, d, q;
            always @(posedge clk) q <= d;
            initial begin
                clk = 0; d = 1; q = 0;
                #5 clk = 1;  // posedge: q captures d=1
                #1;
                $display(\"q=%b\", q);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("q=1"));
}

#[test]
fn test_sim_dff_with_reset() {
    let sim = sim_ok(
        "
        module test;
            logic clk, rst_n;
            logic [7:0] q;
            always @(posedge clk or negedge rst_n) begin
                if (!rst_n) q <= 0;
                else q <= q + 1;
            end
            initial begin
                clk = 0; rst_n = 0; q = 0;
                #5 rst_n = 1;
                #5 clk = 1; #5 clk = 0;
                #5 clk = 1; #5 clk = 0;
                #5 clk = 1;
                #1;
                $display(\"q=%0d\", q);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("q=3"));
}

#[test]
fn test_sim_counter_posedge() {
    let sim = sim_ok(
        "
        module test;
            logic clk;
            logic [3:0] count;
            always @(posedge clk) count <= count + 1;
            initial begin
                clk = 0; count = 0;
                #5 clk = 1; #5 clk = 0;
                #5 clk = 1; #5 clk = 0;
                #5 clk = 1; #5 clk = 0;
                #5 clk = 1;
                #1;
                $display(\"count=%0d\", count);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("count=4"));
}

#[test]
fn test_sim_nba_deferred() {
    // Non-blocking assigns should be deferred: both read old values
    let sim = sim_ok(
        "
        module test;
            logic clk;
            logic [7:0] a, b;
            always @(posedge clk) begin
                a <= b;
                b <= a;
            end
            initial begin
                clk = 0; a = 8'd10; b = 8'd20;
                #5 clk = 1;
                #1;
                $display(\"a=%0d b=%0d\", a, b);
                $finish;
            end
        endmodule
    ",
    );
    // Both read old values: a gets old b (20), b gets old a (10) — swap!
    assert!(sim.output[0].message.contains("a=20"));
    assert!(sim.output[0].message.contains("b=10"));
}

#[test]
fn test_sim_blocking_vs_nonblocking() {
    // Blocking: sequential in same always block
    let sim = sim_ok(
        "
        module test;
            logic clk;
            logic [7:0] x, y;
            always @(posedge clk) begin
                x <= x + 1;
                y <= x;  // y gets OLD x (non-blocking)
            end
            initial begin
                clk = 0; x = 0; y = 0;
                #5 clk = 1; #5 clk = 0;
                #5 clk = 1;
                #1;
                $display(\"x=%0d y=%0d\", x, y);
                $finish;
            end
        endmodule
    ",
    );
    // After 2 posedges: x goes 0->1->2, y gets old x: 0->0->1
    assert!(sim.output[0].message.contains("x=2"));
    assert!(sim.output[0].message.contains("y=1"));
}

#[test]
fn test_sim_clock_forever() {
    let sim = sim_ok(
        "
        module test;
            logic clk;
            logic [3:0] count;
            always @(posedge clk) count <= count + 1;
            initial begin
                clk = 0; count = 0;
                forever #5 clk = ~clk;
            end
            initial begin
                #52;
                $display(\"count=%0d\", count);
                $finish;
            end
        endmodule
    ",
    );
    // Posedges at t=5,15,25,35,45 = 5 posedges
    assert!(sim.output[0].message.contains("count=5"));
}

#[test]
fn test_sim_shift_register() {
    let sim = sim_ok(
        "
        module test;
            logic clk, din;
            logic [3:0] sr;
            always @(posedge clk) sr <= {sr[2:0], din};
            initial begin
                clk = 0; din = 1; sr = 4'b0000;
                #5 clk = 1; #5 clk = 0; // sr=0001
                din = 0;
                #5 clk = 1; #5 clk = 0; // sr=0010
                #5 clk = 1; #5 clk = 0; // sr=0100
                din = 1;
                #5 clk = 1;              // sr=1001
                #1;
                $display(\"sr=%b\", sr);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("sr=1001"));
}

#[test]
fn test_sim_negedge() {
    let sim = sim_ok(
        "
        module test;
            logic clk;
            logic [3:0] count;
            always @(negedge clk) count <= count + 1;
            initial begin
                clk = 1; count = 0;
                #5 clk = 0;  // negedge
                #5 clk = 1;
                #5 clk = 0;  // negedge
                #1;
                $display(\"count=%0d\", count);
                $finish;
            end
        endmodule
    ",
    );
    assert!(sim.output[0].message.contains("count=2"));
}

// Regression: bytecode `expr_max_width` for `RangeSelect{Constant}` returned 1
// when slice bounds were parameter expressions like `[ENTRY_NUM-1:0]`, because
// `eval_const_expr` only handled Number/Paren/Ident and bailed on Binary{Sub}.
// The width-1 then flowed into Binary{BitAnd}'s ctx_width as Resize(_, 1),
// truncating 8-bit slices to bit 0. So `|(a[N-1:0] & b[N-1:0])` evaluated as
// `a[0] & b[0]`. Bug visible on c910 axi_fifo's pop_req. Fix: const-fold
// Binary/Unary ops in eval_const_expr; expr_max_width falls back to base
// signal width when bounds aren't const-evaluable.
#[test]
fn test_sim_param_slice_bitand_reduce_or() {
    let sim = sim_ok(
        "
        module dut(
            input  [7:0] a,
            input  [7:0] b,
            output       y
        );
            parameter ENTRY_NUM = 8;
            assign y = |(a[ENTRY_NUM-1:0] & b[ENTRY_NUM-1:0]);
        endmodule

        module test;
            reg [7:0] a, b;
            wire y;
            dut u(.a(a), .b(b), .y(y));
            initial begin
                a = 8'h01; b = 8'h01; #1; $display(\"y=%b\", y);
                a = 8'h00; b = 8'h00; #1; $display(\"y=%b\", y);
                a = 8'h02; b = 8'h02; #1; $display(\"y=%b\", y);
                a = 8'h80; b = 8'h80; #1; $display(\"y=%b\", y);
                a = 8'h02; b = 8'h04; #1; $display(\"y=%b\", y);
                $finish;
            end
        endmodule
    ",
    );
    assert!(
        sim.output[0].message.contains("y=1"),
        "bit 0 set: {}",
        sim.output[0].message
    );
    assert!(
        sim.output[1].message.contains("y=0"),
        "all zero: {}",
        sim.output[1].message
    );
    // Pre-fix bug: bit 1 set returned y=0 instead of 1.
    assert!(
        sim.output[2].message.contains("y=1"),
        "bit 1 set: {}",
        sim.output[2].message
    );
    // Pre-fix bug: bit 7 set returned y=0 instead of 1.
    assert!(
        sim.output[3].message.contains("y=1"),
        "bit 7 set: {}",
        sim.output[3].message
    );
    // Mismatched bits -> AND=0 -> y=0 (correctness check on the fix).
    assert!(
        sim.output[4].message.contains("y=0"),
        "non-overlap: {}",
        sim.output[4].message
    );
}

// Regression: 3-operand bit-AND with parameter-bounded slices on all three
// operands (the actual c910 axi_fifo shape:
//   `assign pop_req = |(pop_ptr[N-1:0] & counter_done[N-1:0] & entry_vld[N-1:0])`).
#[test]
fn test_sim_param_slice_3way_reduce_or() {
    let sim = sim_ok(
        "
        module dut(
            input  [7:0] a, b, c,
            output       y
        );
            parameter ENTRY_NUM = 8;
            assign y = |(a[ENTRY_NUM-1:0] & b[ENTRY_NUM-1:0] & c[ENTRY_NUM-1:0]);
        endmodule

        module test;
            reg [7:0] a, b, c;
            wire y;
            dut u(.a(a), .b(b), .c(c), .y(y));
            initial begin
                a = 8'h02; b = 8'hFF; c = 8'h02; #1; $display(\"y=%b\", y);
                a = 8'h00; b = 8'hFF; c = 8'h00; #1; $display(\"y=%b\", y);
                $finish;
            end
        endmodule
    ",
    );
    assert!(
        sim.output[0].message.contains("y=1"),
        "3-way bit 1: {}",
        sim.output[0].message
    );
    assert!(
        sim.output[1].message.contains("y=0"),
        "3-way zero: {}",
        sim.output[1].message
    );
}

// Regression: parameter arithmetic in slice bounds — `[N+1:N-1]`, `[N*2-1:0]`,
// `[~N:0]`. eval_const_expr now folds Add/Sub/Mul/Div/Mod/Shift/BitAnd/BitOr/
// BitXor + unary +/-/~. Each must compute the right slice width.
#[test]
fn test_sim_param_arith_slice_widths() {
    let sim = sim_ok(
        "
        module dut(
            input  [15:0] x,
            output [3:0]  s_sub,    // x[N-1:N-4]   width 4
            output [3:0]  s_add,    // x[N+3:N]     width 4
            output [7:0]  s_mul     // x[2*N-1:N]   width 8
        );
            parameter N = 8;
            assign s_sub = x[N-1:N-4];
            assign s_add = x[N+3:N];
            assign s_mul = x[2*N-1:N];
        endmodule

        module test;
            reg  [15:0] x;
            wire [3:0]  s_sub;
            wire [3:0]  s_add;
            wire [7:0]  s_mul;
            dut u(.x(x), .s_sub(s_sub), .s_add(s_add), .s_mul(s_mul));
            initial begin
                x = 16'hABCD; #1;
                $display(\"sub=%h add=%h mul=%h\", s_sub, s_add, s_mul);
                $finish;
            end
        endmodule
    ",
    );
    // x = 0xABCD = 1010_1011_1100_1101
    //   N=8, x[7:4]   = 0xC (sub)
    //   x[11:8]       = 0xB (add)
    //   x[15:8]       = 0xAB (mul)
    let m = &sim.output[0].message;
    assert!(m.contains("sub=c"), "{}", m);
    assert!(m.contains("add=b"), "{}", m);
    assert!(m.contains("mul=ab"), "{}", m);
}

#[test]
fn test_sv2023_triple_quoted_string_literal() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §5.9: triple-quoted strings allow embedded `"`
    // and span without needing newline-continuation. We exercise both.
    let sim = sim_ok(
        r#"
        module test;
            initial begin
                $display("""hello "world" end""");
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert!(m.contains("hello \"world\" end"), "{}", m);
}

#[test]
fn test_sv2023_ref_static_task_arg() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §13.5.2: `ref static` arg-direction. We accept the
    // syntax and execute it like `ref`; the test asserts the callee
    // mutation is visible in the caller.
    let sim = sim_ok(
        r#"
        module test;
            int x;
            task automatic bump(ref static int v);
                v = v + 7;
            endtask
            initial begin
                x = 5;
                bump(x);
                $display("x=%0d", x);
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert!(m.contains("x=12"), "{}", m);
}

#[test]
fn test_sv2023_global_clock() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §16.16.1.1: $global_clock stub.
    let sim = sim_ok(
        r#"
        module test;
            initial begin
                $display("g=%0d", $global_clock);
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert!(m.contains("g=0"), "{}", m);
}

#[test]
fn test_sv2023_gclk_sampled_value_fns() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §16.16.1.2 / §16.16.1.3: gclk sampled-value
    // control functions. Outside an assertion context they return 1'b0.
    let sim = sim_ok(
        r#"
        module test;
            initial begin
                $display("r=%0d f=%0d s=%0d c=%0d p=%0d n=%0d",
                    $rose_gclk(1'b0), $fell_gclk(1'b0),
                    $steady_gclk(1'b0), $changing_gclk(1'b0),
                    $past_gclk(1'b0), $future_gclk(1'b0));
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert!(m.contains("r=0 f=0 s=0 c=0 p=0 n=0"), "{}", m);
}

#[test]
fn test_sv2023_final_class_method() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §8.20.5: `final` qualifier on a virtual method.
    let sim = sim_ok(
        r#"
        class Base;
            virtual function :final void hello();
                $display("hi");
            endfunction
        endclass
        module test;
            initial begin
                Base b = new();
                b.hello();
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert!(m.contains("hi"), "{}", m);
}

#[test]
fn test_sv2023_final_method_override_rejected() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §8.20.5 enforcement: a derived class must not
    // override a `final` method of any ancestor.
    let res = xezim::simulate(
        r#"
        class Base;
            virtual function :final void hello();
            endfunction
        endclass
        class Sub extends Base;
            virtual function void hello();
            endfunction
        endclass
        module test;
            initial begin
                Sub s = new();
                $finish;
            end
        endmodule
    "#,
        100_000,
    );
    assert!(
        res.is_err(),
        "expected elaboration error, got {:?}",
        res.map(|_| ())
    );
    let msg = res.err().unwrap();
    assert!(
        msg.contains("final") && msg.contains("hello"),
        "unexpected message: {}",
        msg
    );
}

#[test]
fn test_sv2023_endmodule_label_mismatch_rejected() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §27.2.1: end-labels must match the declared name.
    let res = xezim::simulate(
        r#"
        module foo;
            initial $finish;
        endmodule : bar
    "#,
        100_000,
    );
    assert!(res.is_err(), "expected parse error");
    let msg = res.err().unwrap();
    assert!(
        msg.contains("end-label") && msg.contains("bar") && msg.contains("foo"),
        "unexpected message: {}",
        msg
    );
}

#[test]
fn test_sv2023_endmodule_label_match_ok() {
    sv_parser::set_sv2023(true);
    // Positive: matched end-label parses cleanly.
    let sim = sim_ok(
        r#"
        module foo;
            initial begin
                $display("ok");
                $finish;
            end
        endmodule : foo
    "#,
    );
    assert!(sim.output[0].message.contains("ok"));
}

#[test]
fn test_sv2023_endfunction_label_mismatch_rejected() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §27.2.1: endfunction label must match.
    let res = xezim::simulate(
        r#"
        module test;
            function void greet();
                $display("hi");
            endfunction : not_greet
            initial begin
                greet();
                $finish;
            end
        endmodule
    "#,
        100_000,
    );
    assert!(res.is_err(), "expected parse error");
    let msg = res.err().unwrap();
    assert!(
        msg.contains("not_greet") && msg.contains("greet"),
        "unexpected: {}",
        msg
    );
}

#[test]
fn test_sv2023_unique0_case_multi_match_warns() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.5.3: unique0 with >1 matching items is a violation.
    let sim = sim_ok(
        r#"
        module test;
            logic [3:0] x;
            initial begin
                x = 4'b0001;
                unique0 case (x)
                    4'b0001: $display("a");
                    4'b0001: $display("b");
                endcase
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        all.iter()
            .any(|m| m.contains("unique0") && m.contains("violation") && m.contains("multiple")),
        "missing violation: {:?}",
        all
    );
}

#[test]
fn test_sv2023_unique_case_no_match_warns() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.5.3: `unique case` with no matching item and no
    // default is a violation.
    let sim = sim_ok(
        r#"
        module test;
            logic [3:0] x;
            initial begin
                x = 4'b1111;
                unique case (x)
                    4'b0000: $display("a");
                    4'b0001: $display("b");
                endcase
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        all.iter().any(|m| m.contains("no item matches")),
        "missing violation: {:?}",
        all
    );
}

#[test]
fn test_sv2023_priority_case_overlap_is_not_a_violation() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.5.3: a priority-case acts on the first match only;
    // overlapping case_items are allowed and must NOT report a violation.
    let sim = sim_ok(
        r#"
        module test;
            logic [3:0] x;
            initial begin
                x = 4'b0011;
                priority case (x)
                    4'b0001, 4'b0011: $display("first");
                    4'b0011: $display("second");
                endcase
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        !all.iter()
            .any(|m| m.contains("§12.5.3") && m.contains("multiple")),
        "priority-case overlap must not report a violation: {:?}",
        all
    );
    assert!(
        all.iter().any(|m| *m == "first"),
        "first match should run: {:?}",
        all
    );
}

#[test]
fn test_sv2023_priority_case_no_match_warns() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.5.3: a priority-case with no matching item and no
    // default is a violation (like unique).
    let sim = sim_ok(
        r#"
        module test;
            logic [3:0] x;
            initial begin
                x = 4'b1111;
                priority case (x)
                    4'b0000: $display("a");
                    4'b0001: $display("b");
                endcase
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        all.iter().any(|m| { m.contains("priority") && m.contains("no item matches") }),
        "missing priority no-match violation: {:?}",
        all
    );
}

#[test]
fn test_sv2023_unique_if_overlap_warns() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.4.2: unique-if with two true else-if conditions is a
    // violation (overlap is not allowed for unique).
    let sim = sim_ok(
        r#"
        module test;
            logic [3:0] a;
            initial begin
                a = 4'b0011;
                unique if (a == 4'b0011) $display("one");
                else if (a > 4'b0001) $display("two");
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        all.iter().any(|m| { m.contains("unique") && m.contains("multiple") }),
        "missing unique-if overlap violation: {:?}",
        all
    );
    assert!(
        all.iter().any(|m| *m == "one"),
        "first true branch should run: {:?}",
        all
    );
}

#[test]
fn test_sv2023_priority_if_overlap_not_a_violation() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.4.2: a priority-if may overlap; multiple true
    // conditions are allowed and the first wins; no violation.
    let sim = sim_ok(
        r#"
        module test;
            logic [3:0] a;
            initial begin
                a = 4'b0011;
                priority if (a == 4'b0011) $display("one");
                else if (a > 4'b0001) $display("two");
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        !all.iter()
            .any(|m| m.contains("§12.4.2") && m.contains("multiple")),
        "priority-if overlap must not report a violation: {:?}",
        all
    );
    assert!(
        all.iter().any(|m| *m == "one"),
        "first true branch should run: {:?}",
        all
    );
}

#[test]
fn test_sv2023_unique_if_no_match_warns() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.4.2: a unique-if with no true condition and no
    // trailing else is a violation.
    let sim = sim_ok(
        r#"
        module test;
            logic [3:0] a;
            initial begin
                a = 4'b1111;
                unique if (a == 4'b0001) $display("one");
                else if (a == 4'b0010) $display("two");
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        all.iter().any(|m| { m.contains("unique") && m.contains("no condition matches") }),
        "missing unique-if no-match violation: {:?}",
        all
    );
}

#[test]
fn test_sv2023_unique_if_no_match_with_else_ok() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.4.2: a trailing else covers the remaining values, so
    // a unique-if whose final else runs must NOT report a no-match violation.
    let sim = sim_ok(
        r#"
        module test;
            logic [3:0] a;
            initial begin
                a = 4'b1111;
                unique if (a == 4'b0001) $display("one");
                else if (a == 4'b0010) $display("two");
                else $display("other");
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        !all.iter().any(|m| m.contains("§12.4.2") && m.contains("no condition")),
        "trailing else must cover the no-match case: {:?}",
        all
    );
    assert!(all.iter().any(|m| *m == "other"), "{:?}", all);
}

#[test]
fn test_sv2023_unique_if_always_comb_glitch_immunity() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.4.2.1: unique-if violation reports are deferred to
    // the Observed region and flushed when an always_comb re-executes on a
    // dependent-signal transition in the same time step.
    //
    // At t=1, `a` transitions 0->1 while `not_a` is still 1 (updated via NBA
    // in `always @(a)`). The `always_comb` block runs first with a=1, not_a=1
    // (transient overlap), queuing a pending report; then `not_a <= !a` commits
    // in the same time step and reschedules `always_comb`, flushing the pending
    // report before Observed. The re-evaluation passes with a=1, not_a=0.
    // (`pass()` keeps the `unique if` on the interpreted path without altering
    // the bytecode compiler's perf-compat decision.)
    let sim = sim_ok(
        r#"
        module test;
            logic a, b, c, not_a, z;

            function automatic logic pass(logic x);
                if (0) $display("");
                return x;
            endfunction

            always @(a) begin
                not_a <= !a;
            end

            always_comb begin : a1
                unique if (pass(a))
                    z = a | b;
                else if (pass(not_a))
                    z = a | c;
            end

            initial begin
                a = 0; b = 0; c = 1;
                #1;
                a = 1;
                #1;
                $display("t2 z=%0d", z);
                a = 0;
                #1;
                $display("t3 z=%0d", z);
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        !all.iter().any(|m| m.contains("§12.4.2")),
        "zero-delay glitch in always_comb must be flushed before Observed: {:?}",
        all
    );
    assert!(all.iter().any(|m| *m == "t2 z=1"), "{:?}", all);
    assert!(all.iter().any(|m| *m == "t3 z=1"), "{:?}", all);
}

#[test]
fn test_sv2023_unique_case_glitch_immunity() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.5.3.1: unique-case violation reports follow the same
    // Observed-region deferral and flush-point rules as §12.4.2.1.
    let sim = sim_ok(
        r#"
        module test;
            logic a, b, c, not_a, z;

            function automatic logic pass(logic x);
                if (0) $display("");
                return x;
            endfunction

            always @(a) begin
                not_a <= !a;
            end

            always_comb begin : a1
                unique case (1'b1)
                    pass(a):     z = b;
                    pass(not_a): z = c;
                endcase
            end

            initial begin
                a = 0; b = 0; c = 1;
                #1;
                a = 1;
                #1;
                $display("t2 z=%0d", z);
                a = 0;
                #1;
                $display("t3 z=%0d", z);
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        !all.iter().any(|m| m.contains("§12.5.3")),
        "zero-delay glitch in unique case must be flushed before Observed: {:?}",
        all
    );
    assert!(all.iter().any(|m| *m == "t2 z=0"), "{:?}", all);
    assert!(all.iter().any(|m| *m == "t3 z=1"), "{:?}", all);
}

#[test]
fn test_sv2023_unique_if_event_resume_flush() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.4.2.1: a procedure suspended on an event control (@)
    // that resumes in the same time step reaches a flush point and discards
    // its pending violation reports.
    let sim = sim_ok(
        r#"
        module test;
            logic a, b, c, not_a, z;

            always @(a) begin
                not_a <= !a;
            end

            initial forever begin : a1
                @(a or not_a or b or c);
                unique if (a)
                    z = a | b;
                else if (not_a)
                    z = a | c;
            end

            initial begin
                a = 0; b = 0; c = 1;
                #1;
                a = 1;
                #1;
                $display("t2 z=%0d", z);
                a = 0;
                #1;
                $display("t3 z=%0d", z);
                $finish;
            end
        endmodule
    "#,
    );
    let all: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    assert!(
        !all.iter().any(|m| m.contains("§12.4.2")),
        "zero-delay glitch on @event resume must be flushed before Observed: {:?}",
        all
    );
    assert!(all.iter().any(|m| *m == "t2 z=1"), "{:?}", all);
    assert!(all.iter().any(|m| *m == "t3 z=1"), "{:?}", all);
}

#[test]
fn test_sv2023_unique_if_persistent_violation_and_process_isolation() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §12.4.2.1 / §12.4.2.2:
    // 1. A genuine (non-glitch) overlap that persists into the Observed region
    //    matures and is reported once (no spurious duplicates).
    // 2. A flush point on an independent process `b2` in the same time step
    //    does NOT discard process `b1`'s pending violation report.
    let sim = sim_ok(
        r#"
        module test;
            logic a, not_a, p, q, z1, z2;

            function automatic logic pass(logic x);
                if (0) $display("");
                return x;
            endfunction

            always @(a) begin
                not_a <= !a;
            end

            // b1: persistent overlap when p==1 && q==1 (at t=1).
            always_comb begin : b1
                unique if (pass(p))
                    z1 = 1'b1;
                else if (pass(q))
                    z1 = 1'b0;
            end

            // b2: glitches at t=1 (a=1, not_a=1) then flushes on not_a<=0.
            always_comb begin : b2
                unique if (pass(a))
                    z2 = 1'b1;
                else if (pass(not_a))
                    z2 = 1'b0;
            end

            initial begin
                a = 0; p = 1; q = 0;
                #1;
                a = 1; p = 1; q = 1;
                #1;
                $finish;
            end
        endmodule
    "#,
    );
    let violations: Vec<&str> = sim
        .output
        .iter()
        .map(|o| o.message.as_str())
        .filter(|m| m.contains("unique") && m.contains("violation"))
        .collect();
    assert_eq!(
        violations.len(),
        1,
        "expected exactly 1 matured violation from b1 (b2 glitch flushed, b1 preserved): {:?}",
        violations
    );
    assert!(
        violations[0].contains("unique") && violations[0].contains("multiple"),
        "unexpected violation text: {:?}",
        violations
    );
}

#[test]
fn test_sv2023_type_param_extends_constraint() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §6.20.2.1: type parameter with `extends` constraint.
    let sim = sim_ok(
        r#"
        class Base; endclass
        class Sub extends Base; endclass
        module test #(type T extends Base = Sub);
            initial begin
                $display("ok");
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert!(m.contains("ok"), "{}", m);
}

#[test]
fn test_sv2023_inferred_clock_disable() {
    sv_parser::set_sv2023(true);
    // IEEE 1800-2023 §16.16: $inferred_clock / $inferred_disable. Outside
    // a property/sequence context we return 1'b0.
    let sim = sim_ok(
        r#"
        module test;
            initial begin
                $display("c=%0d d=%0d", $inferred_clock, $inferred_disable);
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert!(m.contains("c=0 d=0"), "{}", m);
}

#[test]
fn test_fork_join_none_shared_locals() {
    // Regression test for the fork-local variable sharing fix.
    //
    // Per IEEE 1800-2023 §9.3.2, fork children SHARE automatic variables
    // with the parent scope. Before the fix, xezim gave each child a COPY
    // (inherit_fork_child_context → snapshot_process_context), so writes
    // in the child never reached the parent. This broke UVM 2020's
    // m_safe_select_item idiom:
    //
    //   process select_process;              // task-local
    //   fork begin select_process = process::self(); end join_none
    //   wait(select_process != null);         // deadlocked!
    //
    // The test uses a task-local int (not a module-level signal) so the
    // bug is exercised. Without the fix the wait deadlocks and the
    // watchdog fires at t=1000. With the fix the parent wakes at t=1.
    let sim = sim_ok(
        r#"
        module top;
           bit done;

           task automatic handshake();
              int local_flag;
              begin
                 local_flag = 0;
                 fork
                    begin
                       #1;
                       local_flag = 42;
                       $display("[T1] child wrote local_flag = %0d", local_flag);
                    end
                 join_none
                 wait(local_flag != 0);
                 $display("[T0] parent woke — local_flag = %0d", local_flag);
                 done = 1;
              end
           endtask

           initial begin
              handshake();
              #10;
              $display("PASS: fork-local variable sharing works");
              $finish;
           end

           initial begin
              #1000;
              $display("FAIL: wait(local_flag != 0) never woke — fork-local deadlock");
              $finish;
           end
        endmodule
    "#,
    );
    let out: String = sim
        .output
        .iter()
        .map(|o| o.message.clone() + "\n")
        .collect();
    assert!(out.contains("PASS"), "expected PASS, got:\n{}", out);
    assert!(
        !out.contains("FAIL"),
        "unexpected FAIL (deadlock), got:\n{}",
        out
    );
}

// ---------------------------------------------------------------------
// Class-body `localparam` must resolve as a static constant.
// Regression for UVM 1800.2-2020.3.1's uvm_cmdline_report classes which
// declare `localparam string prefix = "+uvm_set_verbosity="` and reference
// it from a static `init` method. Before the fix the name resolved to an
// empty string, so `get_arg_values("", ...)` matched every CLI argument
// and produced spurious INVLCMDARGS warnings.
// ---------------------------------------------------------------------

#[test]
fn test_class_localparam_string_from_static_method() {
    let sim = sim_ok(
        r#"
        class C;
            localparam string prefix = "hello_world";
            static function string get_prefix();
                return prefix;
            endfunction
        endclass
        module top;
            initial begin
                $display("RESULT=%s", C::get_prefix());
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert!(m.contains("RESULT=hello_world"), "got: {}", m);
}

#[test]
fn test_class_localparam_int_from_static_method() {
    let sim = sim_ok(
        r#"
        class C;
            localparam int WIDTH = 42;
            static function int get_width();
                return WIDTH;
            endfunction
        endclass
        module top;
            initial begin
                $display("WIDTH=%0d", C::get_width());
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert!(m.contains("WIDTH=42"), "got: {}", m);
}

#[test]
fn test_class_localparam_from_instance_method() {
    let sim = sim_ok(
        r#"
        class C;
            localparam int W = 7;
            function int get_w();
                return W;
            endfunction
        endclass
        module top;
            C c;
            initial begin
                c = new();
                $display("IW=%0d", c.get_w());
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert!(m.contains("IW=7"), "got: {}", m);
}

#[test]
fn test_sv2023_cond_predicate_if_chained_matches() {
    // IEEE 1800-2023 §12.6.2: `&&&`-chained `cond_predicate` in `if`,
    // nested tagged-union + struct patterns, Boolean filters, short-circuit,
    // outer-local shadowing, and `a && &b` disambiguation.
    let sim = sim_ok(
        r#"
        module top;
            typedef union tagged {
                int JmpU;
                struct packed {
                    int cc;
                    int addr;
                } JmpC;
            } jmp_t;

            typedef union tagged {
                void Invalid;
                jmp_t Jmp;
                int Rf;
            } inst_t;

            inst_t e1, e2;
            int side_cnt;

            function automatic int bump();
                side_cnt = side_cnt + 1;
                return 1;
            endfunction

            initial begin
                int j = 99;
                // 3-clause chain (LRM §12.6.2 Ex 2 + Boolean filter)
                e1 = tagged Jmp (tagged JmpC '{cc: 3, addr: 42});
                if (e1 matches (tagged Jmp .j) &&&
                    j matches (tagged JmpC '{cc: .c, addr: .a}) &&&
                    (a > 10)) begin
                    $display("NESTED3 c=%0d a=%0d", c, a);
                end else begin
                    $display("NESTED3 FAIL");
                end
                // Outer `j` must be restored after pattern scope ends
                $display("SHADOW_AFTER j=%0d", j);

                // Two-subject chain: both bindings visible in then-arm
                e1 = tagged Rf 11;
                e2 = tagged Rf 22;
                if (e1 matches (tagged Rf .x) &&& e2 matches (tagged Rf .y))
                    $display("PAIR sum=%0d", x + y);

                // Short-circuit: failing clause 1 skips clause 2
                side_cnt = 0;
                e1 = tagged Invalid;
                if (e1 matches (tagged Rf .r) &&& bump())
                    $display("SC FAIL");
                else
                    $display("SC cnt=%0d", side_cnt);

                // Boolean filter false path
                e1 = tagged Rf 5;
                if (e1 matches (tagged Rf .r) &&& (r > 10))
                    $display("FILT FAIL");
                else
                    $display("FILT_ELSE");

                // Whitespace-separated `&& &` stays LogAnd + unary reduction BitAnd
                begin
                    logic [3:0] a = 4'b0001;
                    logic [3:0] b = 4'b1111;
                    $display("AND_RED %0d %0d", (a && &b), (a && &4'b1011));
                end

                $finish;
            end
        endmodule
    "#,
    );
    let lines: Vec<&str> = sim.output.iter().map(|l| l.message.as_str()).collect();
    assert!(lines.contains(&"NESTED3 c=3 a=42"), "{lines:?}");
    assert!(lines.contains(&"SHADOW_AFTER j=99"), "{lines:?}");
    assert!(lines.contains(&"PAIR sum=33"), "{lines:?}");
    assert!(lines.contains(&"SC cnt=0"), "{lines:?}");
    assert!(lines.contains(&"FILT_ELSE"), "{lines:?}");
    assert!(lines.contains(&"AND_RED 1 0"), "{lines:?}");
}

#[test]
fn test_sv2023_cond_predicate_ternary_matches() {
    // IEEE 1800-2023 §12.6.3 & §11.4.11: pattern matching and `&&&` chains
    // in `?:`, including ambiguous-X Boolean clause per-bit merge.
    let sim = sim_ok(
        r#"
        module top;
            typedef union tagged {
                void Invalid;
                int Rf;
            } inst_t;

            inst_t e;
            int r1, r2, r3, r4;
            logic [3:0] mx;

            initial begin
                e = tagged Rf 9;
                r1 = (e matches (tagged Rf .r)) ? r : -1;
                r2 = e matches (tagged Rf .r) &&& (r > 5) ? (r + 10) : -2;
                r3 = e matches (tagged Rf .r) &&& (r > 20) ? (r + 10) : -3;

                e = tagged Invalid;
                r4 = (e matches (tagged Rf .r)) ? r : -5;

                // Ambiguous X boolean filter: merges consequent (with binding) and alternate
                e = tagged Rf 4'b1010;
                mx = (e matches (tagged Rf .v) &&& 1'bx) ? v[3:0] : 4'b1001;

                $display("R=%0d,%0d,%0d,%0d MX=%b", r1, r2, r3, r4, mx);
                $finish;
            end
        endmodule
    "#,
    );
    let m = &sim.output[0].message;
    assert_eq!(m, "R=9,19,-3,-5 MX=10xx", "got: {m}");
}

#[test]
fn test_sv2023_cond_predicate_else_scope_isolated() {
    // IEEE 1800-2023 §12.6.2 / §12.6.3: pattern bindings extend only to
    // subsequent clauses and the true-arm / consequent, never the else-arm.
    let res_if = xezim::simulate(
        r#"
        module top;
            typedef union tagged { void None; int Val; } opt_t;
            opt_t o;
            initial begin
                o = tagged None;
                if (o matches (tagged Val .v))
                    $display("%0d", v);
                else
                    $display("%0d", v);
                $finish;
            end
        endmodule
    "#,
        100_000,
    );
    assert!(res_if.is_err(), "expected undeclared identifier in else-arm");

    let res_tern = xezim::simulate(
        r#"
        module top;
            typedef union tagged { void None; int Val; } opt_t;
            opt_t o;
            int x;
            initial begin
                o = tagged None;
                x = (o matches (tagged Val .v)) ? 1 : v;
                $finish;
            end
        endmodule
    "#,
        100_000,
    );
    assert!(
        res_tern.is_err(),
        "expected undeclared identifier in ternary false-arm"
    );
}

#[test]
fn test_sv2023_jump_break_continue_outside_loop_rejected() {
    // IEEE 1800-2023 §12.8: `break` and `continue` are only legal in a loop.
    for (kw, src) in [
        (
            "break",
            "module top; initial begin break; end endmodule",
        ),
        (
            "continue",
            "module top; initial begin continue; end endmodule",
        ),
        (
            "break",
            "module top; int x; initial begin case (x) 0: break; endcase end endmodule",
        ),
        (
            "break",
            "module top; class outer; class inner; function void f(); break; endfunction endclass endclass endmodule",
        ),
        (
            "continue",
            "module top; initial randsequence (a) a : {continue;}; endsequence endmodule",
        ),
    ] {
        let res = xezim::simulate(src, 100_000);
        assert!(res.is_err(), "expected error for {kw} outside loop: {src}");
        let msg = res.err().unwrap();
        assert!(
            msg.contains(kw) && msg.contains("loop"),
            "unexpected diagnostic for {kw}: {msg}"
        );
    }
}

#[test]
fn test_sv2023_jump_sequence_and_nested_class() {
    // §12.8 and §18.17.6. A real loop permits continue. A production permits break.
    let src = r#"
        module top;
          class outer;
            class inner;
              function void f(); repeat (2) continue; endfunction
            endclass
          endclass
          initial begin
            randsequence (a)
              a : { repeat (2) continue; break; } b;
              b : { $display("unexpected"); };
            endsequence
            $display("done");
          end
        endmodule
    "#;
    let sim = xezim::simulate(src, 10).expect("legal jumps");
    assert!(sim.output.iter().any(|o| o.message == "done"));
    assert!(!sim.output.iter().any(|o| o.message == "unexpected"));
}

#[test]
fn test_sv2023_jump_break_continue_in_fork_rejected() {
    // IEEE 1800-2023 §12.8: `break`/`continue` cannot be used inside a
    // `fork..join` block to control an enclosing loop.
    for kw in ["break", "continue"] {
        let src = format!(
            "module top; initial begin for (int i = 0; i < 3; i++) begin fork {kw}; join end end endmodule"
        );
        let res = xezim::simulate(&src, 100_000);
        assert!(res.is_err(), "expected error for {kw} inside fork");
        let msg = res.err().unwrap();
        assert!(
            msg.contains(kw) && msg.contains("fork"),
            "unexpected diagnostic for {kw} in fork: {msg}"
        );
    }
}

#[test]
fn test_sv2023_jump_return_outside_subroutine_rejected() {
    // IEEE 1800-2023 §12.8 & §9.3.2: `return` is only legal in a subroutine
    // and illegal inside a `fork..join` block.
    for src in [
        "module top; initial begin return; end endmodule",
        "module top; logic clk; always @(posedge clk) begin return; end endmodule",
        "module top; task t(); fork return; join endtask initial begin t(); $finish; end endmodule",
    ] {
        let res = xezim::simulate(src, 100_000);
        assert!(res.is_err(), "expected error for illegal return: {src}");
        let msg = res.err().unwrap();
        assert!(msg.contains("return"), "unexpected diagnostic: {msg}");
    }
}

#[test]
fn test_sv2023_jump_legal_loops_and_subroutines() {
    // IEEE 1800-2023 §12.8: legal `continue`/`break` inside loops (including a
    // loop nested inside `fork..join`) and `return` inside tasks/functions.
    let sim = sim_ok(
        r#"
        module top;
            task automatic t();
                $display("TASK_RET");
                return;
                $display("UNREACHABLE");
            endtask

            function automatic int f(int x);
                if (x > 0) return x * 2;
                return -1;
            endfunction

            initial begin
                int k = 0;
                for (;;) begin
                    k = k + 1;
                    if (k < 3) continue;
                    break;
                end
                fork
                    for (int i = 0; i < 5; i++) begin
                        if (i == 2) break;
                    end
                join
                t();
                $display("OK k=%0d f=%0d", k, f(4));
                $finish;
            end
        endmodule
    "#,
    );
    let lines: Vec<&str> = sim.output.iter().map(|l| l.message.as_str()).collect();
    assert_eq!(lines, vec!["TASK_RET", "OK k=3 f=8"]);
}
