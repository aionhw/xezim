//! IEEE 1800-2023 §9.4.1, §9.4.2, §9.4.2.2, §9.4.2.3, §9.4.5, §10.4.2 (#1717):
//! procedural timing control fixes:
//! - partially unknown multi-bit delays (`#(4'b010x)`, `#(4'b101z)`) evaluate to 0 delay,
//! - synthetic packed-struct member event aliases start at the base signal's initial value,
//! - computed event expressions (`always @(x & 0)`) fire only when the expression result changes,
//! - event controls on object methods, queue `.size()`, and `$bits(queue)` block until value change,
//! - `iff` guards apply to class property and class event waits (`@(p.status iff p.en)`, `@(p.cev iff p.en)`),
//! - `@*` excludes intra-assignment event identifiers,
//! - negative/X `repeat(n)` intra-assignment counts assign immediately without OOM, and
//! - nonblocking intra-assignment event controls freeze LHS array indices at scheduling time.

#[test]
fn procedural_timing_controls_1717() {
    let src = include_str!("procedural_timing_controls_1717.sv");
    let sim = xezim::simulate(src, 1000).expect("simulate");
    let lines: Vec<&str> = sim.output.iter().map(|o| o.message.as_str()).collect();
    let fails: Vec<&&str> = lines.iter().filter(|l| l.starts_with("FAIL")).collect();
    let passes = lines.iter().filter(|l| l.starts_with("PASS")).count();
    assert!(fails.is_empty(), "failures: {fails:?}\nall output: {lines:?}");
    assert_eq!(passes, 21, "expected 21 PASS lines, got {passes}: {lines:?}");
}
