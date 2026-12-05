//! IEEE 1800-2023 §6.16, §6.16.3 (#1792): a character select `ms[i]` on a
//! module-level `string` variable reads the 8-bit `byte` at index `i` (0 out of
//! range) in compiled loops, combinational blocks, clocked blocks, and
//! hierarchical references rather than selecting a single bit.

#[test]
fn module_string_character_select_in_compiled_blocks_reads_byte() {
    let src = include_str!("module_string_loop_index.sv");
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let fails: Vec<&&str> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    let passes = lines.iter().filter(|l| l.starts_with("PASS")).count();
    assert!(fails.is_empty(), "failures: {fails:?}\nall output: {lines:?}");
    assert_eq!(passes, 45, "expected 45 PASS lines, got {passes}: {lines:?}");
}
