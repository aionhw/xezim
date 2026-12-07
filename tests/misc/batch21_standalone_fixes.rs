//! Regression tests for Batch 21 standalone fixes:
//! - #1850: clocking-block input bit/element/part selects inside tasks & functions (§14.13)
//! - #1851: continuous assignment from a queue-returning function (§10.3.2, §7.10)
//! - #1838: `--compile -o --keep-source-maps` retains source texts, line maps, and adopted libs

use std::process::Command;

fn run_sv(sv: &str) -> String {
    let sim = xezim::simulate(sv, 1000).unwrap();
    sim.output
        .iter()
        .map(|o| o.message.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// #1850: bit, element, and part selects of clocking-block inputs inside tasks,
/// functions, and initial blocks read the sampled snapshot with the backing
/// net's declared packed dimensions (§14.13).
#[test]
fn batch21_1850_clocking_selects_in_tasks_and_functions() {
    let sv = r#"
module top;
    logic clk = 0;
    always #5 clk = ~clk;
    logic [1:0][31:0] pc;
    logic [0:7] asc;
    logic [7:4] nz;
    default clocking cb @(posedge clk);
        input pc;
        input asc;
        input nz;
        input alias_pc = pc;
    endclocking

    initial begin
        pc = {32'h1002, 32'h1000};
        asc = 8'b1011_0010;
        nz = 4'b1010;
    end

    int fails = 0;

    task show();
        if (cb.pc[1] !== 32'h00001002) begin fails++; $display("FAIL task pc[1]=%h", cb.pc[1]); end
        if (cb.pc[0] !== 32'h00001000) begin fails++; $display("FAIL task pc[0]=%h", cb.pc[0]); end
        if (cb.pc[1][12] !== 1'b1) begin fails++; $display("FAIL task pc[1][12]=%b", cb.pc[1][12]); end
        if (cb.pc[1][7:0] !== 8'h02) begin fails++; $display("FAIL task pc[1][7:0]=%h", cb.pc[1][7:0]); end
        if (cb.pc[1:0] !== 64'h00001002_00001000) begin fails++; $display("FAIL task pc[1:0]=%h", cb.pc[1:0]); end
        if (cb.alias_pc[1] !== 32'h00001002) begin fails++; $display("FAIL task alias_pc[1]=%h", cb.alias_pc[1]); end
        if (cb.asc[0] !== 1'b1 || cb.asc[1] !== 1'b0 || cb.asc[0:3] !== 4'b1011) begin
            fails++; $display("FAIL task asc");
        end
        if (cb.nz[7] !== 1'b1 || cb.nz[6] !== 1'b0 || cb.nz[7:5] !== 3'b101) begin
            fails++; $display("FAIL task nz");
        end
    endtask

    function automatic logic [31:0] fn_pc1();
        return cb.pc[1];
    endfunction

    initial begin
        repeat (2) @(cb);
        // Mutating the live net after @(cb) must not alter sampled reads.
        pc = {32'hDEAD_BEEF, 32'hCAFE_BABE};
        show();
        if (fn_pc1() !== 32'h00001002) begin fails++; $display("FAIL fn pc[1]=%h", fn_pc1()); end
        if (cb.pc[1][12] !== 1'b1) begin fails++; $display("FAIL sampled bit=%b", cb.pc[1][12]); end
        if (fails == 0) $display("PASS_1850");
        $finish;
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1850"), "output:\n{out}");
}

/// #1851: continuous assignment from a queue-returning function keeps returned
/// elements at time 0 and on subsequent input updates (§10.3.2, §7.10).
#[test]
fn batch21_1851_cont_assign_queue_fn() {
    let sv = r#"
module top;
    typedef int q_t[$];
    int x = 10;
    q_t q;
    function automatic q_t f(int base);
        q_t r;
        r.push_back(base + 1);
        r.push_back(base + 2);
        return r;
    endfunction
    assign q = f(x);
    int q0;
    assign q0 = q[0];
    int fails = 0;
    initial begin
        #1;
        if (q.size() !== 2 || q0 !== 11 || q[1] !== 12) begin
            fails++; $display("FAIL t1: sz=%0d q0=%0d q1=%0d", q.size(), q0, q[1]);
        end
        x = 50;
        #1;
        if (q.size() !== 2 || q0 !== 51 || q[1] !== 52) begin
            fails++; $display("FAIL t2: sz=%0d q0=%0d q1=%0d", q.size(), q0, q[1]);
        end
        if (fails == 0) $display("PASS_1851");
    end
endmodule
"#;
    let out = run_sv(sv);
    assert!(out.contains("PASS_1851"), "output:\n{out}");
}

/// #1838: `--compile -o` drops source texts, line maps, and adopted libs by
/// default (#721), and retains all three when `--keep-source-maps` is passed.
#[test]
fn batch21_1838_compile_keep_source_maps() {
    let dir = std::env::temp_dir().join(format!("xezim_1838_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let libdir = dir.join("lib");
    std::fs::create_dir_all(&libdir).unwrap();

    std::fs::write(
        libdir.join("helper.sv"),
        "module helper(output logic [7:0] y); assign y = 8'h42; endmodule\n",
    )
    .unwrap();
    let top_sv = dir.join("top.sv");
    std::fs::write(
        &top_sv,
        "`define TAG \"PASS_1838\"\nmodule top;\n  logic [7:0] y;\n  helper u_h(.y(y));\n  initial begin #1; if (y === 8'h42) $display(`TAG); $finish; end\nendmodule\n",
    )
    .unwrap();

    let def_art = dir.join("default.xez");
    let map_art = dir.join("maps.xez");
    let bin = env!("CARGO_BIN_EXE_xezim");

    let out1 = Command::new(bin)
        .args(["--compile", "-s", "top", "-y"])
        .arg(&libdir)
        .args(["+libext+.sv", "-o"])
        .arg(&def_art)
        .arg(&top_sv)
        .output()
        .expect("run --compile default");
    assert!(
        out1.status.success(),
        "default compile failed:\n{}{}",
        String::from_utf8_lossy(&out1.stdout),
        String::from_utf8_lossy(&out1.stderr)
    );
    let elab_def = xezim::read_compiled(def_art.to_str().unwrap())
        .expect("read default artifact")
        .expect("default artifact present");
    assert!(elab_def.source_texts.is_empty(), "default drops source_texts");
    assert!(elab_def.source_line_maps.is_empty(), "default drops source_line_maps");
    assert!(elab_def.adopted_libs.is_empty(), "default drops adopted_libs");

    let out2 = Command::new(bin)
        .args(["--compile", "--keep-source-maps", "-s", "top", "-y"])
        .arg(&libdir)
        .args(["+libext+.sv", "-o"])
        .arg(&map_art)
        .arg(&top_sv)
        .output()
        .expect("run --compile --keep-source-maps");
    assert!(
        out2.status.success(),
        "--keep-source-maps compile failed:\n{}{}",
        String::from_utf8_lossy(&out2.stdout),
        String::from_utf8_lossy(&out2.stderr)
    );
    let elab_maps = xezim::read_compiled(map_art.to_str().unwrap())
        .expect("read maps artifact")
        .expect("maps artifact present");
    assert!(!elab_maps.source_texts.is_empty(), "keeps source_texts");
    assert!(!elab_maps.source_line_maps.is_empty(), "keeps source_line_maps");
    assert!(!elab_maps.adopted_libs.is_empty(), "keeps adopted_libs");

    let out3 = Command::new(bin)
        .args(["--simulate"])
        .arg(&map_art)
        .output()
        .expect("simulate maps artifact");
    let sim_text = format!(
        "{}{}",
        String::from_utf8_lossy(&out3.stdout),
        String::from_utf8_lossy(&out3.stderr)
    );
    assert!(out3.status.success() && sim_text.contains("PASS_1838"), "{sim_text}");
    let _ = std::fs::remove_dir_all(&dir);
}
