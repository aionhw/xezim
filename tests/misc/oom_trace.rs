//! Memory tracing identifies source work and preserves the command's result.

use std::process::{Command, Output};

#[test]
fn memory_trace_reports_files_instances_and_growth_without_changing_output() {
    let dir = std::env::temp_dir().join(format!("xezim_oom_cli_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("top\"é.sv");
    std::fs::write(
        dir.join("leaf.svh"),
        "\nmodule leaf; logic [7:0] data; initial data=7; endmodule\n",
    )
    .unwrap();
    std::fs::write(&source, "`include \"leaf.svh\"\nmodule top; leaf u(); logic [7:0] mem[4]; logic [7:0] matrix[2][3]; logic cube[2][2][2]; initial begin #1; $display(\"PASS memory trace\"); $finish; end endmodule\n").unwrap();
    let run = |trace: Option<&std::ffi::OsStr>, compile: bool| -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xezim"));
        command
            .args([
                if compile { "--compile" } else { "--simulate" },
                "--no-cache",
                "--error-exit",
                "-s",
                "top",
            ])
            .arg(&source)
            .env_remove("XEZIM_OOM_TRACE");
        if let Some(trace) = trace {
            command.env("XEZIM_OOM_TRACE", trace);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    let baseline = run(None, false);
    let path = dir.join("memory.jsonl");
    let traced = run(Some(path.as_os_str()), false);
    assert_eq!(baseline.stdout, traced.stdout);
    assert_eq!(baseline.stderr, traced.stderr);
    let records: Vec<serde_json::Value> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(records.iter().any(|r| {
        r["source"]
            .as_str()
            .is_some_and(|s| s.contains("leaf.svh:2"))
            && r["definition"] == "leaf"
    }));
    assert!(records.iter().any(|r| {
        r["source"]
            .as_str()
            .is_some_and(|s| s.contains("top\"é.sv:2"))
            && r["instance"] == "u"
    }));
    let model = records
        .iter()
        .find(|r| r["phase"] == "elaboration complete")
        .unwrap();
    assert!(
        model["counts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|pair| pair[0] == "signals" && pair[1].as_u64().unwrap() > 0)
    );
    assert!(
        records
            .iter()
            .any(|r| r["phase"] == "retain instance context")
    );
    for (name, cells) in [("mem", 4), ("matrix", 6), ("cube", 8)] {
        assert!(records.iter().any(|r| r["phase"] == "allocate array"
            && r["instance"] == name
            && r["counts"][0][1] == cells));
    }
    let disabled = run(Some(std::ffi::OsStr::new("0")), false);
    assert_eq!(baseline.stdout, disabled.stdout);
    assert_eq!(baseline.stderr, disabled.stderr);
    let compiled = run(Some(std::ffi::OsStr::new("1")), true);
    assert!(
        String::from_utf8_lossy(&compiled.stderr)
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .any(|r| r["phase"] == "elaboration complete")
    );
    let bad = run(Some(dir.join("missing/trace.jsonl").as_os_str()), false);
    assert_eq!(baseline.stdout, bad.stdout);
    assert!(String::from_utf8_lossy(&bad.stderr).contains("[oom-trace] cannot open trace"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// One redacted `--compile` trace of `files`, as records plus the raw text.
fn redacted_trace(tag: &str, files: &[(&str, &str)], expect_ok: bool) -> (Vec<serde_json::Value>, String) {
    let dir = std::env::temp_dir().join(format!("xezim_oom_sum_{}_{}", tag, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let trace = dir.join("trace.jsonl");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--compile", "--no-cache", "-s", "top", "-o"])
        .arg(dir.join("top.xbc"))
        .arg(dir.join(files[0].0))
        .env("XEZIM_OOM_TRACE", &trace)
        .env("XEZIM_OOM_TRACE_REDACT", "1")
        .output()
        .unwrap();
    assert_eq!(
        output.status.success(),
        expect_ok,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = std::fs::read_to_string(&trace).unwrap();
    let records = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    (records, text)
}

fn count(record: &serde_json::Value, name: &str) -> Option<u64> {
    record["counts"]
        .as_array()?
        .iter()
        .find(|c| c[0] == name)
        .and_then(|c| c[1].as_u64())
}

/// IEEE 1800 §23.10.1, §23.11. An uninstantiated definition cannot
/// insert a parameter override or require a second elaboration walk.
#[test]
fn unused_definition_does_not_block_single_pass_bind() {
    let (records, _) = redacted_trace(
        "unused_defparam",
        &[(
            "top.sv",
            r#"
module leaf #(parameter int N = 1); endmodule
module monitor; endmodule
module unrelated;
  leaf u();
  defparam u.N = 2;
endmodule
module top;
  leaf u();
  if (0) begin : disabled
    leaf unused();
    defparam unused.N = 3;
  end
  if (1) begin : active
    leaf other();
  end else begin : unreachable
    defparam u.N = 4;
  end
endmodule
bind leaf monitor m();
"#,
        )],
        true,
    );
    assert!(records.iter().any(|r| r["phase"] == "bind.single_pass"));
    assert!(!records.iter().any(|r| r["phase"] == "bind.rebuild"));
}
#[test]
fn memory_trace_summarizes_phases_definitions_binds_and_includes() {
    let (records, text) = redacted_trace(
        "ok",
        &[
            (
                "top.sv",
                "`include \"zq_leaf.svh\"\nmodule zq_chk(input logic c); endmodule\nmodule top; logic c; zq_leaf u0(.c(c)); zq_leaf u1(.c(c)); initial $finish; endmodule\nbind top.u0 zq_chk u_chk(.c(c));\n",
            ),
            (
                "zq_leaf.svh",
                "module zq_leaf(input logic c); logic [7:0] d; always_comb d = {8{c}}; endmodule\n",
            ),
        ],
        true,
    );
    let phase = |name: &str| records.iter().find(|r| r["event"] == "checkpoint" && r["phase"] == name);
    let environment = phase("environment").expect("environment record");
    if cfg!(target_os = "linux") {
        assert!(count(environment, "mem_total_kib").unwrap() > 0);
    }
    assert!(count(environment, "cgroup_limit_kib").is_some());
    let discovery = phase("bind.discovery_pass").expect("discovery record");
    assert_eq!(count(discovery, "unit_binds"), Some(1));
    assert_eq!(count(discovery, "binds_to_instance_path"), Some(1));
    assert_eq!(count(discovery, "defparams"), Some(0));
    let rebuild = phase("bind.rebuild").expect("rebuild record");
    assert_eq!(count(rebuild, "resolved_bind_targets"), Some(1));
    assert!(phase("bind.single_pass").is_none());
    let includes = phase("include file access").expect("include record");
    assert_eq!(count(includes, "include_directives"), Some(1));
    assert!(count(includes, "include_path_probes").unwrap() >= 1);
    assert!(count(includes, "include_file_reads").unwrap() >= 1);
    // Two leaves and the bound checker, in each of the two elaborations.
    let instances = records
        .iter()
        .find(|r| r["event"] == "phase_summary" && r["phase"] == "inline instance")
        .expect("instance phase summary");
    assert_eq!(count(instances, "scopes"), Some(6));
    let definitions: Vec<_> = records
        .iter()
        .filter(|r| r["event"] == "definition_summary")
        .collect();
    assert!(!definitions.is_empty());
    for (rank, record) in definitions.iter().enumerate() {
        assert_eq!(count(record, "rank"), Some(rank as u64 + 1));
        assert!(record["definition"].as_str().unwrap().starts_with("def#"));
    }
    assert!(definitions.windows(2).all(|pair| {
        count(pair[0], "self_heap_grow_kib") >= count(pair[1], "self_heap_grow_kib")
    }));
    assert_eq!(records.last().unwrap()["event"], "finish");
    assert!(!text.contains("zq_"), "{text}");
    // Memory is counted by the allocator wrapper, not read from the system.
    let finish = records.last().unwrap();
    assert!(finish["heap_kib"].is_i64());
    assert!(finish["alloc_kib"].as_u64().unwrap() > 0);
    assert!(finish["allocs"].as_u64().unwrap() > 100);
    assert!(finish["heap_peak_kib"].as_i64().unwrap() >= finish["heap_kib"].as_i64().unwrap());
    assert!(count(instances, "self_allocs").unwrap() > 0);
    // Without the switch no call site is sampled.
    assert!(!records.iter().any(|r| r["event"] == "heap_profile"));
}

/// §23.11 and #721. Copies of one local directive should visit each type
/// target once per pass. A lexical instance still wins in its own scope.
#[test]
fn memory_trace_visits_repeated_type_bind_hosts_once() {
    let (records, _) = redacted_trace(
        "type_bind",
        &[(
            "top.sv",
            r#"
module monitor;
endmodule
module leaf;
endmodule
module local_host;
endmodule
module binder;
    bind leaf monitor attached();
endmodule
module lexical_scope;
    local_host leaf();
    binder b();
endmodule
module top;
    lexical_scope local_scope();
    for (genvar i = 0; i < 32; i++) begin : bank
        leaf u();
        binder b();
    end
endmodule
"#,
        )],
        true,
    );
    for recheck in [0, 1] {
        let max_candidates = records
            .iter()
            .filter(|r| r["phase"] == "bind.target_resolution" && count(r, "recheck") == Some(recheck))
            .filter_map(|r| count(r, "type_candidates"))
            .max();
        assert_eq!(max_candidates, Some(32));
    }
    let complete = records
        .iter()
        .find(|record| record["phase"] == "elaboration complete")
        .unwrap();
    assert_eq!(count(complete, "resolved_binds"), Some(33));
}

#[test]
fn memory_trace_samples_which_functions_hold_the_heap() {
    let mut leaves = String::new();
    for i in 0..400 {
        leaves.push_str(&format!("zq_leaf u{i}(.c(c));\n"));
    }
    let top = format!(
        "module zq_leaf(input logic c); logic [63:0] d[16]; always_comb foreach (d[i]) d[i] = {{64{{c}}}} ^ i; endmodule\nmodule top; logic c; {leaves} initial $finish; endmodule\n"
    );
    let dir = std::env::temp_dir().join(format!("xezim_oom_sites_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("top.sv"), top).unwrap();
    let trace = dir.join("trace.jsonl");
    let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--compile", "--no-cache", "-s", "top"])
        .arg(dir.join("top.sv"))
        .env("XEZIM_OOM_TRACE", &trace)
        .env("XEZIM_OOM_TRACE_REDACT", "1")
        .env("XEZIM_OOM_TRACE_SITES", "4")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let text = std::fs::read_to_string(&trace).unwrap();
    let records: Vec<serde_json::Value> =
        text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let _ = std::fs::remove_dir_all(&dir);
    let at = records
        .iter()
        .position(|r| r["event"] == "heap_profile" && r["phase"] == "heap at inline.top.ready")
        .expect("profile at the end of expansion");
    let profile = &records[at];
    let sampled = count(profile, "sampled_kib").unwrap();
    let heap = profile["heap_kib"].as_i64().unwrap() as u64;
    assert!(count(profile, "samples").unwrap() > 20);
    // The samples estimate the counted heap.
    assert!(sampled * 3 > heap && sampled < heap * 3, "sampled {sampled} KiB of {heap} KiB");
    let functions: Vec<&serde_json::Value> = records[at + 1..]
        .iter()
        .take_while(|r| r["event"] == "heap_function")
        .collect();
    assert!(!functions.is_empty());
    assert_eq!(count(functions[0], "rank"), Some(1));
    assert!(functions.windows(2).all(|pair| {
        count(pair[0], "inclusive_kib") >= count(pair[1], "inclusive_kib")
    }));
    let named = |needle: &str| {
        functions
            .iter()
            .any(|r| r["frames"][0].as_str().is_some_and(|f| f.contains(needle)))
    };
    // Expansion is what holds the heap here, and no library frame is listed.
    assert!(named("inline_instantiation"), "{:?}", functions.iter().map(|r| &r["frames"][0]).collect::<Vec<_>>());
    assert!(!named("alloc_trace") && !named("hashbrown") && !named("__rust_alloc"));
    assert!(records.iter().any(|r| r["event"] == "heap_stack" && r["frames"].as_array().is_some_and(|f| f.len() > 1)));
    assert!(!text.contains("zq_"), "{text}");
}

#[test]
fn memory_trace_records_the_class_of_a_failure_without_names() {
    let (records, text) = redacted_trace(
        "err",
        &[(
            "top.sv",
            "module zq_leaf; initial zq_missing = 1; endmodule\nmodule top; zq_leaf u(); endmodule\n",
        )],
        false,
    );
    let error = records
        .iter()
        .find(|r| r["event"] == "error")
        .expect("error record");
    let phase = error["phase"].as_str().unwrap();
    assert!(phase.ends_with(": Undeclared identifier"), "{phase}");
    assert!(!phase.starts_with(": "), "{phase}");
    assert!(!text.contains("zq_"), "{text}");
    // What the name is known as, without the name: here a process of a
    // module names something no table knows.
    let detail = records
        .iter()
        .find(|r| r["event"] == "note" && r["phase"] == "undeclared identifier detail")
        .expect("detail record");
    assert_eq!(count(detail, "site"), Some(1));
    assert_eq!(count(detail, "owner_kind"), Some(1));
    assert_eq!(count(detail, "in_class"), Some(0));
    assert_eq!(count(detail, "signals_with_leaf_name"), Some(0));
    assert_eq!(count(detail, "in_design_names"), Some(0));
    // A failed run still gets its summaries.
    assert!(records.iter().any(|r| r["event"] == "phase_summary"));
    let at = |event: &str| records.iter().position(|r| r["event"] == event).unwrap();
    assert!(at("error") < at("phase_summary"));
}

/// §26.2 and #721. A same-named class property elsewhere must not show
/// up as a package declaration or array in the failing method's owner.
#[test]
fn memory_trace_reports_exact_package_declaration_on_failure() {
    let (records, text) = redacted_trace(
        "missing_package_mailbox",
        &[(
            "top.sv",
            r#"
package zq_other;
    class zq_storage;
        mailbox #(int) zq_inbox[2][5];
    endclass
endpackage
package zq_owner;
    class zq_consumer;
        function void init();
            zq_inbox[1][0] = new(0);
        endfunction
    endclass
endpackage
module zq_unused; int zq_inbox; endmodule
module zq_leaf; endmodule
module zq_monitor; endmodule
module top;
    zq_leaf u();
    bind zq_leaf zq_monitor m();
    initial begin
        zq_owner::zq_consumer c = new;
        c.init();
    end
endmodule
"#,
        )],
        false,
    );
    // Package storage is independent of the instance hierarchy (#721).
    assert!(!records.iter().any(|r| matches!(r["phase"].as_str(),
        Some("bind.target_resolution" | "bind_rebuild.memory_released" | "inline.root_rewrites.ready"))));
    let detail = records
        .iter()
        .find(|r| r["phase"] == "undeclared identifier detail")
        .unwrap();
    assert_eq!(count(detail, "owner_kind"), Some(4));
    assert_eq!(count(detail, "in_design_names_with_class_members"), Some(1));
    assert_eq!(count(detail, "package_declarators"), Some(0));
    assert_eq!(count(detail, "package_array_rank"), Some(0));
    assert_eq!(count(detail, "package_model_array_rank"), Some(0));
    assert_eq!(count(detail, "package_model_signal"), Some(0));
    assert!(!text.contains("zq_"));
}

/// `XEZIM_OOM_TRACE_REDACT=2` rounds every count to two significant digits
/// and leaves the memory fields exact.
#[test]
fn memory_trace_rounds_counts_when_asked() {
    let mut leaves = String::new();
    for i in 0..137 {
        leaves.push_str(&format!("zq_leaf u{i}(.c(c));\n"));
    }
    let top = format!(
        "module zq_leaf(input logic c); logic [7:0] d; assign d = {{8{{c}}}}; endmodule\nmodule top; logic c; {leaves} initial $finish; endmodule\n"
    );
    let dir = std::env::temp_dir().join(format!("xezim_oom_round_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("top.sv"), top).unwrap();
    let run = |level: &str| {
        let trace = dir.join(format!("trace{level}.jsonl"));
        let output = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args(["--compile", "--no-cache", "-s", "top"])
            .arg(dir.join("top.sv"))
            .env("XEZIM_OOM_TRACE", &trace)
            .env("XEZIM_OOM_TRACE_REDACT", level)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let text = std::fs::read_to_string(&trace).unwrap();
        let records: Vec<serde_json::Value> =
            text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        (records, text)
    };
    let instances_at_end = |records: &[serde_json::Value]| {
        records
            .iter()
            .filter(|r| r["phase"] == "elaboration complete")
            .find_map(|r| count(r, "instances"))
            .expect("model checkpoint")
    };
    let (exact, _) = run("1");
    let (rounded, text) = run("2");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(instances_at_end(&exact), 137);
    assert_eq!(instances_at_end(&rounded), 140);
    let two_digits = |v: u64| {
        let mut v = v;
        while v >= 100 {
            if v % 10 != 0 {
                return false;
            }
            v /= 10;
        }
        true
    };
    for record in &rounded {
        assert_eq!(record["rounded"], true, "{record}");
        for c in record["counts"].as_array().unwrap() {
            let value = c[1].as_u64().unwrap();
            assert!(two_digits(value), "{} = {value} in {record}", c[0]);
        }
    }
    // Memory fields are measurements and stay exact.
    assert!(rounded.iter().any(|r| r["heap_kib"].as_i64().is_some_and(|v| !two_digits(v as u64))));
    assert!(!exact.iter().any(|r| r.get("rounded").is_some()));
    assert!(!text.contains("zq_"), "{text}");
}
