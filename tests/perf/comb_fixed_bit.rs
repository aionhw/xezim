//! IEEE 1800-2023 §10.3 and §11.5.1: legal fixed-bit continuous
//! feed-forward chains settle independently of entry creation order.
use std::process::Command;

fn run(case: &str, n: usize, parameters: &[&str], limit: Option<usize>) {
    let path = format!(
        "{}/scripts/comb-dependency-cases/{case}.sv",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "--no-cache", "-s", "t", &format!("-gN={n}")]);
    cmd.args(parameters);
    if let Some(limit) = limit {
        cmd.args(["--settle-limit", &limit.to_string()]);
    }
    cmd.arg(path);
    let out = cmd.env("XEZIM_COMPILE_PHASES", "1").output().unwrap();
    // §10.3/§11.5.1: choosing construction diagnostics must not change
    // default-budget propagation, four-state changes or creation-order results.
    let plain = cmd.env_remove("XEZIM_COMPILE_PHASES").output().unwrap();
    assert!(plain.status.success(), "{:?}", plain);
    assert_eq!(
        plain.stdout, out.stdout,
        "diagnostic mode changed public output"
    );
    let plain_stderr = String::from_utf8_lossy(&plain.stderr);
    assert!(!plain_stderr.contains("static-counter"), "{plain_stderr}");
    assert!(!plain_stderr.contains("settle limit"), "{plain_stderr}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}\n{stderr}");
    let reports: Vec<_> = stdout
        .lines()
        .filter(|l| l.starts_with("REPORT "))
        .collect();
    assert_eq!(
        reports.len(),
        match case {
            "fixed_bit_changes" => 6,
            "fixed_bit_dynamic_control" => 5,
            _ => 1,
        },
        "{stdout}\n{stderr}"
    );
    assert!(
        reports.iter().all(|l| l.trim_end().ends_with("PASS")),
        "{stdout}\n{stderr}"
    );
    assert!(
        !stderr.contains("settle limit"),
        "required stable chain exhausted its budget:\n{stderr}"
    );
    assert!(
        !stderr.contains("static dependencies: preserve legacy"),
        "required chain used fallback:\n{stderr}"
    );
}

#[test]
fn fixed_bit_chain_default_budget() {
    for n in [1000, 1010, 1024, 1200, 4000] {
        run("parity", n, &[], None);
        run("parity", n, &[], Some(2));
    }
}

#[test]
fn fixed_bit_changes_and_creation_order_in_two_passes() {
    for n in [1010, 1024, 1200, 4000] {
        for parameters in [&[][..], &["-gREVERSE=1"][..]] {
            run("fixed_bit_changes", n, parameters, Some(2));
        }
    }
}

#[test]
fn fixed_bit_actual_ascending_declaration_and_reverse_dataflow() {
    for n in [1024, 4000] {
        for parameters in [
            &["-gASCENDING=1"][..],
            &["-gBACKWARD=1"][..],
            &["-gASCENDING=1", "-gBACKWARD=1", "-gREVERSE=1"][..],
        ] {
            run("fixed_bit_changes", n, parameters, Some(2));
        }
    }
}

#[test]
fn genuinely_dynamic_conditional_index_tracks_input_changes() {
    run("fixed_bit_dynamic_control", 8, &[], None);
}

/// The frozen sparse-construction contract, observed through the public CLI.
/// §10.3/§11.5.1 give the independent inversion-chain output/edge oracle.
#[test]
fn fixed_bit_public_construction_counters() {
    use std::collections::BTreeMap;
    let mut previous: Option<(u64, u64)> = None;
    for n in [256, 512, 1024, 2048, 4000] {
        let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
            .args([
                "--simulate",
                "--no-cache",
                "-s",
                "t",
                "+seed=1",
                &format!("-gN={n}"),
                "--settle-limit",
                "2",
            ])
            .arg(format!(
                "{}/scripts/comb-dependency-cases/parity.sv",
                env!("CARGO_MANIFEST_DIR")
            ))
            .env("XEZIM_COMPILE_PHASES", "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success() && stdout.contains(&format!("REPORT N={n} got=1 expect=1 PASS")),
            "{stdout}\n{stderr}"
        );
        assert!(
            !stderr.contains("preserve legacy") && !stderr.contains("settle limit"),
            "{stderr}"
        );
        let counters: BTreeMap<_, _> = stderr
            .lines()
            .filter_map(|line| line.strip_prefix("[COMPILE-PHASE]   static-counter "))
            .map(|line| {
                let (k, v) = line.split_once('=').unwrap();
                (k, v.parse::<u64>().unwrap())
            })
            .collect();
        let get = |name: &str| {
            *counters
                .get(name)
                .unwrap_or_else(|| panic!("missing {name}:\n{stderr}"))
        };
        assert_eq!(get("executable_entries"), n + 1);
        assert_eq!(get("graph_nodes"), n + 1);
        assert_eq!(get("graph_edges"), n);
        assert_eq!(get("logical_nonself_relations"), n);
        assert_eq!(get("permutation_valid"), 1);
        assert_eq!(get("emitted_entries"), n + 1);
        assert_eq!(get("counter_saturated"), 0);
        assert!(get("read_occurrences") >= n);
        assert!(get("write_occurrences") >= n + 1);
        assert_eq!(
            get("read_occurrences"),
            get("read_whole") + get("read_fixed") + get("read_sid_range") + get("read_unknown")
        );
        assert_eq!(
            get("write_occurrences"),
            get("write_whole") + get("write_fixed") + get("write_sid_range") + get("write_unknown")
        );
        assert!(get("normalized_access_records") >= 2 * n + 1);
        assert!(get("index_record_writes") >= 2 * (n + 1));
        assert!(get("writer_map_insertion_probes") >= n + 1);
        assert_eq!(
            get("index_build_work"),
            get("index_partition_visits") + get("index_comparisons") + get("index_record_writes")
        );
        assert!(get("query_matches") >= n);
        assert!(get("distinct_query_requests") >= n);
        assert_eq!(get("distinct_predecessors"), n);
        assert_eq!(get("self_exclusion_tests"), n);
        let _dedup_comparisons = get("dedup_work");
        assert!(get("allocation_bytes_peak_estimate") > get("csr_bytes_peak"));
        let categories = [
            "access",
            "index",
            "request",
            "predecessor",
            "edge_pair",
            "csr",
            "writer_map",
            "analysis_scratch",
        ];
        assert_eq!(
            get("stored_records_peak"),
            categories
                .iter()
                .map(|name| get(&format!("{name}_records_at_records_peak")))
                .sum::<u64>()
        );
        assert_eq!(
            get("allocation_bytes_peak_estimate"),
            categories
                .iter()
                .map(|name| get(&format!("{name}_bytes_at_allocation_peak")))
                .sum::<u64>()
        );
        // A CSR-only measurement cannot account for the simultaneously retained
        // edge-pair scratch; neither can the sum of unrelated category maxima.
        assert!(get("stored_records_peak") > get("graph_edges"));
        for category in [
            "access",
            "index",
            "request",
            "predecessor",
            "edge_pair",
            "csr",
            "writer_map",
            "analysis_scratch",
        ] {
            assert!(
                get(&format!("{category}_bytes_peak")) > 0,
                "missing live storage category {category}"
            );
        }
        let work = get("index_build_work") + get("intersection_probes");
        let records = get("stored_records_peak");
        if n == 1024 || n == 2048 {
            let (old_work, old_records) = previous.unwrap();
            assert!(work < 3 * old_work, "sparse work doubled by >=3x at {n}");
            assert!(
                records < 3 * old_records,
                "sparse live records doubled by >=3x at {n}"
            );
        }
        previous = Some((work, records));
    }
}

/// A whole-cell single-writer chain needs no instruction scan or interval tree.
/// The §10.3 / §11.5.1 oracle is the same as the packed chain.
#[test]
fn fixed_bit_single_writer_diagnostics_do_not_analyze_bytecode() {
    let out = Command::new(env!("CARGO_BIN_EXE_xezim"))
        .args(["--simulate", "--no-cache", "-s", "t", "+seed=1", "-gN=256"])
        .arg(format!(
            "{}/scripts/comb-dependency-cases/parity_arr.sv",
            env!("CARGO_MANIFEST_DIR")
        ))
        .env("XEZIM_COMPILE_PHASES", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && stdout.contains("REPORT N=256 got=1 expect=1 PASS"),
        "{stdout}\n{stderr}"
    );
    assert!(
        stderr.contains("static-admission route=single-writer"),
        "{stderr}"
    );
    for (key, value) in [
        ("analysis_instructions", 0),
        ("index_build_work", 0),
        ("intersection_probes", 0),
        ("graph_nodes", 257),
        ("graph_edges", 256),
        ("single_writer_sid_references", 256),
        ("logical_nonself_relations", 256),
        ("permutation_valid", 1),
        ("counter_saturated", 0),
    ] {
        assert!(
            stderr
                .lines()
                .any(|l| l == format!("[COMPILE-PHASE]   static-counter {key}={value}")),
            "missing {key}={value}:\n{stderr}"
        );
    }
}

/// Run one `scripts/comb-dependency-cases` fixture through the public CLI.
fn fixture(case: &str, parameters: &[&str], env: &[(&str, &str)]) -> std::process::Output {
    let path = format!(
        "{}/scripts/comb-dependency-cases/{case}.sv",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xezim"));
    cmd.args(["--simulate", "--no-cache", "-s", "t"]);
    cmd.args(parameters);
    cmd.arg(path);
    for (key, value) in env {
        cmd.env(key, value);
    }
    cmd.output().unwrap()
}

fn reports_of(out: &std::process::Output) -> Vec<String> {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}\n{stderr}");
    let reports: Vec<String> = stdout
        .lines()
        .filter(|l| l.starts_with("REPORT "))
        .map(|l| l.to_string())
        .collect();
    assert!(
        reports.iter().all(|l| l.trim_end().ends_with("PASS")),
        "{stdout}\n{stderr}"
    );
    assert!(
        !stderr.contains("settle limit"),
        "required case exhausted its budget:\n{stderr}"
    );
    reports
}

fn graph_line(out: &std::process::Output) -> (usize, usize) {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let line = stderr
        .lines()
        .find(|l| l.contains("topo-order graph:"))
        .unwrap_or_else(|| panic!("missing graph diagnostic:\n{stderr}"));
    let joins: usize = line
        .split("join nodes, ")
        .next()
        .unwrap()
        .rsplit(", ")
        .next()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let edges: usize = line
        .split("join nodes, ")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    (joins, edges)
}

/// §10.3 / §11.5.1: two partially written SIDs challenge the single-writer
/// shortcut. The shortcut stays a compatibility fast path, so the regression
/// is the public result, not an internal claim that every partial write
/// relation is exact.
#[test]
fn two_partially_written_sids_keep_the_single_writer_shortcut_correct() {
    let out = fixture("partial_single_writer", &["--settle-limit", "2"], &[]);
    let reports = reports_of(&out);
    assert_eq!(reports.len(), 2, "{reports:?}");
}

/// §10.3, §11.5.1 and §9.4.1: a module-scope unpacked chain driven by repeated
/// input changes must settle on every step.
#[test]
fn module_scope_unpacked_repeated_input_control() {
    for n in [1024, 4000] {
        let out = fixture(
            "throughput_module_unpacked",
            &[&format!("-gN={n}"), "--settle-limit", "2"],
            &[],
        );
        let reports = reports_of(&out);
        assert_eq!(reports.len(), 1, "{reports:?}");
        assert!(
            reports[0].contains(&format!("REPORT N={n} steps=200 errors=0 PASS")),
            "{reports:?}"
        );
    }
}

/// §10.3 / §11.5.1: a bus written bit by bit and read whole by many entries
/// has a real W x R relation. This slice has no exact join yet, so it must
/// keep the legacy join (W + R edges) instead of silently expanding the
/// product; `XEZIM_TOPO_JOIN=0` still turns that join off.
#[test]
fn dense_whole_reader_keeps_the_legacy_join() {
    let joined = fixture("dense_whole_reader", &[], &[("XEZIM_COMPILE_PHASES", "1")]);
    assert_eq!(reports_of(&joined).len(), 1);
    let stderr = String::from_utf8_lossy(&joined.stderr);
    assert!(
        stderr.contains("preserve legacy (DenseWholeReaders)"),
        "dense whole readers must take the compatibility route:\n{stderr}"
    );
    let (joins, edges) = graph_line(&joined);
    assert!(joins >= 1, "legacy join disappeared:\n{stderr}");
    assert!(
        edges < 128 * 128,
        "dense whole readers expanded into the product:\n{stderr}"
    );

    let off = fixture(
        "dense_whole_reader",
        &[],
        &[("XEZIM_COMPILE_PHASES", "1"), ("XEZIM_TOPO_JOIN", "0")],
    );
    assert_eq!(reports_of(&off).len(), 1);
    let (joins_off, edges_off) = graph_line(&off);
    assert_eq!(joins_off, 0, "XEZIM_TOPO_JOIN=0 must disable the join");
    assert!(
        edges_off > edges,
        "join-disabled graph must store the direct product:\n{}",
        String::from_utf8_lossy(&off.stderr)
    );
}

/// A whole-reader relation above the legacy writer cap still uses the join.
#[test]
fn dense_whole_reader_above_writer_cap_keeps_the_join() {
    let out = fixture(
        "dense_whole_reader",
        &["-gW=1025", "-gR=32"],
        &[("XEZIM_COMPILE_PHASES", "1")],
    );
    assert_eq!(reports_of(&out).len(), 1);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("preserve legacy (DenseWholeReaders)"), "{stderr}");
    let (joins, edges) = graph_line(&out);
    assert!(joins >= 1 && edges < 1025 * 32, "{stderr}");
}
